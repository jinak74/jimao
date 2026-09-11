#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::panic))]

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::assets::asset_manager::{AssetManager, ResolvedAssetFile};
use crate::assets::error::AssetError;
use crate::map::map_file::{self, MapFile};
use crate::rules::ini_parser::IniFile;
use crate::util::sha256::sha256_hex;

const MAP_EXTENSIONS: [&str; 5] = ["mmx", "yro", "map", "mpr", "yrm"];
pub(super) const CUSTOM_MAP_EXTENSIONS: &[&str] = &["map", "yrm", "mpr"];
pub const MAX_TRANSFER_MAP_BYTES: usize = 8 * 1024 * 1024;
mod cache;
mod saved_path;
pub use cache::CacheLease;

pub(super) const ICE_LAKE: &str = "jim-ice-lake.map";

pub fn bundled_map_bytes(name: &str) -> Option<&'static [u8]> {
    name.eq_ignore_ascii_case(ICE_LAKE)
        .then_some(include_bytes!("bundled/jim-ice-lake.map").as_slice())
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum LoadedMapSource {
    Loose {
        #[serde(flatten, with = "saved_path")]
        path: PathBuf,
        payload_len: usize,

        source_sha256: String,

        #[serde(skip)]
        cache_lease: CacheLease,
    },
    Mix {
        logical_name: String,
        source_archive: String,
        entry_id: i32,
        payload_len: usize,

        source_sha256: String,
    },
    Bundled {
        logical_name: String,
        payload_len: usize,
        source_sha256: String,
    },
    Generated {
        seed_name: String,

        #[serde(default, skip_serializing_if = "Option::is_none")]
        seed_source: Option<GeneratedSeedSource>,
    },
    LegacyFallback {
        label: String,
    },
}

impl LoadedMapSource {

    pub fn restored_loose_lookup<'a>(
        &'a self,
        ra2_dir: Option<&'a Path>,
        launch_dir: Option<&'a Path>,
    ) -> (Option<&'a str>, Option<&'a Path>) {
        let Self::Loose { path, .. } = self else {
            return (None, None);
        };
        let folder = saved_map_folder(ra2_dir, launch_dir, path);
        if folder.is_some() && crate::util::file_system::is_file(path) {
            return (
                path.to_str().or_else(|| saved_path::basename(path)),
                if folder == launch_dir {
                    launch_dir
                } else {
                    path.parent().filter(|dir| !dir.as_os_str().is_empty())
                },
            );
        }
        (saved_path::basename(path), None)
    }

    pub fn restored_campaign_lookup<'a>(
        &'a self,
        ra2_dir: Option<&'a Path>,
        launch_dir: Option<&'a Path>,
        assets: Option<&'a AssetManager>,
        scenario: &'a str,
    ) -> Option<(Option<&'a str>, Option<&'a Path>)> {
        let original = self.restored_loose_lookup(ra2_dir, launch_dir);
        let Self::Loose {
            path, payload_len, ..
        } = self
        else {
            return Some(original);
        };
        let Some(assets) = assets else {
            return Some(original);
        };
        let Some(row) = assets
            .client_install()
            .and_then(|c| c.loose_campaign(scenario))
        else {
            return Some(original);
        };
        let Some(target) = assets.mod_dir().and_then(|root| row.loose_path(root).ok()) else {
            return Some(original);
        };
        if *path != target {
            if original.1.is_some() {
                return Some(original);
            }

            let source = read_loose_map_input_bounded(&target, Some(*payload_len))
                .ok()?
                .source;
            if source.physical_identity() != self.physical_identity() {
                return None;
            }
        }
        Some((Some(&row.scenario), None))
    }

    pub fn is_authored(&self) -> bool {
        matches!(
            self,
            Self::Loose { .. } | Self::Mix { .. } | Self::Bundled { .. }
        )
    }

    pub fn physical_identity(&self) -> Option<(usize, &str)> {
        match self {
            Self::Loose {
                payload_len,
                source_sha256,
                ..
            }
            | Self::Mix {
                payload_len,
                source_sha256,
                ..
            }
            | Self::Bundled {
                payload_len,
                source_sha256,
                ..
            } => Some((*payload_len, source_sha256)),
            Self::Generated {
                seed_source: Some(seed),
                ..
            } => Some((seed.payload_len, &seed.source_sha256)),
            _ => None,
        }
    }
}

pub fn valid_source_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

pub fn portable_map_name(name: &str) -> &str {
    let path = Path::new(name);
    if path.has_root() {
        path.file_name()
            .and_then(|file| file.to_str())
            .unwrap_or(name)
    } else {
        name
    }
}

pub fn is_logical_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 1024
        && !name.chars().any(char::is_control)
        && !name.contains(':')
        && name.split(['/', '\\']).all(|part| {
            !part.is_empty() && part != "." && part != ".." && !is_windows_device_name(part)
        })
}

fn is_windows_device_name(part: &str) -> bool {
    let device = part
        .split('.')
        .next()
        .unwrap_or(part)
        .trim_end()
        .to_ascii_uppercase();
    let mut rest = device.chars().skip(3);
    matches!(
        device.as_str(),
        "CON" | "CONIN$" | "CONOUT$" | "PRN" | "AUX" | "NUL"
    ) || ((device.starts_with("COM") || device.starts_with("LPT"))
        && matches!(
            rest.next(),
            Some('0'..='9' | '\u{b9}' | '\u{b2}' | '\u{b3}')
        )
        && rest.next().is_none())
}

pub fn validate_network_map_name(name: &str) -> Result<()> {
    anyhow::ensure!(
        is_logical_name(name),
        "invalid logical multiplayer map name"
    );
    Ok(())
}

fn saved_map_folder<'a>(
    ra2_dir: Option<&'a Path>,
    launch_dir: Option<&'a Path>,
    path: &Path,
) -> Option<&'a Path> {
    let roots = launch_dir
        .into_iter()
        .chain(mod_dir())
        .chain(ra2_dir)
        .chain(downloaded_maps_dir());
    saved_map_folder_in(roots, path)
}

fn saved_map_folder_in<'a>(
    roots: impl IntoIterator<Item = &'a Path>,
    path: &Path,
) -> Option<&'a Path> {
    use std::path::Component;
    if path.components().any(|part| part == Component::ParentDir) {
        return None;
    }
    roots.into_iter().find(|root| {
        root.components()
            .any(|part| matches!(part, Component::Normal(_)))
            && path != *root
            && path.starts_with(root)
    })
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GeneratedSeedSource {
    pub path: PathBuf,
    pub payload_len: usize,
    pub source_sha256: String,
}

impl GeneratedSeedSource {
    pub fn from_consumed_bytes(path: PathBuf, bytes: &[u8]) -> Self {
        Self {
            path,
            payload_len: bytes.len(),
            source_sha256: sha256_hex(bytes),
        }
    }
}

pub struct LoadedMap {
    pub map: MapFile,
    pub source: LoadedMapSource,
}

pub fn read_map_ini_for_metadata(path: &Path) -> Option<IniFile> {
    map_file::ini_from_file_bytes(crate::util::file_system::read(path).ok()?.into()).ok()
}

pub(super) fn read_effective_loose_map_ini(path: &Path, assets: &AssetManager) -> Option<IniFile> {
    let ini = read_map_ini_for_metadata(path)?;
    expand_map_ini_with_options(ini, &path.to_string_lossy(), assets, false).ok()
}

pub struct LoadedMapIni {
    pub ini: IniFile,
    pub source: LoadedMapSource,
}

struct MapInput<'a> {
    bytes: Cow<'a, [u8]>,
    source: LoadedMapSource,
}

impl<'a> MapInput<'a> {
    fn loose(path: &Path, bytes: Cow<'a, [u8]>) -> Self {
        let source = LoadedMapSource::Loose {
            cache_lease: Default::default(),
            path: path.to_path_buf(),
            payload_len: bytes.len(),
            source_sha256: sha256_hex(&bytes),
        };
        Self { bytes, source }
    }

    fn from_asset(logical_name: String, file: ResolvedAssetFile<'a>) -> Self {
        match file {
            ResolvedAssetFile::Loose { path, entry } => {
                Self::loose(path, Cow::Borrowed(entry.bytes))
            }
            ResolvedAssetFile::Mix(entry) => Self {
                bytes: Cow::Borrowed(entry.bytes),
                source: LoadedMapSource::Mix {
                    logical_name,
                    source_archive: entry.source_archive.to_owned(),
                    entry_id: entry.entry_id,
                    payload_len: entry.bytes.len(),
                    source_sha256: sha256_hex(entry.bytes),
                },
            },
        }
    }

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    fn from_unkept(
        logical_name: String,
        file: crate::assets::asset_manager::UnkeptAssetFile<'a>,
    ) -> Self {
        use crate::assets::asset_manager::UnkeptAssetFile;
        match file {
            UnkeptAssetFile::Loose(file) => Self::from_asset(logical_name, file),
            UnkeptAssetFile::Mix {
                bytes,
                source_archive,
                entry_id,
            } => Self {
                source: LoadedMapSource::Mix {
                    logical_name,
                    source_archive: source_archive.to_owned(),
                    entry_id,
                    payload_len: bytes.len(),
                    source_sha256: sha256_hex(&bytes),
                },
                bytes: Cow::Owned(bytes.to_vec()),
            },
        }
    }
}

static DOWNLOADED_MAPS_DIR: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

pub fn set_downloaded_maps_dir(dir: PathBuf) {
    let _ = DOWNLOADED_MAPS_DIR.set(dir);
}

pub fn downloaded_maps_dir() -> Option<&'static Path> {
    DOWNLOADED_MAPS_DIR.get().map(PathBuf::as_path)
}

static MOD_DIR: std::sync::RwLock<Option<&'static Path>> = std::sync::RwLock::new(None);

pub fn set_mod_dir(dir: Option<PathBuf>) {
    let dir = dir.map(|dir| &*Box::leak(dir.into_boxed_path()));
    *MOD_DIR
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = dir;
}

pub fn mod_dir() -> Option<&'static Path> {
    *MOD_DIR
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub fn game_folders(ra2_dir: &Path) -> Vec<&Path> {
    game_folders_in(ra2_dir, mod_dir())
}

pub(crate) fn game_folders_in<'a>(
    ra2_dir: &'a Path,
    selected_mod: Option<&'a Path>,
) -> Vec<&'a Path> {
    std::iter::once(ra2_dir).chain(selected_mod).collect()
}

pub fn game_folder_file(ra2_dir: &Path, name: &str) -> PathBuf {
    game_folder_file_in(ra2_dir, mod_dir(), name)
}

pub(crate) fn game_folder_file_in(
    ra2_dir: &Path,
    selected_mod: Option<&Path>,
    name: &str,
) -> PathBuf {
    selected_mod
        .into_iter()
        .chain(std::iter::once(ra2_dir))
        .find_map(|root| existing_map_file(root.join(name)))
        .unwrap_or_else(|| ra2_dir.join(name))
}

fn existing_map_file(path: PathBuf) -> Option<PathBuf> {
    if crate::util::file_system::exists(&path) {
        return Some(path);
    }
    crate::util::case_insensitive_path::find(path.parent()?, path.file_name()?.to_str()?)
}

pub fn random_map_dir(root: &Path) -> &Path {
    downloaded_maps_dir().unwrap_or(root)
}

pub fn local_map_path(ra2_dir: &Path, map_name: &str) -> Result<PathBuf> {
    local_map_path_in(mod_dir(), ra2_dir, downloaded_maps_dir(), map_name)
}

pub fn matching_loose_map_path(
    ra2_dir: &Path,
    selected_mod: Option<&Path>,
    logical_name: &str,
    expected_sha256: &str,
) -> Option<PathBuf> {
    if !is_logical_name(logical_name) || !valid_source_sha256(expected_sha256) {
        return None;
    }
    game_folders_in(ra2_dir, selected_mod)
        .into_iter()
        .rev()
        .filter_map(|root| existing_map_file(root.join(logical_name)))
        .find(|path| {
            read_loose_map_input_bounded(path, Some(MAX_TRANSFER_MAP_BYTES))
                .ok()
                .and_then(|input| {
                    input
                        .source
                        .physical_identity()
                        .map(|(_, digest)| digest == expected_sha256)
                })
                .unwrap_or(false)
        })
}

fn local_map_path_in(
    mod_dir: Option<&Path>,
    ra2_dir: &Path,
    downloaded: Option<&Path>,
    map_name: &str,
) -> Result<PathBuf> {
    let direct = PathBuf::from(map_name);
    if direct.is_absolute() && crate::util::file_system::exists(&direct) {
        return Ok(direct);
    }

    let seed = crate::map::rmg::is_seed_selection(map_name);
    let first = if seed {
        downloaded.unwrap_or(ra2_dir)
    } else {
        ra2_dir
    };
    let roots = mod_dir
        .filter(|_| !seed)
        .into_iter()
        .chain(std::iter::once(first))
        .chain(downloaded.filter(|_| !seed));
    for root in roots {
        if let Some(exact) = existing_map_file(root.join(map_name)) {
            return Ok(exact);
        }
        for ext in MAP_EXTENSIONS {
            if let Some(candidate) = existing_map_file(root.join(format!("{map_name}.{ext}"))) {
                return Ok(candidate);
            }
        }
    }
    Err(anyhow::anyhow!(
        "Map '{}' not found (checked the retail root and .mmx/.yro/.map/.mpr/.yrm variants)",
        map_name
    ))
}

fn read_loose_map_input(path: &Path) -> Result<MapInput<'static>> {
    read_loose_map_input_bounded(path, None)
}

fn read_loose_map_input_bounded(path: &Path, limit: Option<usize>) -> Result<MapInput<'static>> {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let bytes = {
        use std::io::Read;
        let mut bytes = Vec::new();
        let file = std::fs::File::open(path)?;
        file.take(limit.map_or(u64::MAX, |limit| (limit as u64).saturating_add(1)))
            .read_to_end(&mut bytes)?;
        bytes
    };
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let bytes = crate::util::file_system::read_admitted(path, |len| -> Result<()> {
        anyhow::ensure!(
            limit.is_none_or(|limit| len <= limit as u64),
            "map exceeds transfer size limit"
        );
        Ok(())
    })?;
    anyhow::ensure!(
        limit.is_none_or(|limit| bytes.len() <= limit),
        "map exceeds transfer size limit"
    );
    Ok(MapInput::loose(path, Cow::Owned(bytes)))
}

fn decode_map(input: MapInput<'_>) -> Result<LoadedMap> {
    let map = if matches!(input.source, LoadedMapSource::Loose { .. }) {
        map_file::load_from_bytes(input.bytes.into_owned())?
    } else {
        MapFile::from_bytes(&input.bytes)?
    };
    Ok(LoadedMap {
        map,
        source: input.source,
    })
}

fn decode_metadata(input: MapInput<'_>) -> Result<LoadedMapIni> {
    Ok(LoadedMapIni {

        ini: map_file::ini_from_file_bytes(input.bytes).unwrap_or_else(|_| IniFile::empty()),
        source: input.source,
    })
}

fn expand_map_ini(
    ini: IniFile,
    source: &LoadedMapSource,
    assets: &AssetManager,
) -> Result<IniFile> {
    let name = match source {
        LoadedMapSource::Loose { path, .. } => path.to_string_lossy(),
        LoadedMapSource::Mix { logical_name, .. }
        | LoadedMapSource::Bundled { logical_name, .. } => Cow::Borrowed(logical_name.as_str()),
        _ => Cow::Borrowed("<map>"),
    };
    expand_map_ini_with_options(ini, &name, assets, false)
}

fn expand_map_ini_with_options(
    ini: IniFile,
    name: &str,
    assets: &AssetManager,
    strict: bool,
) -> Result<IniFile> {
    if !(crate::rules::ares_switch::ares_way() || crate::rules::PHOBOS_ENABLED) {
        return Ok(ini);
    }
    let (expanded, _) = crate::rules::retail_sources::expand_ini_with_assets(
        assets,
        ini,
        name,
        crate::rules::ini_parser::directives::DirectiveOptions {
            strict,
            ..crate::rules::ini_parser::directives::DirectiveOptions::production()
        },
    )
    .map_err(anyhow::Error::msg)?;
    Ok(expanded.ini)
}

pub fn resolve_network_map_ini(
    mut loaded: LoadedMapIni,
    assets: &AssetManager,
    seed: bool,
    logical_name: &str,
) -> Result<LoadedMapIni> {
    if !seed {
        loaded.ini = expand_map_ini_with_options(loaded.ini, logical_name, assets, true)?;
    }
    Ok(loaded)
}

pub fn validate_network_map_content(ini: &IniFile, seed: bool) -> Result<()> {
    if !seed {
        MapFile::from_ini(ini.clone())?;
    }
    Ok(())
}

pub fn effective_network_map_digest(ini: &IniFile, seed: bool, ares: bool) -> String {
    if seed {
        let mut options = crate::map::rmg::RmgOptions::default();
        options.apply_sed(ini, ares);
        options.normalize();
        return IniFile::from_bytes(&options.to_sed_bytes(ares))
            .expect("serialized seed INI")
            .multiplayer_digest();
    }
    let mut checked = ini.clone();
    checked.remove_digest_for_checked_load();
    checked.multiplayer_digest()
}

pub fn load_network_map_ini(
    root: &Path,
    name: &str,
    assets: &AssetManager,
) -> Result<LoadedMapIni> {

    let loaded = load_map_input_with_assets(
        root,
        name,
        assets,
        Some(MAX_TRANSFER_MAP_BYTES),
        decode_metadata,
    )?;
    resolve_network_map_ini(
        loaded,
        assets,
        crate::map::rmg::is_seed_selection(name),
        name,
    )
}

fn decode_map_with_assets(input: MapInput<'_>, assets: &AssetManager) -> Result<LoadedMap> {
    let ini = if matches!(input.source, LoadedMapSource::Loose { .. }) {
        map_file::ini_from_file_bytes(input.bytes)?
    } else {
        IniFile::from_bytes(&input.bytes)?
    };
    let ini = expand_map_ini(ini, &input.source, assets)?;
    Ok(LoadedMap {
        map: MapFile::from_ini(ini)?,
        source: input.source,
    })
}

fn decode_metadata_with_assets(input: MapInput<'_>, assets: &AssetManager) -> Result<LoadedMapIni> {
    let mut loaded = decode_metadata(input)?;
    loaded.ini = expand_map_ini(loaded.ini, &loaded.source, assets)?;
    Ok(loaded)
}

fn load_map_input_with_assets<T>(
    ra2_dir: &Path,
    map_name: &str,
    assets: &AssetManager,
    limit: Option<usize>,
    decode: impl Fn(MapInput<'_>) -> Result<T>,
) -> Result<T> {
    if let Some(root) = assets.mod_dir()
        && let Some(client) = assets.client_install()
    {

        let requested = Path::new(map_name);
        let relative = requested.strip_prefix(root).unwrap_or(requested);
        if let Some(row) = relative
            .to_str()
            .and_then(|name| client.loose_campaign(name))
        {
            let path = row.loose_path(root).map_err(anyhow::Error::msg)?;
            return decode(read_loose_map_input_bounded(&path, limit)?);
        }
    }
    let local = local_map_path_in(assets.mod_dir(), ra2_dir, downloaded_maps_dir(), map_name)
        .and_then(|path| read_loose_map_input_bounded(&path, limit))
        .and_then(&decode);
    match local {
        Ok(value) => Ok(value),
        Err(local_err) => {
            let candidates = asset_map_candidates(map_name);
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            for candidate in &candidates {
                let file = assets
                    .resolve_file_with_limit(candidate, limit)
                    .map_err(|error| match error {
                        AssetError::ReadLimitExceeded { .. } => {
                            anyhow::anyhow!("map exceeds transfer size limit")
                        }
                        error => error.into(),
                    })?;
                if let Some(file) = file {
                    return decode(MapInput::from_asset(candidate.to_owned(), file));
                }
            }

            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            for candidate in &candidates {
                let file = assets
                    .resolve_file_unkept_with_limit(candidate, limit)
                    .map_err(|error| match error {
                        AssetError::ReadLimitExceeded { .. } => {
                            anyhow::anyhow!("map exceeds transfer size limit")
                        }
                        error => error.into(),
                    })?;
                if let Some(file) = file {
                    return decode(MapInput::from_unkept(candidate.to_owned(), file));
                }
            }
            if let Some((name, bytes)) = candidates
                .iter()
                .find_map(|name| bundled_map_bytes(name).map(|bytes| (name, bytes)))
            {
                anyhow::ensure!(
                    limit.is_none_or(|max| bytes.len() <= max),
                    "map exceeds transfer size limit"
                );
                return decode(MapInput {
                    bytes: Cow::Borrowed(bytes),
                    source: LoadedMapSource::Bundled {
                        logical_name: name.to_owned(),
                        payload_len: bytes.len(),
                        source_sha256: sha256_hex(bytes),
                    },
                });
            }
            Err(local_err)
        }
    }
}

pub fn load_map_by_name_or_path_with_assets(
    ra2_dir: &Path,
    map_name: &str,
    assets: &AssetManager,
) -> Result<LoadedMap> {
    load_map_input_with_assets(ra2_dir, map_name, assets, None, |input| {
        decode_map_with_assets(input, assets)
    })
}

fn load_jol_map_input<T>(
    ra2_dir: &Path,
    map_name: &str,
    assets: &AssetManager,
    decode: impl Fn(MapInput<'_>) -> Result<T>,
) -> Result<T> {
    jimao_jol_protocol::Settings::validate_map(map_name)?;
    if let Some(catalog) = assets.client_install() {
        let map = catalog
            .maps
            .iter()
            .find(|map| map.file_name.eq_ignore_ascii_case(map_name))
            .ok_or_else(|| anyhow::anyhow!("JOL map is not in the local client catalog: {map_name}"))?;
        let root = assets
            .mod_dir()
            .ok_or_else(|| anyhow::anyhow!("JOL client catalog has no mod folder"))?;
        let path = crate::assets::client_install::resolve_client_file(root, &map.file_name)
            .map_err(anyhow::Error::msg)?
            .ok_or_else(|| {
                anyhow::anyhow!("JOL map is missing from the selected mod: {}", map.file_name)
            })?;
        return decode(read_loose_map_input(&path)?);
    }
    anyhow::ensure!(
        !map_name.contains('/'),
        "JOL map requires a local client catalog: {map_name}"
    );
    load_map_input_with_assets(ra2_dir, map_name, assets, None, decode)
}

pub(crate) fn load_jol_map_with_assets(
    ra2_dir: &Path,
    map: &str,
    assets: &AssetManager,
) -> Result<LoadedMap> {
    load_jol_map_input(ra2_dir, map, assets, |input| {
        decode_map_with_assets(input, assets)
    })
}

pub fn load_jol_map_ini_with_assets(
    ra2_dir: &Path,
    map: &str,
    assets: &AssetManager,
) -> Result<LoadedMapIni> {
    load_jol_map_input(ra2_dir, map, assets, |input| {
        decode_metadata_with_assets(input, assets)
    })
}

pub fn map_source_identity(
    ra2_dir: &Path,
    map_name: &str,
    assets: &AssetManager,
) -> Result<LoadedMapSource> {
    load_map_input_with_assets(ra2_dir, map_name, assets, None, |input| Ok(input.source))
}

pub fn reread_saved_map_ini(
    source: &LoadedMapSource,
    ra2_dir: &Path,
    launch_dir: Option<&Path>,
    assets: &AssetManager,
) -> Result<Option<IniFile>> {
    let Some((length, digest)) = source.physical_identity().filter(|_| source.is_authored()) else {
        return Ok(None);
    };
    let name = match source {
        LoadedMapSource::Loose { .. } => source
            .restored_loose_lookup(Some(ra2_dir), launch_dir)
            .0
            .ok_or_else(|| anyhow::anyhow!("the saved map path has no file name"))?,
        LoadedMapSource::Mix { logical_name, .. }
        | LoadedMapSource::Bundled { logical_name, .. } => logical_name.as_str(),
        _ => return Ok(None),
    };
    load_map_input_with_assets(ra2_dir, name, assets, None, |input| {
        anyhow::ensure!(
            input.source.physical_identity() == Some((length, digest)),
            "the map file {name} is not the one the game was saved on"
        );
        decode_metadata_with_assets(input, assets)
    })
    .map(|loaded| Some(loaded.ini))
}

pub fn load_map_ini_by_name_or_path_with_assets(
    ra2_dir: &Path,
    map_name: &str,
    assets: &AssetManager,
) -> Result<LoadedMapIni> {
    load_map_input_with_assets(ra2_dir, map_name, assets, None, |input| {
        decode_metadata_with_assets(input, assets)
    })
}

pub enum TransferMapSource {
    Loose {
        path: PathBuf,
        cache_lease: CacheLease,
    },
    Memory(Vec<u8>),
}

pub fn prepare_transfer_map_source(
    source: &LoadedMapSource,
    assets: &AssetManager,
) -> Result<TransferMapSource> {
    match source {
        LoadedMapSource::Loose {
            path, cache_lease, ..
        } => Ok(TransferMapSource::Loose {
            path: path.clone(),
            cache_lease: cache_lease.clone(),
        }),
        LoadedMapSource::Mix { logical_name, .. } => {
            let resolved = assets
                .resolve_ref(logical_name)
                .ok_or_else(|| anyhow::anyhow!("selected map source disappeared"))?;
            anyhow::ensure!(
                resolved.bytes.len() <= MAX_TRANSFER_MAP_BYTES,
                "map exceeds transfer size limit"
            );
            Ok(TransferMapSource::Memory(resolved.bytes.to_vec()))
        }
        LoadedMapSource::Bundled { logical_name, .. } => {
            let bytes = bundled_map_bytes(logical_name)
                .ok_or_else(|| anyhow::anyhow!("selected bundled map is unavailable"))?;
            Ok(TransferMapSource::Memory(bytes.to_vec()))
        }
        _ => anyhow::bail!("selected map has no transferable file"),
    }
}

pub fn transfer_file_source(path: &Path, resource: TransferResource) -> Result<LoadedMapSource> {
    let input = read_loose_map_input_bounded(path, Some(resource.limit()))?;
    decode_transfer(&input.bytes, resource)?;
    Ok(input.source)
}

impl TransferMapSource {
    pub fn read(self, expected_digest: &str, expected_length: usize) -> Result<Vec<u8>> {
        let bytes = match self {
            Self::Loose { path, cache_lease } => {
                let input = read_loose_map_input_bounded(
                    &path,
                    Some(expected_length.min(MAX_TRANSFER_MAP_BYTES)),
                )?;
                drop(cache_lease);
                input.bytes.into_owned()
            }
            Self::Memory(bytes) => bytes,
        };
        anyhow::ensure!(
            bytes.len() == expected_length
                && bytes.len() <= MAX_TRANSFER_MAP_BYTES
                && sha256_hex(&bytes) == expected_digest,
            "map bytes changed before upload"
        );
        Ok(bytes)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TransferResource {
    Map,
    Seed,
    Preview,
}
impl TransferResource {
    pub fn limit(self) -> usize {
        if self == Self::Preview {
            512 * 1024
        } else {
            MAX_TRANSFER_MAP_BYTES
        }
    }
    fn extension(self) -> &'static str {
        match self {
            Self::Map => "map",
            Self::Seed => "sed",
            Self::Preview => "pcx",
        }
    }
}

pub enum TransferContent {
    Scenario(IniFile),
    Preview(crate::map::preview::DecodedPreview),
}
pub struct LoadedTransferAsset {
    pub source: LoadedMapSource,
    pub content: TransferContent,
}

fn include_expansion_will_run(ini: &IniFile) -> bool {
    crate::rules::ini_parser::directives::DirectiveOptions::production().expands_includes(ini)
}

fn decode_transfer(bytes: &[u8], resource: TransferResource) -> Result<TransferContent> {
    if resource == TransferResource::Preview {
        anyhow::ensure!(bytes.len() >= 128, "preview header missing");
        let width = u16::from_le_bytes([bytes[8], bytes[9]])
            .checked_sub(u16::from_le_bytes([bytes[4], bytes[5]]))
            .and_then(|n| n.checked_add(1))
            .ok_or_else(|| anyhow::anyhow!("invalid preview bounds"))?;
        let height = u16::from_le_bytes([bytes[10], bytes[11]])
            .checked_sub(u16::from_le_bytes([bytes[6], bytes[7]]))
            .and_then(|n| n.checked_add(1))
            .ok_or_else(|| anyhow::anyhow!("invalid preview bounds"))?;

        let pixels =
            crate::map::preview::expected_preview_pixels(u32::from(width), u32::from(height))?;
        anyhow::ensure!(pixels <= 2 * 1024 * 1024, "preview dimensions exceed limit");
        let scan = usize::from(u16::from_le_bytes([bytes[66], bytes[67]]))
            .checked_mul(usize::from(bytes[65]))
            .and_then(|n| n.checked_mul(usize::from(height)));
        anyhow::ensure!(
            scan.is_some_and(|n| n <= 8 * 1024 * 1024),
            "preview dimensions exceed limit"
        );
        let image = crate::assets::pcx_file::PcxFile::from_transfer_bytes(bytes)?;
        return Ok(TransferContent::Preview(
            crate::map::preview::DecodedPreview {
                width: u32::from(image.width),
                height: u32::from(image.height),
                rgba: image.to_rgba(None),
            },
        ));
    }
    let ini = map_file::ini_from_transfer_bytes(bytes.to_vec(), resource == TransferResource::Map)?;
    if resource == TransferResource::Seed {
        anyhow::ensure!(
            ini.section("RandomMap").is_some(),
            "random-map seed options missing"
        );
        let mut options = crate::map::rmg::RmgOptions::default();

        options.apply_sed(&ini, false);
        options.normalize();
    } else if !include_expansion_will_run(&ini) {
        map_file::MapFile::from_ini(ini.clone())?;
    }
    Ok(TransferContent::Scenario(ini))
}

pub fn install_received_asset(
    directory: &Path,
    bytes: Vec<u8>,
    digest: &str,
    length: usize,
    resource: TransferResource,
) -> Result<LoadedTransferAsset> {
    install_received_asset_with_limits(
        directory,
        bytes,
        digest,
        length,
        resource,
        cache::Limits::default(),
    )
}

fn install_received_asset_with_limits(
    directory: &Path,
    bytes: Vec<u8>,
    digest: &str,
    length: usize,
    resource: TransferResource,
    limits: cache::Limits,
) -> Result<LoadedTransferAsset> {
    anyhow::ensure!(valid_source_sha256(digest), "invalid map source identity");
    anyhow::ensure!(
        length > 0 && length <= resource.limit() && bytes.len() == length,
        "invalid received map length"
    );
    anyhow::ensure!(
        sha256_hex(&bytes) == digest,
        "received map checksum differs"
    );
    let content = decode_transfer(&bytes, resource)?;
    let cache = cache::Cache::open(directory, true, limits)?;
    let path = cache.path(digest, resource)?;
    let already_cached = read_loose_map_input_bounded(&path, Some(resource.limit()))
        .is_ok_and(|previous| previous.bytes.as_ref() == bytes.as_slice());
    cache.make_room(&path, if already_cached { 0 } else { length })?;
    #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
    if !already_cached {

        crate::util::file_system::write(&path, &bytes)?;
    }
    #[cfg(not(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown")))]
    if !already_cached {
        crate::util::file_system::write_staged(cache.directory(), &bytes, |stage| {
            std::fs::rename(stage, &path)
        })?;
    }
    let source = LoadedMapSource::Loose {
        cache_lease: cache.pin(&path)?,
        path,
        payload_len: length,
        source_sha256: digest.to_owned(),
    };
    Ok(LoadedTransferAsset { source, content })
}

pub fn kept_map_file_name(host_file: &str) -> Result<String> {
    validate_network_map_name(host_file)?;
    let stem = host_file
        .rsplit(['/', '\\'])
        .next()
        .and_then(|name| Path::new(name).file_stem())
        .and_then(|stem| stem.to_str())
        .filter(|stem| {
            !stem.is_empty()
                && !stem.starts_with('.')
                && !stem.ends_with([' ', '.'])
                && !stem.contains(['<', '>', '"', '|', '?', '*'])
        })
        .ok_or_else(|| anyhow::anyhow!("received map has no file name"))?;
    Ok(format!("{stem}.map"))
}

pub fn is_custom_map_name(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            CUSTOM_MAP_EXTENSIONS
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
        })
}

pub fn is_loose_map_name(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            MAP_EXTENSIONS
                .iter()
                .any(|known| ext.eq_ignore_ascii_case(known))
        })
}

pub struct KeptMap {
    pub path: PathBuf,
    pub name: String,
}

pub fn kept_map_names(kept_name: &str, sha256: &str) -> [String; 2] {
    let stem = kept_name.strip_suffix(".map").unwrap_or(kept_name);
    let prefix: String = sha256.chars().take(8).collect();
    [kept_name.to_owned(), format!("{stem}-{prefix}.map")]
}

#[derive(Default)]
pub struct KeptMapFiles {
    names: HashSet<String>,
    by_length: HashMap<u64, Vec<MapCopy>>,
}

struct MapCopy {
    path: PathBuf,
    digest: std::cell::OnceCell<Option<String>>,
}

impl KeptMapFiles {
    pub fn scan(folders: &[&Path]) -> Self {
        let mut files = Self::default();
        for folder in folders {
            let mut stems = Vec::new();
            for path in
                crate::util::case_insensitive_path::native_listing(folder).unwrap_or_default()
            {
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if is_loose_map_name(&path)
                    && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
                {
                    stems.push(stem.to_lowercase());
                }
                if files.names.insert(name.to_lowercase())
                    && is_custom_map_name(&path)
                    && !name.contains('\\')
                    && kept_map_file_name(name).is_ok()
                    && let Ok(meta) = crate::util::file_system::metadata(&path)
                    && meta.is_file()
                {
                    files
                        .by_length
                        .entry(meta.len())
                        .or_default()
                        .push(MapCopy {
                            path,
                            digest: std::cell::OnceCell::new(),
                        });
                }
            }

            files.names.extend(stems);
        }
        files
    }

    pub fn contains_name(&self, name: &str) -> bool {
        self.names.contains(&name.to_lowercase())
    }

    pub fn existing(&self, length: usize, sha256: &str) -> Option<KeptMap> {
        let copies = self.by_length.get(&(length as u64))?;
        copies.iter().find_map(|copy| {

            let digest = copy.digest.get_or_init(|| {
                let input = read_loose_map_input_bounded(&copy.path, Some(length)).ok()?;
                let (bytes, digest) = input.source.physical_identity()?;
                (bytes == length).then(|| digest.to_owned())
            });
            if digest.as_deref() != Some(sha256) {
                return None;
            }
            Some(KeptMap {
                path: copy.path.clone(),
                name: copy.path.file_name()?.to_str()?.to_owned(),
            })
        })
    }
}

pub fn keep_received_map(
    maps_dir: &Path,
    ra2_dir: &Path,
    host_file: &str,
    bytes: &[u8],
) -> Result<KeptMap> {
    keep_received_map_with_names(maps_dir, ra2_dir, host_file, bytes, |_| false)
}

pub fn keep_received_map_with_names(
    maps_dir: &Path,
    ra2_dir: &Path,
    host_file: &str,
    bytes: &[u8],
    occupied: impl Fn(&str) -> bool,
) -> Result<KeptMap> {
    let name = kept_map_file_name(host_file)?;
    let digest = sha256_hex(bytes);
    let folders: Vec<_> = mod_dir().into_iter().chain([ra2_dir, maps_dir]).collect();

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let lock = (|| -> Result<std::fs::File> {
        crate::util::file_system::create_dir_all(maps_dir)?;
        let file = cache::open_regular(&maps_dir.join(".keep-map.lock"), true, true)?;
        file.lock()?;
        Ok(file)
    })();
    let files = KeptMapFiles::scan(&folders);
    if let Some(kept) = files.existing(bytes.len(), &digest) {
        return Ok(kept);
    }
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let _lock = lock?;
    for name in kept_map_names(&name, &digest) {
        if !files.contains_name(&name)
            && !occupied(&name)
            && write_kept_map(maps_dir, &name, bytes)?
        {
            return Ok(KeptMap {
                path: maps_dir.join(&name),
                name,
            });
        }
    }
    anyhow::bail!("other maps already hold the names {name} and its alternative")
}

fn write_kept_map(maps_dir: &Path, name: &str, bytes: &[u8]) -> Result<bool> {
    crate::util::file_system::create_dir_all(maps_dir)?;
    match crate::util::file_system::write_new(maps_dir.join(name), bytes) {
        Ok(()) => Ok(true),
        #[cfg(not(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown")))]
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(error.into()),
    }
}

pub fn load_received_asset(
    directory: &Path,
    digest: &str,
    length: usize,
    resource: TransferResource,
) -> Result<LoadedTransferAsset> {
    anyhow::ensure!(
        valid_source_sha256(digest) && length > 0 && length <= resource.limit(),
        "invalid cached map identity"
    );
    let cache = cache::Cache::open(directory, false, cache::Limits::default())?;
    let path = cache.path(digest, resource)?;
    let mut input = read_loose_map_input_bounded(&path, Some(resource.limit()))?;
    anyhow::ensure!(
        input.source.physical_identity() == Some((length, digest)),
        "cached map identity differs"
    );
    let content = decode_transfer(&input.bytes, resource)?;
    cache.make_room(&path, 0)?;
    let LoadedMapSource::Loose { cache_lease, .. } = &mut input.source else {
        unreachable!("loose cache input");
    };
    *cache_lease = cache.pin(&path)?;
    Ok(LoadedTransferAsset {
        source: input.source,
        content,
    })
}

pub fn asset_map_candidates(map_name: &str) -> Vec<String> {
    let mut names = Vec::with_capacity(MAP_EXTENSIONS.len());
    names.push(map_name.to_string());
    let has_extension = Path::new(map_name).extension().is_some();
    if !has_extension {
        for ext in MAP_EXTENSIONS {
            names.push(format!("{map_name}.{ext}"));
        }
    }
    names
}

fn load_map_from_path_with_source(path: &Path) -> Result<LoadedMap> {
    decode_map(read_loose_map_input(path)?)
}

pub fn try_load_mmx(ra2_dir: &Path, names: &[&str]) -> Result<LoadedMap> {
    for &name in names {
        let path: PathBuf = ra2_dir.join(name);
        if crate::util::file_system::exists(&path) {
            match load_map_from_path_with_source(&path) {
                Ok(loaded) => {
                    log::info!("Loaded map from {}", name);
                    return Ok(loaded);
                }
                Err(err) => {
                    log::warn!("Failed to load {}: {:#}", name, err);
                }
            }
        }
    }
    Err(anyhow::anyhow!(
        "No .mmx map files found in {}",
        ra2_dir.display()
    ))
}

#[cfg(any(test, feature = "test-support"))]
pub mod test_support {
    use super::*;
    use crate::assets::mix_hash::mix_hash;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEST_SEQUENCE: AtomicU64 = AtomicU64::new(1);

    pub struct TestDirectory(PathBuf);

    impl TestDirectory {
        pub fn new(label: &str) -> Self {
            let sequence = TEST_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "jimao-map-source-{label}-{}-{sequence}",
                std::process::id()
            ));
            std::fs::create_dir(&path).expect("create test directory");
            Self(path)
        }

        pub fn path(&self) -> &Path {
            &self.0
        }

        pub fn write(&self, name: &str, bytes: &[u8]) {
            std::fs::write(self.0.join(name), bytes).expect("write test file");
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub fn install_received_map(
        directory: &Path,
        bytes: Vec<u8>,
        digest: &str,
        length: usize,
    ) -> Result<LoadedMapIni> {
        let LoadedTransferAsset {
            source,
            content: TransferContent::Scenario(ini),
        } = install_received_asset(directory, bytes, digest, length, TransferResource::Map)?
        else {
            anyhow::bail!("an authored map installs as a scenario");
        };
        Ok(LoadedMapIni { source, ini })
    }

    pub fn make_new_format_mix_bytes(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let body_size: usize = entries.iter().map(|(_, body)| body.len()).sum();
        let mut data = Vec::new();
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(
            &u16::try_from(entries.len())
                .expect("test MIX entry count")
                .to_le_bytes(),
        );
        data.extend_from_slice(
            &u32::try_from(body_size)
                .expect("test MIX body size")
                .to_le_bytes(),
        );

        let mut offset = 0u32;
        for (name, body) in entries {
            data.extend_from_slice(&mix_hash(name).to_le_bytes());
            data.extend_from_slice(&offset.to_le_bytes());
            data.extend_from_slice(
                &u32::try_from(body.len())
                    .expect("test MIX entry size")
                    .to_le_bytes(),
            );
            offset += u32::try_from(body.len()).expect("test MIX entry offset");
        }
        for (_, body) in entries {
            data.extend_from_slice(body);
        }
        data
    }
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::test_support::{TestDirectory, make_new_format_mix_bytes};

    #[test]
    fn replay_finds_recorded_bytes_behind_a_mods_same_named_map() {
        let retail = TestDirectory::new("retail-recorded-scenario");
        let selected_mod = TestDirectory::new("mod-same-named-scenario");
        retail.write("opening.map", b"recorded retail scenario");
        selected_mod.write("opening.map", b"conflicting mod scenario");
        let digest = crate::util::sha256::sha256_hex(b"recorded retail scenario");
        assert_eq!(
            super::matching_loose_map_path(
                retail.path(),
                Some(selected_mod.path()),
                "opening.map",
                &digest
            ),
            Some(retail.path().join("opening.map")),
        );
    }

    #[cfg(unix)]
    #[test]
    fn saved_loose_path_stays_readable_across_readers_and_platforms() {
        use super::LoadedMapSource;
        use std::os::unix::ffi::OsStrExt;
        use std::path::PathBuf;

        let loose = |path| LoadedMapSource::Loose {
            path,
            cache_lease: Default::default(),
            payload_len: 12,
            source_sha256: "saved-digest".into(),
        };
        let ordinary = loose("maps/Mission.map".into());
        let old = serde_json::to_value(&ordinary).unwrap();
        assert_eq!(old["path"], "maps/Mission.map");
        assert!(old.get("native_path").is_none());
        assert_eq!(
            serde_json::from_value::<LoadedMapSource>(old).unwrap(),
            ordinary
        );

        let path = std::ffi::OsStr::from_bytes(b"/game/\xff/Mission.map");
        let source = loose(path.into());
        let mut wire = serde_json::to_value(&source).unwrap();
        assert_eq!(
            wire["native_path"]["Unix"],
            serde_json::json!(path.as_bytes())
        );
        #[derive(serde::Deserialize)]
        struct OldLooseFields {
            path: PathBuf,
        }
        let old: OldLooseFields = serde_json::from_value(wire.clone()).unwrap();
        assert_eq!(old.path, PathBuf::from("Mission.map"));
        assert_eq!(
            serde_json::from_value::<LoadedMapSource>(wire.clone()).unwrap(),
            source
        );

        let windows: Vec<u16> = [0xd800, b'\\' as u16]
            .into_iter()
            .chain("Mission.map".encode_utf16())
            .collect();
        wire["native_path"] = serde_json::json!({ "Windows": windows });
        let foreign: LoadedMapSource = serde_json::from_value(wire).unwrap();
        assert_eq!(foreign, loose("Mission.map".into()));
    }

    #[test]
    fn a_received_map_is_kept_in_jims_folder_without_replacing_the_players_file() {
        let game = TestDirectory::new("keep-received-game");
        let jim = TestDirectory::new("keep-received-jim");
        let maps = jim.path().join("Maps");
        let map = b"[Basic]\nName=Frozen Lakes\nGameMode=standard\n";
        let kept = keep_received_map(&maps, game.path(), "Custom/FrozenLakes.map", map).unwrap();
        assert_eq!(kept.name, "FrozenLakes.map");
        assert!(
            !game.path().join("FrozenLakes.map").exists(),
            "nothing goes into the game folder"
        );

        assert_eq!(
            local_map_path_in(None, game.path(), Some(&maps), "FrozenLakes.map").unwrap(),
            maps.join("FrozenLakes.map")
        );
        let record =
            crate::map::scenario_sources::loose_map_record(&kept.path, kept.name.clone(), 0, None)
                .expect("Choose Map reads the kept map");
        assert_eq!(record.display_name, "Frozen Lakes");

        let again = keep_received_map(&maps, game.path(), "frozenlakes.YRM", map).unwrap();
        assert_eq!(again.path, maps.join("FrozenLakes.map"));

        let lakes = b"[Basic]\nName=Lakes\n";
        let suffix = &sha256_hex(lakes)[..8];
        game.write("lakes.MAP", b"[Basic]\nName=Mine\n");
        let kept = keep_received_map(&maps, game.path(), "Lakes.yrm", lakes).unwrap();
        assert_eq!(kept.name, format!("Lakes-{suffix}.map"));
        assert_eq!(
            std::fs::read(game.path().join("lakes.MAP")).unwrap(),
            b"[Basic]\nName=Mine\n"
        );
        let uber = b"[Basic]\nName=Uber\n";
        let suffix = &sha256_hex(uber)[..8];
        std::fs::write(maps.join("\u{fc}ber.map"), b"[Basic]\nName=Mine too\n").unwrap();
        let kept = keep_received_map(&maps, game.path(), "\u{dc}ber.map", uber).unwrap();
        assert_eq!(kept.name, format!("\u{dc}ber-{suffix}.map"));
        assert_eq!(
            std::fs::read(maps.join("\u{fc}ber.map")).unwrap(),
            b"[Basic]\nName=Mine too\n"
        );
        assert!(keep_received_map(&maps, game.path(), "../Escape.yrm", map).is_err());
        assert!(keep_received_map(&maps, game.path(), "What?.yrm", map).is_err());
    }

    #[test]
    fn exports_and_downloads_reuse_identical_legacy_files_before_creating_a_map() {
        let game = TestDirectory::new("old-map-game");
        let maps = TestDirectory::new("old-map-copies");
        let export = b"[Basic]\nName=Generated\n";
        let legacy = format!("rmap42-{}.YRM", &sha256_hex(export)[..8]);
        maps.write(&legacy, export);
        let other = b"[Basic]\nName=Manually renamed\n";
        maps.write("My favorite.MpR", other);
        let kept = keep_received_map(maps.path(), game.path(), "rmap42", export).unwrap();
        assert_eq!(kept.name, legacy);
        let kept =
            keep_received_map(maps.path(), game.path(), "Community/Arena.yrm", other).unwrap();
        assert_eq!(kept.name, "My favorite.MpR");
        assert!(!maps.path().join("Arena.map").exists());
        assert!(!maps.path().join("rmap42.map").exists());
    }

    #[test]
    fn simultaneous_downloads_under_different_names_keep_one_map() {
        let game = TestDirectory::new("simultaneous-map-game");
        let maps = TestDirectory::new("simultaneous-map-copies");
        let start = std::sync::Barrier::new(2);
        let save = |name| {
            start.wait();
            keep_received_map(maps.path(), game.path(), name, b"[Basic]\nName=Arena\n")
                .unwrap()
                .path
        };
        std::thread::scope(|scope| {
            let first = scope.spawn(|| save("Arena.map"));
            let second = save("Arena Edition.mpr");
            assert_eq!(first.join().unwrap(), second);
        });
    }

    #[test]
    fn a_random_map_seed_is_only_read_from_jims_folder() {
        let game = TestDirectory::new("seed-lookup-game");
        let jim = TestDirectory::new("seed-lookup-jim");

        game.write("RandMap.Sed", b"[RandomMap]\nSeed=1\n");
        assert!(local_map_path_in(None, game.path(), Some(jim.path()), "RandMap.Sed").is_err());
        jim.write("RandMap.Sed", b"[RandomMap]\nSeed=2\n");
        assert_eq!(
            local_map_path_in(None, game.path(), Some(jim.path()), "RandMap.Sed").unwrap(),
            jim.path().join("RandMap.Sed")
        );

        game.write("Lakes.map", b"[Basic]\n");
        jim.write("Lakes.map", b"[Basic]\n");
        assert_eq!(
            local_map_path_in(None, game.path(), Some(jim.path()), "Lakes.map").unwrap(),
            game.path().join("Lakes.map")
        );

        let mod_dir = TestDirectory::new("seed-lookup-mod");
        mod_dir.write("Lakes.map", b"[Basic]\n");
        mod_dir.write("RandMap.Sed", b"[RandomMap]\nSeed=3\n");
        game.write("Hills.map", b"[Basic]\n");
        let found = |name| {
            local_map_path_in(Some(mod_dir.path()), game.path(), Some(jim.path()), name).unwrap()
        };
        assert_eq!(found("Lakes"), mod_dir.path().join("Lakes.map"));
        assert_eq!(found("Hills.map"), game.path().join("Hills.map"));
        assert_eq!(found("RandMap.Sed"), jim.path().join("RandMap.Sed"));
    }
    use super::test_support::install_received_map;
    use super::*;
    use crate::assets::mix_hash::mix_hash;

    #[test]
    fn legacy_generated_source_keeps_absent_seed_identity() {
        let legacy = serde_json::json!({"kind": "generated", "seed_name": "Old.SED"});
        let source: LoadedMapSource = serde_json::from_value(legacy.clone()).unwrap();
        assert!(matches!(
            source,
            LoadedMapSource::Generated {
                seed_source: None,
                ..
            }
        ));
        assert_eq!(serde_json::to_value(source).unwrap(), legacy);
    }

    #[test]
    fn asset_map_candidates_adds_retail_map_extensions_for_stems() {
        assert_eq!(
            asset_map_candidates("mp01t2"),
            vec![
                "mp01t2".to_string(),
                "mp01t2.mmx".to_string(),
                "mp01t2.yro".to_string(),
                "mp01t2.map".to_string(),
                "mp01t2.mpr".to_string(),
                "mp01t2.yrm".to_string(),
            ]
        );
    }

    #[test]
    fn asset_map_candidates_keeps_explicit_map_names_exact() {
        assert_eq!(asset_map_candidates("MP01T2.MAP"), vec!["MP01T2.MAP"]);
    }

    const SOURCE_TEST_MAP: &[u8] = b"[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n[IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n";

    const SOURCE_TEST_MAP_SHA256: &str =
        "889a91e6c8652968c930f40cfe998f2c0f4152d3f4b10b6af1a8c8e9a7c6e814";

    fn install_test_seed(
        directory: &Path,
        bytes: &[u8],
        limits: cache::Limits,
    ) -> Result<LoadedTransferAsset> {
        install_received_asset_with_limits(
            directory,
            bytes.to_vec(),
            &sha256_hex(bytes),
            bytes.len(),
            TransferResource::Seed,
            limits,
        )
    }

    #[test]
    fn cache_quota_preserves_active_files_and_retires_unpinned_entries() {
        let root = TestDirectory::new("cache-active-pins");
        let old = b"[RandomMap]\nSeed=1\n";
        let current = b"[RandomMap]\nSeed=2\n";
        let next = b"[RandomMap]\nSeed=3\n";
        let limits = cache::Limits {
            bytes: (old.len() * 2) as u64,
            files: 2,
        };
        let old_path = root.path().join(format!("{}.sed", sha256_hex(old)));
        std::fs::write(&old_path, old).unwrap();

        let old_pin = root.path().join(format!(".{}.sed.pin", sha256_hex(old)));
        let other_game = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&old_pin)
            .unwrap();
        other_game.lock_shared().unwrap();
        let active = install_test_seed(root.path(), current, limits).unwrap();
        assert!(install_test_seed(root.path(), next, limits).is_err());
        assert_eq!(std::fs::read(&old_path).unwrap(), old);
        assert!(
            !root
                .path()
                .join(format!("{}.sed", sha256_hex(next)))
                .exists()
        );

        drop(other_game);
        let next = install_test_seed(root.path(), next, limits).unwrap();
        assert!(!old_path.exists());
        assert!(
            !old_pin.exists(),
            "eviction retires its stable lock sidecar"
        );
        let LoadedMapSource::Loose { path, .. } = &active.source else {
            panic!("cached seed");
        };
        let path = path.clone();
        assert_eq!(std::fs::read(&path).unwrap(), current);
        let serialized = serde_json::to_value(&active.source).unwrap();
        assert!(serialized.get("cache_lease").is_none());
        let restored: LoadedMapSource = serde_json::from_value(serialized).unwrap();
        assert_eq!(restored, active.source);
        let retained = active.source.clone();
        drop(active);
        let replacement = b"[RandomMap]\nSeed=4\n";
        assert!(install_test_seed(root.path(), replacement, limits).is_err());
        drop(retained);
        install_test_seed(root.path(), replacement, limits).unwrap();
        assert!(
            !path.exists(),
            "the final source clone releases its cache pin"
        );
        drop(next);
    }

    #[test]
    fn concurrent_cache_installs_cannot_overrun_exact_capacity() {
        let root = TestDirectory::new("cache-concurrent-quota");
        let first = b"[RandomMap]\nSeed=1\n";
        let second = b"[RandomMap]\nSeed=2\n";
        let limits = cache::Limits {
            bytes: first.len() as u64,
            files: 1,
        };
        let barrier = std::sync::Barrier::new(2);
        let results = std::thread::scope(|scope| {
            let one = scope.spawn(|| {
                barrier.wait();
                install_test_seed(root.path(), first, limits)
            });
            let two = scope.spawn(|| {
                barrier.wait();
                install_test_seed(root.path(), second, limits)
            });
            [one.join().unwrap(), two.join().unwrap()]
        });
        assert_eq!(results.iter().filter(|result| result.is_ok()).count(), 1);
        let data: Vec<_> = std::fs::read_dir(root.path())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "sed"))
            .collect();
        assert_eq!(data.len(), 1);
        let installed = std::fs::read(&data[0]).unwrap();
        assert!(installed == first || installed == second);
        assert!(install_test_seed(root.path(), b"[RandomMap]\nSeed=10\n", limits).is_err());
        assert_eq!(std::fs::read(&data[0]).unwrap(), installed);
        assert!(std::fs::read_dir(root.path()).unwrap().all(|entry| {
            !entry
                .unwrap()
                .path()
                .extension()
                .is_some_and(|ext| ext == "tmp")
        }));
        let assets = AssetManager::from_loose_root_for_test(root.path());
        let loaded = results
            .iter()
            .find_map(|result| result.as_ref().ok())
            .unwrap();
        let upload = prepare_transfer_map_source(&loaded.source, &assets).unwrap();
        let replacement = if installed == first { second } else { first };
        drop(results);
        assert!(
            install_test_seed(root.path(), replacement, limits).is_err(),
            "a queued upload must retain the file after setup releases its source"
        );
        assert_eq!(
            upload
                .read(&sha256_hex(&installed), installed.len())
                .unwrap(),
            installed
        );
        install_test_seed(root.path(), replacement, limits).unwrap();
        assert!(
            !data[0].exists(),
            "completed upload releases the final lease"
        );
    }

    #[test]
    fn cache_quota_counts_foreign_files_without_deleting_or_following_them() {
        let root = TestDirectory::new("cache-foreign-files");
        let directory = root.path().join("cache");
        std::fs::create_dir(&directory).unwrap();
        let old = b"[RandomMap]\nSeed=1\n";
        let received = b"[RandomMap]\nSeed=2\n";
        let misleading = format!("{}.sed", sha256_hex(b"[RandomMap]\nSeed=3\n"));
        let old_path = directory.join(format!("{}.sed", sha256_hex(old)));
        std::fs::write(&old_path, old).unwrap();
        std::fs::write(directory.join("notes.txt"), b"keep").unwrap();
        std::fs::write(directory.join(&misleading), b"foreign").unwrap();
        std::fs::write(directory.join(".map-999999-0.tmp"), b"partial").unwrap();
        let orphan = directory.join(format!(".{}.sed.pin", "0".repeat(64)));
        std::fs::write(&orphan, []).unwrap();
        #[cfg(unix)]
        {
            root.write("outside.sed", b"outside");
            std::os::unix::fs::symlink(
                root.path().join("outside.sed"),
                directory.join(format!("{}.sed", sha256_hex(b"[RandomMap]\nSeed=4\n"))),
            )
            .unwrap();
        }
        let limits = cache::Limits {
            bytes: (received.len() + 4 + 7 + 7) as u64,
            files: 4,
        };
        install_test_seed(&directory, received, limits).unwrap();
        assert!(!old_path.exists());
        assert!(!orphan.exists());
        assert_eq!(std::fs::read(directory.join("notes.txt")).unwrap(), b"keep");
        assert_eq!(
            std::fs::read(directory.join(&misleading)).unwrap(),
            b"foreign"
        );
        assert_eq!(
            std::fs::read(directory.join(".map-999999-0.tmp")).unwrap(),
            b"partial"
        );
        assert!(
            install_test_seed(&directory, received, cache::Limits { files: 3, ..limits }).is_err(),
            "a cache hit must also respect a pre-existing over-quota directory"
        );
        #[cfg(unix)]
        {
            assert!(install_test_seed(&directory, b"[RandomMap]\nSeed=4\n", limits).is_err());
            assert_eq!(
                std::fs::read(root.path().join("outside.sed")).unwrap(),
                b"outside"
            );
        }
    }

    #[test]
    fn received_preview_checks_each_edge_before_publication() {
        let root = TestDirectory::new("received-preview-edges");
        let cache = root.path().join("NetworkMaps");

        let wide = crate::assets::pcx_file::encode_direct_rgb(
            u16::MAX,
            1,
            &vec![0; usize::from(u16::MAX) * 3],
        )
        .unwrap();
        assert!(wide.len() < TransferResource::Preview.limit());
        assert!(
            install_received_asset(
                &cache,
                wide.clone(),
                &sha256_hex(&wide),
                wide.len(),
                TransferResource::Preview,
            )
            .is_err()
        );
        let tall = crate::assets::pcx_file::encode_direct_rgb(1, 2049, &vec![0; 2049 * 3]).unwrap();
        assert!(
            install_received_asset(
                &cache,
                tall.clone(),
                &sha256_hex(&tall),
                tall.len(),
                TransferResource::Preview,
            )
            .is_err()
        );
        assert!(!cache.exists());
        let boundary =
            crate::assets::pcx_file::encode_direct_rgb(2048, 1, &vec![0; 2048 * 3]).unwrap();
        assert!(
            install_received_asset(
                &cache,
                boundary.clone(),
                &sha256_hex(&boundary),
                boundary.len(),
                TransferResource::Preview,
            )
            .is_ok()
        );
    }

    #[test]
    fn received_scenarios_reject_binary_and_unrelated_members_before_publication() {
        let root = TestDirectory::new("received-scenario-content");
        let cache = root.path().join("NetworkMaps");
        let mut binary_map = SOURCE_TEST_MAP.to_vec();
        binary_map.extend_from_slice(b"\0MZ\x01");
        let seed = b"[RandomMap]\nSeed=2\n\0MZ\x01".to_vec();
        let opaque_wrapper = make_new_format_mix_bytes(&[
            ("Arena.map", SOURCE_TEST_MAP),
            ("hidden.exe", b"MZ\0\x01"),
        ]);
        let unrelated_wrapper = make_new_format_mix_bytes(&[
            ("Arena.map", SOURCE_TEST_MAP),
            ("other.ini", b"[Other]\nx=1\n"),
        ]);
        let wrapped_seed = make_new_format_mix_bytes(&[("seed.sed", b"[RandomMap]\nSeed=2\n")]);
        for (bytes, resource) in [
            (binary_map, TransferResource::Map),
            (seed, TransferResource::Seed),
            (opaque_wrapper, TransferResource::Map),
            (unrelated_wrapper, TransferResource::Map),
            (wrapped_seed, TransferResource::Seed),
        ] {
            assert!(
                install_received_asset(
                    &cache,
                    bytes.clone(),
                    &sha256_hex(&bytes),
                    bytes.len(),
                    resource,
                )
                .is_err()
            );
        }
        assert!(!cache.exists(), "type rejection precedes cache publication");
        let legacy_seed = b"[RandomMap]\r\nSeed=2\r\n; caf\xe9\t\r\n";
        assert!(
            install_received_asset(
                &cache,
                legacy_seed.to_vec(),
                &sha256_hex(legacy_seed),
                legacy_seed.len(),
                TransferResource::Seed,
            )
            .is_ok(),
            "legacy high-bit text remains supported"
        );
    }

    #[test]
    fn received_wrapper_accounts_for_layout_and_keeps_exact_identity() {
        let root = TestDirectory::new("received-wrapper-layout");
        let bytes = make_new_format_mix_bytes(&[
            (
                "description.ini",
                b"[MultiMaps]\n1=Arena\n[Arena]\nDescription=Test\n",
            ),
            ("Arena.map", SOURCE_TEST_MAP),
        ]);
        let mut checksummed = bytes.clone();
        checksummed[2..4].copy_from_slice(&1u16.to_le_bytes());
        let checksum = crate::util::sha1::sha1_bytes(&checksummed[34..]);
        checksummed.extend_from_slice(&checksum);
        let digest = sha256_hex(&checksummed);
        let loaded =
            install_received_map(root.path(), checksummed.clone(), &digest, checksummed.len())
                .unwrap();
        assert_eq!(
            loaded.source.physical_identity(),
            Some((checksummed.len(), digest.as_str()))
        );
        let LoadedMapSource::Loose { path, .. } = &loaded.source else {
            panic!("cached wrapper");
        };
        assert_eq!(std::fs::read(path).unwrap(), checksummed);

        let mut overlap = bytes.clone();
        overlap[26..30].copy_from_slice(&0u32.to_le_bytes());
        let mut duplicate_id = bytes.clone();
        duplicate_id.copy_within(10..14, 22);
        let mut trailer = bytes;
        trailer.extend_from_slice(b"MZunused");
        let mut bad_checksum = checksummed;
        *bad_checksum.last_mut().unwrap() ^= 1;
        for invalid in [overlap, duplicate_id, trailer, bad_checksum] {
            assert!(
                install_received_map(
                    root.path(),
                    invalid.clone(),
                    &sha256_hex(&invalid),
                    invalid.len()
                )
                .is_err()
            );
        }
    }

    #[test]
    fn transferred_named_retail_wrappers_keep_description_alignment_and_checksum() {
        let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let root = TestDirectory::new("received-retail-wrappers");
        for name in ["Hills.mmx", "Dustbowl.mmx", "RiverRam.yro"] {
            let bytes = assets
                .get(name)
                .unwrap_or_else(|| panic!("missing retail {name}"));
            let digest = sha256_hex(&bytes);
            let loaded = install_received_map(root.path(), bytes.clone(), &digest, bytes.len())
                .unwrap_or_else(|error| panic!("retail {name}: {error}"));
            assert_eq!(
                loaded.source.physical_identity(),
                Some((bytes.len(), digest.as_str()))
            );
        }
    }

    #[test]
    fn seed_and_preview_keep_distinct_verified_loader_formats() {
        let root = TestDirectory::new("received-generated-assets");
        let mut options = crate::map::rmg::RmgOptions::default();
        options.seed = 1234;
        options.normalize();
        let bytes = options.to_sed_bytes(false);
        let digest = sha256_hex(&bytes);
        let loaded = install_received_asset(
            root.path(),
            bytes.clone(),
            &digest,
            bytes.len(),
            TransferResource::Seed,
        )
        .unwrap();
        let TransferContent::Scenario(ini) = loaded.content else {
            panic!("seed INI");
        };
        let mut decoded = crate::map::rmg::RmgOptions::default();
        decoded.apply_sed(&ini, false);
        decoded.normalize();
        assert_eq!(decoded, options);
        let LoadedMapSource::Loose { path, .. } = loaded.source else {
            panic!("physical seed");
        };
        assert_eq!(path.extension().unwrap(), "sed");
        assert!(
            install_received_map(root.path(), bytes.clone(), &digest, bytes.len()).is_err(),
            "a seed is never an authored map"
        );
        let preview =
            crate::assets::pcx_file::encode_direct_rgb(2, 1, &[255, 0, 0, 0, 255, 0]).unwrap();
        let loaded = install_received_asset(
            root.path(),
            preview.clone(),
            &sha256_hex(&preview),
            preview.len(),
            TransferResource::Preview,
        )
        .unwrap();
        let TransferContent::Preview(image) = loaded.content else {
            panic!("preview pixels");
        };
        assert_eq!((image.width, image.height), (2, 1));
        assert_eq!(image.rgba, [255, 0, 0, 255, 0, 255, 0, 255]);
    }

    #[test]
    fn network_logical_names_reject_paths_but_retained_cache_and_local_paths_still_load() {
        assert!(validate_network_map_name("Maps/Arena.map").is_ok());
        assert!(validate_network_map_name("RandMap.Sed").is_ok());
        assert!(validate_network_map_name("../outside.map").is_err());
        assert!(validate_network_map_name("C:\\outside.map").is_err());
        assert!(validate_network_map_name("Maps/com1.map").is_err());
        assert!(validate_network_map_name("Maps/Comet.map").is_ok());
        let root = TestDirectory::new("network-logical-map-name");
        let cache = root.path().join("NetworkMaps");
        let loaded = install_received_map(
            &cache,
            SOURCE_TEST_MAP.to_vec(),
            SOURCE_TEST_MAP_SHA256,
            SOURCE_TEST_MAP.len(),
        )
        .unwrap();
        let LoadedMapSource::Loose { path, .. } = loaded.source else {
            panic!("retained physical source");
        };
        let absolute = path.to_str().unwrap();
        assert!(validate_network_map_name(absolute).is_err());
        let assets = AssetManager::from_loose_root_for_test(root.path());
        let retained = load_network_map_ini(root.path(), absolute, &assets).unwrap();
        assert_eq!(
            retained.source.physical_identity(),
            Some((SOURCE_TEST_MAP.len(), SOURCE_TEST_MAP_SHA256))
        );
        assert!(load_map_by_name_or_path_with_assets(root.path(), absolute, &assets).is_ok());
    }

    #[test]
    fn a_saved_map_path_counts_only_inside_a_map_folder() {
        let game = Path::new("/games/ra2");
        let folder = |path: &Path| saved_map_folder_in([game], path);
        assert_eq!(folder(&game.join("Maps/mission.map")), Some(game));
        assert_eq!(folder(&game.join("../outside/mission.map")), None);
        assert_eq!(folder(Path::new("/games/ra2-other/mission.map")), None);
        assert_eq!(folder(game), None, "the folder itself is no map");
        for unnamed in ["", "/"] {
            let path = Path::new(unnamed).join("mission.map");
            assert_eq!(
                saved_map_folder_in([Path::new(unnamed)], &path),
                None,
                "an unset folder or a root holds nothing: {unnamed:?}"
            );
        }
    }

    #[test]
    fn network_effective_digest_uses_existing_include_expansion_and_rejects_missing_closure() {
        for ares_way in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
            let root = TestDirectory::new("network-map-includes");
            let mut bytes = SOURCE_TEST_MAP.to_vec();
            bytes.extend_from_slice(b"\n[#include]\n0=child.ini\n");
            root.write("Shared.map", &bytes);
            root.write("child.ini", b"[General]\nBuildSpeed=.5\n");
            let a = AssetManager::from_loose_root_for_test(root.path());
            let first = load_network_map_ini(root.path(), "Shared.map", &a).unwrap();
            root.write("child.ini", b"[General]\nBuildSpeed=.7\n");
            let b = AssetManager::from_loose_root_for_test(root.path());
            let second = load_network_map_ini(root.path(), "Shared.map", &b).unwrap();
            assert_eq!(
                first.source.physical_identity(),
                second.source.physical_identity()
            );
            assert_eq!(
                effective_network_map_digest(&first.ini, false, false)
                    != effective_network_map_digest(&second.ini, false, false),
                ares_way
            );
            std::fs::remove_file(root.path().join("child.ini")).unwrap();
            let c = AssetManager::from_loose_root_for_test(root.path());
            assert_eq!(
                load_network_map_ini(root.path(), "Shared.map", &c).is_err(),
                ares_way
            );
            if ares_way {
                root.write("child.ini", SOURCE_TEST_MAP);
                let bytes = b"[#include]\n0=child.ini\n".to_vec();
                let loaded = install_received_map(
                    &root.path().join("cache"),
                    bytes.clone(),
                    &sha256_hex(&bytes),
                    bytes.len(),
                )
                .unwrap();
                let assets = AssetManager::from_loose_root_for_test(root.path());
                let loaded =
                    resolve_network_map_ini(loaded, &assets, false, "Included.map").unwrap();
                validate_network_map_content(&loaded.ini, false).unwrap();
            }
        }
    }

    #[test]
    fn received_map_is_verified_before_atomic_publication_and_cache_reuse() {
        let root = TestDirectory::new("received-map");
        let cache = root.path().join("NetworkMaps");
        assert!(
            install_received_map(
                &cache,
                SOURCE_TEST_MAP.to_vec(),
                &"0".repeat(64),
                SOURCE_TEST_MAP.len()
            )
            .is_err()
        );
        assert!(!cache.exists());
        assert!(
            install_received_map(&cache, b"not a map".to_vec(), &sha256_hex(b"not a map"), 9)
                .is_err()
        );
        assert!(!cache.exists());
        let loaded = install_received_map(
            &cache,
            SOURCE_TEST_MAP.to_vec(),
            SOURCE_TEST_MAP_SHA256,
            SOURCE_TEST_MAP.len(),
        )
        .unwrap();
        assert_eq!(
            loaded.source.physical_identity(),
            Some((SOURCE_TEST_MAP.len(), SOURCE_TEST_MAP_SHA256))
        );
        let LoadedMapSource::Loose { path, .. } = &loaded.source else {
            panic!("local file");
        };
        assert!(path.is_absolute());
        assert_eq!(
            path.file_name().unwrap().to_str().unwrap(),
            format!("{SOURCE_TEST_MAP_SHA256}.map")
        );
        let load = || {
            load_received_asset(
                &cache,
                SOURCE_TEST_MAP_SHA256,
                SOURCE_TEST_MAP.len(),
                TransferResource::Map,
            )
        };
        assert!(load().is_ok());
        std::fs::write(path, b"damaged").unwrap();
        assert!(load().is_err());
        install_received_map(
            &cache,
            SOURCE_TEST_MAP.to_vec(),
            SOURCE_TEST_MAP_SHA256,
            SOURCE_TEST_MAP.len(),
        )
        .unwrap();
        assert_eq!(
            std::fs::read_dir(&cache)
                .unwrap()
                .filter(|entry| {
                    let path = entry.as_ref().unwrap().path();
                    path.file_name().unwrap() != ".jimao-cache.lock"
                        && !path.extension().is_some_and(|ext| ext == "pin")
                })
                .count(),
            1,
            "no staged files escape"
        );
    }

    #[test]
    fn jol_catalog_resolves_the_registered_mod_map_for_preview_and_play() {
        use crate::assets::asset_manager::MediaArchiveMode;
        use crate::assets::client_install::ClientInstall;
        use crate::util::mod_definition::ResourceConfig;

        let base = crate::assets::asset_manager::test_support::audio_test_install("jol-catalog-base");
        let selected_mod = TestDirectory::new("jol-catalog-mod");
        for folder in ["Resources", "INI", "Maps/Sub"] {
            std::fs::create_dir_all(selected_mod.path().join(folder)).unwrap();
        }
        selected_mod.write(
            "Resources/ClientDefinitions.ini",
            b"[Settings]\nMPMapsPath=INI/MPMaps.ini\n",
        );
        selected_mod.write(
            "INI/MPMaps.ini",
            b"[GameModes]\n0=Default\n[MultiMaps]\n0=Maps/Sub/Arena\n",
        );
        selected_mod.write("Maps/Sub/Arena.map", SOURCE_TEST_MAP);
        selected_mod.write("Maps/Sub/Unlisted.map", SOURCE_TEST_MAP);
        let client_install = ClientInstall::read(selected_mod.path()).unwrap().unwrap();
        let assets = AssetManager::with_mod(
            base.path(),
            Some(selected_mod.path()),
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap()
        .with_mod_sources(&ResourceConfig {
            client_install: Some(std::sync::Arc::new(client_install)),
            ..Default::default()
        });
        let gameplay = load_jol_map_with_assets(base.path(), "maps/sub/arena.map", &assets).unwrap();
        let metadata =
            load_jol_map_ini_with_assets(base.path(), "Maps/Sub/Arena.map", &assets).unwrap();
        assert_eq!(gameplay.map.ini.content_hash(), metadata.ini.content_hash());
        assert_eq!(gameplay.source, metadata.source);
        assert_eq!(
            metadata.source.physical_identity(),
            Some((SOURCE_TEST_MAP.len(), SOURCE_TEST_MAP_SHA256))
        );
        assert!(
            load_jol_map_with_assets(base.path(), "Maps/Sub/Unlisted.map", &assets)
                .err()
                .unwrap()
                .to_string()
                .contains("not in the local client catalog")
        );
    }

    #[test]
    fn asset_aware_map_readers_use_the_selected_mod_without_global_setup() {
        use crate::assets::asset_manager::MediaArchiveMode;

        let base = crate::assets::asset_manager::test_support::audio_test_install("map-base");
        let selected_mod = TestDirectory::new("map-selected-mod");
        let base_map = [SOURCE_TEST_MAP, b"[Basic]\nName=Base arena\n"].concat();
        let mod_map = [SOURCE_TEST_MAP, b"[Basic]\nName=Mod arena\n"].concat();
        std::fs::write(base.path().join("Arena.map"), &base_map).unwrap();
        selected_mod.write("ARENA.MAP", &mod_map);
        let assets = AssetManager::with_mod(
            base.path(),
            Some(selected_mod.path()),
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();

        let gameplay =
            load_map_by_name_or_path_with_assets(base.path(), "Arena.map", &assets).unwrap();
        let metadata =
            load_map_ini_by_name_or_path_with_assets(base.path(), "Arena.map", &assets).unwrap();
        let network = load_network_map_ini(base.path(), "Arena.map", &assets).unwrap();
        let identity = map_source_identity(base.path(), "Arena.map", &assets).unwrap();
        for ini in [&gameplay.map.ini, &metadata.ini, &network.ini] {
            assert_eq!(
                ini.section_or_empty("Basic").read_name("Name", 128),
                Some("Mod arena")
            );
        }
        let digest = sha256_hex(&mod_map);
        for source in [
            &gameplay.source,
            &metadata.source,
            &network.source,
            &identity,
        ] {
            let LoadedMapSource::Loose { path, .. } = source else {
                panic!("the selected mod's loose map must win");
            };
            assert_eq!(path.parent(), Some(selected_mod.path()));
            assert_eq!(
                source.physical_identity(),
                Some((mod_map.len(), digest.as_str()))
            );
        }

        let original = AssetManager::new(base.path(), MediaArchiveMode::STOCK_DIGITAL).unwrap();
        let metadata =
            load_map_ini_by_name_or_path_with_assets(base.path(), "Arena.map", &original).unwrap();
        assert_eq!(
            metadata
                .ini
                .section_or_empty("Basic")
                .read_name("Name", 128),
            Some("Base arena")
        );
    }

    #[test]
    fn a_saved_map_is_read_again_only_when_its_bytes_are_the_saved_ones() {
        use crate::assets::asset_manager::MediaArchiveMode;

        let base = crate::assets::asset_manager::test_support::audio_test_install("map-reread");
        let map = [SOURCE_TEST_MAP, b"[JimUI]\nParts=Score\n"].concat();
        std::fs::write(base.path().join("Arena.map"), &map).unwrap();
        let assets = AssetManager::new(base.path(), MediaArchiveMode::STOCK_DIGITAL).unwrap();
        let saved = map_source_identity(base.path(), "Arena.map", &assets).unwrap();

        let ini = reread_saved_map_ini(&saved, base.path(), None, &assets)
            .unwrap()
            .expect("an authored map");
        assert!(ini.section("JimUI").is_some());

        std::fs::write(base.path().join("Arena.map"), SOURCE_TEST_MAP).unwrap();
        assert!(reread_saved_map_ini(&saved, base.path(), None, &assets).is_err());

        let generated = LoadedMapSource::Generated {
            seed_name: "RandMap.Sed".into(),
            seed_source: None,
        };
        assert!(
            reread_saved_map_ini(&generated, base.path(), None, &assets)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn ini_directives_map_gameplay_and_metadata_follow_build_capability() {
        for ares_way in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
            let dir = TestDirectory::new("map-ini-directives");
            let root = [
                SOURCE_TEST_MAP,
                b"[#include]\n0=rules-extra.ini\n[Unit]\n$Inherits=Base\nOwn=map\n",
            ]
            .concat();
            dir.write("Arena.map", &root);
            dir.write(
                "rules-extra.ini",
                b"[Basic]\nName=Included name\n[Base]\nStrength=250\nOwn=parent\n",
            );
            let assets = AssetManager::from_loose_root_for_test(dir.path());
            let loaded =
                load_map_by_name_or_path_with_assets(dir.path(), "Arena.map", &assets).unwrap();
            let metadata =
                load_map_ini_by_name_or_path_with_assets(dir.path(), "Arena.map", &assets).unwrap();
            assert_eq!(loaded.map.ini.content_hash(), metadata.ini.content_hash());
            let ares_include = ares_way;
            assert_eq!(
                loaded
                    .map
                    .ini
                    .section_or_empty("Unit")
                    .read_int("Strength", 0),
                if ares_include { 250 } else { 0 }
            );
            assert_eq!(
                loaded
                    .map
                    .ini
                    .section_or_empty("Unit")
                    .read_name("Own", 128),
                Some("map")
            );
            assert_eq!(
                loaded
                    .map
                    .ini
                    .section_or_empty("Basic")
                    .read_name("Name", 128),
                ares_include.then_some("Included name")
            );
            assert_eq!(
                serde_json::to_value(&loaded.source).unwrap(),
                serde_json::to_value(&metadata.source).unwrap()
            );
        }
    }

    #[test]
    fn loose_map_source_retains_consumed_bytes_after_file_changes() {
        let directory = TestDirectory::new("loose-source");
        directory.write("Arena.map", SOURCE_TEST_MAP);
        let loaded = local_map_path(directory.path(), "Arena")
            .and_then(|path| read_loose_map_input(&path))
            .and_then(decode_map)
            .expect("resolve extension and load loose map");
        directory.write("Arena.map", b"file replaced after map load");

        assert_eq!(loaded.map.header.theater, "TEMPERATE");
        assert_eq!(
            loaded.source,
            LoadedMapSource::Loose {
                cache_lease: Default::default(),
                path: directory.path().join("Arena.map"),
                payload_len: SOURCE_TEST_MAP.len(),
                source_sha256: SOURCE_TEST_MAP_SHA256.to_string(),
            }
        );
    }

    #[test]
    fn asset_fallback_keeps_the_loose_wrappers_path_and_bytes() {
        let direct = TestDirectory::new("empty-direct-root");
        let loose = TestDirectory::new("asset-wrapper");
        let wrapper = make_new_format_mix_bytes(&[("Arena.map", SOURCE_TEST_MAP)]);
        loose.write("Arena.mmx", &wrapper);
        let assets = AssetManager::from_loose_root_for_test(loose.path());
        let name = "ARENA.MMX";
        let metadata =
            load_map_ini_by_name_or_path_with_assets(direct.path(), name, &assets).unwrap();
        let digest = sha256_hex(&wrapper);
        assert_eq!(
            metadata.source,
            LoadedMapSource::Loose {
                path: loose.path().join("Arena.mmx"),
                payload_len: wrapper.len(),
                source_sha256: digest.clone(),
                cache_lease: Default::default(),
            }
        );

        let gameplay = load_map_by_name_or_path_with_assets(direct.path(), name, &assets).unwrap();
        assert_eq!(gameplay.map.header.theater, "TEMPERATE");
        assert_eq!(gameplay.map.ini.content_hash(), metadata.ini.content_hash());
        assert_eq!(gameplay.source, metadata.source);

        let upload = prepare_transfer_map_source(&metadata.source, &assets).unwrap();
        loose.write("Arena.mmx", SOURCE_TEST_MAP);
        assert!(upload.read(&digest, wrapper.len()).is_err());
    }

    #[test]
    fn loose_wrapped_map_hashes_container_and_preserves_map_entry_selection() {
        let directory = TestDirectory::new("wrapped-source");

        let description = format!("[MultiMaps]\n1={}\n", "description".repeat(30));
        let archive = make_new_format_mix_bytes(&[
            ("description.ini", description.as_bytes()),
            ("Arena.MAP", SOURCE_TEST_MAP),
        ]);
        directory.write("Arena.mmx", &archive);
        directory.write("broken.mmx", b"not a map");
        let loaded = try_load_mmx(directory.path(), &["broken.mmx", "Arena.mmx"])
            .expect("skip failed candidate and load wrapped map");

        assert_eq!(loaded.map.header.theater, "TEMPERATE");
        assert_eq!(
            loaded.source,
            LoadedMapSource::Loose {
                cache_lease: Default::default(),
                path: directory.path().join("Arena.mmx"),
                payload_len: archive.len(),
                source_sha256: sha256_hex(&archive),
            }
        );
        assert_ne!(sha256_hex(&archive), SOURCE_TEST_MAP_SHA256);
        let metadata = read_map_ini_for_metadata(&directory.path().join("Arena.mmx"))
            .expect("metadata scan selects the same map entry");
        assert!(metadata.section("Map").is_some());
        let direct = map_file::load_from_path(&directory.path().join("Arena.mmx"))
            .expect("shared disk loader retains wrapped map support");
        assert_eq!(direct.header.theater, loaded.map.header.theater);
    }

    #[test]
    fn metadata_selection_does_not_require_decodable_terrain() {
        let directory = TestDirectory::new("metadata-only");
        let ini = b"[Map]\nTheater=SNOW\n[Basic]\nName=Metadata only\n";
        directory.write("Metadata.map", ini);
        directory.write(
            "Metadata.mmx",
            &make_new_format_mix_bytes(&[("Metadata.MAP", ini)]),
        );
        for name in ["Metadata.map", "Metadata.mmx"] {
            let path = directory.path().join(name);
            let metadata = read_map_ini_for_metadata(&path).expect("lightweight metadata");
            assert_eq!(
                metadata.section("Map").unwrap().get_for_test("Theater"),
                Some("SNOW")
            );
            assert!(map_file::load_from_path(&path).is_err());
        }
    }

    #[test]
    fn archived_map_source_hashes_extracted_entry_not_container() {
        let directory = TestDirectory::new("mix-source");
        let archive = make_new_format_mix_bytes(&[("Arena.MAP", SOURCE_TEST_MAP)]);
        directory.write("Arena.YRO", &archive);
        let mut assets = AssetManager::from_loose_root_for_test(directory.path());
        assert!(
            assets
                .register_loose_yro_archive(&directory.path().join("Arena.YRO"))
                .expect("register scenario archive")
        );
        let loaded = load_map_by_name_or_path_with_assets(directory.path(), "Arena.MAP", &assets)
            .expect("load actual archived map entry");

        assert_eq!(loaded.map.header.theater, "TEMPERATE");
        assert_eq!(
            loaded.source,
            LoadedMapSource::Mix {
                logical_name: "Arena.MAP".to_string(),
                source_archive: "Arena.YRO".to_string(),
                entry_id: mix_hash("Arena.MAP"),
                payload_len: SOURCE_TEST_MAP.len(),
                source_sha256: SOURCE_TEST_MAP_SHA256.to_string(),
            }
        );
        assert_ne!(sha256_hex(&archive), SOURCE_TEST_MAP_SHA256);
    }

    #[test]
    fn map_source_manifest_preserves_actual_mix_lookup_facts() {
        let source = LoadedMapSource::Mix {
            logical_name: "Fight.MAP".to_string(),
            source_archive: "multimd.mix".to_string(),
            entry_id: 0x9306_F050_u32 as i32,
            payload_len: 91_254,
            source_sha256: "d751dce7cd3611077e9228c33235f39c71681fff6ac08ca1f716d963ad6ce070"
                .to_string(),
        };
        let json = serde_json::to_value(source).expect("serialize source");

        assert_eq!(json["kind"], "mix");
        assert_eq!(json["logical_name"], "Fight.MAP");
        assert_eq!(json["source_archive"], "multimd.mix");
        assert_eq!(json["entry_id"], 0x9306_F050_u32 as i32);
        assert_eq!(json["payload_len"], 91_254);
        assert_eq!(
            json["source_sha256"],
            "d751dce7cd3611077e9228c33235f39c71681fff6ac08ca1f716d963ad6ce070"
        );
    }
}
