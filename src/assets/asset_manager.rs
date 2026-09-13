use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use crate::assets::audio_bag::AudioIndex;
use crate::assets::client_install::ClientInstall;
use crate::assets::error::AssetError;
use crate::assets::mix_archive::{MixArchive, SharedBytes};
use crate::assets::mix_hash::mix_hash;
use crate::util::archive_names::ArchiveNames;
use crate::util::ini_roots::{IniProfile, IniRootConfig};
use crate::util::mod_definition::{ModDefinition, ResourceConfig};

#[cfg(all(test, tests_assets))]
#[path = "asset_manager_ares_sidebar_tests.rs"]
mod ares_sidebar_tests;

#[cfg(all(test, tests_assets))]
#[path = "asset_manager_audio_bags_tests.rs"]
mod audio_bags_tests;

#[cfg(all(test, tests_assets))]
#[path = "asset_manager_install_tests.rs"]
mod install_inspection_tests;

#[derive(Clone)]
struct NamedArchive {

    name: String,

    archive: MixArchive,
}

#[cfg_attr(any(test, feature = "test-support"), derive(Clone))]
struct LooseAsset {
    path: PathBuf,
    source_name: String,
    bytes: OnceLock<Option<Arc<[u8]>>>,
    installation_copy: Option<Box<LooseAsset>>,
}

impl LooseAsset {

    fn snapshot(&self) -> &Option<Arc<[u8]>> {
        self.bytes.get_or_init(|| {
            self.read_snapshot(None)
                .expect("unbounded asset snapshots cannot exceed a read limit")
        })
    }

    fn read(&self, maximum: Option<usize>) -> Result<Arc<[u8]>, AssetError> {
        let Some(maximum) = maximum else {
            return Ok(crate::util::file_system::read(&self.path)?.into());
        };
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        {
            crate::util::file_system::read_shared_admitted(&self.path, |len| {
                check_asset_read_limit(len, maximum)
            })
        }
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        {
            use std::io::Read;
            let file = std::fs::File::open(&self.path)?;
            check_asset_read_limit(file.metadata()?.len(), maximum)?;
            let mut bytes = Vec::new();

            file.take((maximum as u64).saturating_add(1))
                .read_to_end(&mut bytes)?;
            check_asset_read_limit(bytes.len() as u64, maximum)?;
            Ok(bytes.into())
        }
    }

    fn read_snapshot(&self, maximum: Option<usize>) -> Result<Option<Arc<[u8]>>, AssetError> {
        match self.read(maximum) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(AssetError::Io(err)) => {
                log::debug!("Skipping loose {}: {}", self.path.display(), err);
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    fn bytes(&self) -> Option<&[u8]> {
        self.snapshot().as_deref()
    }

    fn bytes_bounded(&self, maximum: usize) -> Result<Option<&[u8]>, AssetError> {
        if self.bytes.get().is_none() {
            let snapshot = self.read_snapshot(Some(maximum))?;

            let _ = self.bytes.set(snapshot);
        }
        let bytes = self
            .bytes
            .get()
            .expect("snapshot was initialized")
            .as_deref();
        if let Some(bytes) = bytes {
            check_asset_read_limit(bytes.len() as u64, maximum)?;
        }
        Ok(bytes)
    }
}

fn check_asset_read_limit(actual: u64, maximum: usize) -> Result<(), AssetError> {
    if actual > maximum as u64 {
        return Err(AssetError::ReadLimitExceeded { maximum, actual });
    }
    Ok(())
}

#[derive(Clone, Copy)]
struct AssetLocation {
    archive_index: usize,
    entry_id: i32,
}

enum NamedArchiveLocation {
    Registered,
    Loose(PathBuf),

    Catalogued(usize),

    Nested {
        parent_index: usize,
        entry_id: i32,
    },
}

#[derive(Clone)]
pub struct PinnedNames {

    names: HashSet<i32>,

    archives: Vec<NamedArchive>,

    found: HashMap<i32, usize>,
}

impl PinnedNames {

    pub fn new<'a>(
        names: impl IntoIterator<Item = &'a str>,
        archives: impl IntoIterator<Item = (String, Cow<'a, MixArchive>)>,
    ) -> Self {
        let names: HashSet<i32> = names.into_iter().map(mix_hash).collect();
        let archives: Vec<_> = archives.into_iter().collect();
        let mut kept = Vec::with_capacity(archives.len());
        let mut found = HashMap::with_capacity(archives.len());
        for (name, archive) in archives {
            let position = kept.len();
            let mut first = false;
            use std::collections::hash_map::Entry;
            for &id in &names {
                // Vacant entry probes once; skip archives that already resolved the id.
                if let Entry::Vacant(slot) = found.entry(id)
                    && archive.contains_id(id)
                {
                    slot.insert(position);
                    first = true;
                }
            }
            if first {
                kept.push(NamedArchive {
                    name,
                    archive: archive.into_owned(),
                });
            }
        }
        Self {
            names,
            archives: kept,
            found,
        }
    }
}

pub struct UnmountedArchive<'a> {

    pub source: String,

    pub archive: Option<Cow<'a, MixArchive>>,
}

fn nested_archive<'a>(parent: &MixArchive, id: i32) -> Option<Cow<'a, MixArchive>> {
    parent
        .nested_archive_by_id(id)
        .ok()
        .flatten()
        .map(Cow::Owned)
}

#[derive(Default)]
struct WildcardMount {
    matched: bool,
    first_registered: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct AssetResolutionRef<'a> {
    pub bytes: &'a [u8],
    pub source_archive: &'a str,
    pub entry_id: i32,
}

#[derive(Clone, Copy)]
pub(crate) enum ResolvedAssetFile<'a> {
    Loose {
        path: &'a Path,
        entry: AssetResolutionRef<'a>,
    },
    Mix(AssetResolutionRef<'a>),
}

impl<'a> ResolvedAssetFile<'a> {
    fn entry(self) -> AssetResolutionRef<'a> {
        match self {
            Self::Loose { entry, .. } | Self::Mix(entry) => entry,
        }
    }
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub(crate) enum UnkeptAssetFile<'a> {

    Loose(ResolvedAssetFile<'a>),
    Mix {
        bytes: SharedBytes,
        source_archive: &'a str,
        entry_id: i32,
    },
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
impl<'a> UnkeptAssetFile<'a> {

    pub(crate) fn source_archive(&self) -> &'a str {
        match *self {
            Self::Loose(file) => file.entry().source_archive,
            Self::Mix { source_archive, .. } => source_archive,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AudioSourceIdentity {
    pub source_archive: String,
    pub entry_id: i32,
    pub payload_len: usize,
    pub source_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct AudioIndexSources {
    pub idx: AudioSourceIdentity,
    pub bag: AudioSourceIdentity,
}

pub struct LoadedAudioIndex {
    pub index: AudioIndex,
    pub sources: AudioIndexSources,

    pub additional_sources: Vec<AudioIndexSources>,
}

pub fn load_audio_index_pair(
    idx: AssetResolutionRef<'_>,
    bag: AssetResolutionRef<'_>,
) -> Result<LoadedAudioIndex, AssetError> {
    let sources = audio_index_sources(idx, bag);
    let index = AudioIndex::from_idx_bag(idx.bytes, bag.bytes.to_vec()).ok_or_else(|| {
        AssetError::ParseError {
            format: "audio.idx".to_owned(),
            detail: format!("unsupported or truncated index from {}", idx.source_archive),
        }
    })?;
    Ok(LoadedAudioIndex {
        index,
        sources,
        additional_sources: Vec::new(),
    })
}

fn audio_index_sources(
    idx: AssetResolutionRef<'_>,
    bag: AssetResolutionRef<'_>,
) -> AudioIndexSources {
    let identity = |source: AssetResolutionRef<'_>| AudioSourceIdentity {
        source_archive: source.source_archive.to_owned(),
        entry_id: source.entry_id,
        payload_len: source.bytes.len(),
        source_sha256: crate::util::sha256::sha256_hex(source.bytes),
    };
    AudioIndexSources {
        idx: identity(idx),
        bag: identity(bag),
    }
}

#[cfg_attr(any(test, feature = "test-support"), derive(Clone))]
struct SelectedAudioFile {
    source_archive: String,
    entry_id: i32,
    loose_name: Option<String>,
}

#[derive(Default)]
#[cfg_attr(any(test, feature = "test-support"), derive(Clone))]
struct SelectedAudioPair {
    idx: Option<SelectedAudioFile>,
    bag: Option<SelectedAudioFile>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaArchiveMode {

    Numbered { media_index: i32 },

    CdWildcard,
}

impl MediaArchiveMode {

    pub const STOCK_DIGITAL: Self = Self::Numbered { media_index: 2 };
}

#[derive(Clone, Debug)]
pub struct MixFileLoad {
    pub bytes: Arc<[u8]>,
    pub source_archive: Arc<str>,
    #[cfg(test)]
    pub entry_id: i32,
}

pub struct AssetManager {

    archives: Vec<NamedArchive>,

    deferred_md_archives: Vec<String>,

    archive_catalog: Vec<NamedArchive>,

    lookup_index: HashMap<i32, AssetLocation>,

    mix_file_cache: Mutex<HashMap<i32, MixFileLoad>>,

    loose_files: HashMap<String, LooseAsset>,

    audio_pairs: Vec<SelectedAudioPair>,

    ini_roots: crate::util::ini_roots::IniRoots,

    archive_names: ArchiveNames,

    active_theater: Option<String>,
    active_theater_archives: Vec<String>,
    active_sidebar_archives: Vec<String>,

    ra2_dir: PathBuf,

    mod_dir: Option<crate::util::mod_package::ModFolder>,
    client_install: Option<Arc<ClientInstall>>,

    ares_setting: crate::util::ares_launch::AresSetting,

    kratos_setting: crate::util::kratos_launch::KratosSetting,

    npatch_setting: crate::util::npatch_launch::NpatchSetting,

    pinned_names: Option<PinnedNames>,
}

#[cfg(any(test, feature = "test-support"))]
impl Clone for AssetManager {
    fn clone(&self) -> Self {
        Self {
            archives: self.archives.clone(),
            deferred_md_archives: self.deferred_md_archives.clone(),
            archive_catalog: self.archive_catalog.clone(),
            lookup_index: self.lookup_index.clone(),
            mix_file_cache: Mutex::new(
                self.mix_file_cache
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .clone(),
            ),
            loose_files: self.loose_files.clone(),
            audio_pairs: self.audio_pairs.clone(),
            ini_roots: self.ini_roots.clone(),
            archive_names: self.archive_names.clone(),
            active_theater: self.active_theater.clone(),
            active_theater_archives: self.active_theater_archives.clone(),
            active_sidebar_archives: self.active_sidebar_archives.clone(),
            ra2_dir: self.ra2_dir.clone(),
            mod_dir: self.mod_dir.clone(),
            client_install: self.client_install.clone(),
            ares_setting: self.ares_setting,
            kratos_setting: self.kratos_setting,
            npatch_setting: self.npatch_setting,
            pinned_names: self.pinned_names.clone(),
        }
    }
}

struct SavedLoadLookupAuthority {
    pinned_names: Option<PinnedNames>,
    archives: Vec<NamedArchive>,
    active_theater: Option<String>,
    active_theater_archives: Vec<String>,
    active_sidebar_archives: Vec<String>,
}

const SIDEBAR_RETIRED_PALETTES: [&str; 5] = [
    "YRII.PAL",
    "OBSERVER.PAL",
    "SIDEBAR.PAL",
    "SIDEBAR.PAL",
    "UIBKGD.PAL",
];

const KNOWN_NESTED_MIX_NAMES: &[&str] = &[
    "audio.mix",
    "audiomd.mix",
    "cache.mix",
    "cachemd.mix",
    "cameo.mix",
    "cameomd.mix",
    "cameos.mix",
    "conquer.mix",
    "conqmd.mix",
    "des.mix",
    "desert.mix",
    "generic.mix",
    "genermd.mix",
    "isodes.mix",
    "isodesmd.mix",
    "isogen.mix",
    "isogenmd.mix",
    "isolun.mix",
    "isolunmd.mix",
    "isosnomd.mix",
    "isosnow.mix",
    "isotemp.mix",
    "isotem.mix",
    "isotemmd.mix",
    "isourb.mix",
    "isourbmd.mix",
    "isoubn.mix",
    "isoubnmd.mix",
    "load.mix",
    "loadmd.mix",
    "local.mix",
    "localmd.mix",
    "lun.mix",
    "lunar.mix",
    "neutral.mix",
    "ntrlmd.mix",
    "sidec01.mix",
    "sidec01md.mix",
    "sidec02.mix",
    "sidec02md.mix",
    "sidenc01.mix",
    "sidenc02.mix",
    "sno.mix",
    "snow.mix",
    "snowmd.mix",
    "tem.mix",
    "temperat.mix",
    "ubn.mix",
    "urb.mix",
    "urban.mix",
    "urbann.mix",
];

pub const MASTER_ARCHIVES: [&str; 2] = ["ra2md.mix", "ra2.mix"];

pub(crate) fn is_md_startup_archive(name: &str) -> bool {
    let stem = name
        .rsplit_once('.')
        .map_or(name, |(stem, _)| stem)
        .to_ascii_lowercase();

    let core = stem.trim_end_matches(|c: char| c.is_ascii_digit());
    core.ends_with("md") && core.len() > 2
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveIssue {
    pub name: String,
    pub required: bool,
    pub detail: String,
}

enum StartupArchivePolicy<'a> {
    OptionalWarnings,
    Inspect(&'a mut Vec<ArchiveIssue>),
    #[cfg(test)]
    FailFast,
}

pub fn holds_master_archives(dir: &Path) -> bool {
    MASTER_ARCHIVES
        .iter()
        .all(|name| crate::util::case_insensitive_path::find(dir, name).is_some())
}

pub fn mod_resources(
    dir: &crate::util::mod_package::ModFolder,
    definition: &ModDefinition,
    base: &IniRootConfig,
) -> Result<ResourceConfig, String> {
    mod_resources_for_media(dir, definition, base, MediaArchiveMode::STOCK_DIGITAL)
}

pub fn mod_resources_for_media(
    dir: &crate::util::mod_package::ModFolder,
    definition: &ModDefinition,
    base: &IniRootConfig,
    media_mode: MediaArchiveMode,
) -> Result<ResourceConfig, String> {
    let mut resources = definition.resources(base);
    resources.mod_folder = Some(dir.clone());
    if definition.declares_loading() {
        return Ok(resources);
    }
    let (client, dlls) = ClientInstall::read_with_resource_dlls(dir)?;
    if let Some(client) = client {
        let has_file = |name| {
            crate::util::case_insensitive_path::find(dir, name)
                .is_some_and(crate::util::file_system::is_file)
        };

        resources.requires_ares = has_file("ares.dll") && has_file("ares.dll.inj");
        resources.client_install = Some(Arc::new(client));
    } else if base.profile != IniProfile::Custom
        && super::numbered_mod_resources::uses_classic_ra2(dir)?
    {

        let ini = &mut resources.ini;
        ini.profile = IniProfile::Custom;
        ini.rules = Some("rules.ini".into());
        ini.art = Some("art.ini".into());
        ini.ai = Some("ai.ini".into());
        ini.modes.get_or_insert_with(|| "mpmodes.ini".into());
        ini.map_catalog.get_or_insert_with(|| "missions.pkt".into());
        resources.archives.expansion_prefix = "expand".into();
        resources.archives.multiplayer = "multi.mix".into();
    }
    if base.profile != IniProfile::Ra2 && !crate::util::ra2_launch::enabled() {
        super::mod_filenames::apply(dir, &dlls, &mut resources, media_mode)?;
    }
    Ok(resources)
}

impl AssetManager {
    pub fn client_install(&self) -> Option<&ClientInstall> {
        self.client_install.as_deref()
    }

    pub fn with_mod_sources(mut self, config: &ResourceConfig) -> Self {
        if let Some(folder) = &config.mod_folder {
            self.mod_dir = Some(folder.clone());
        }
        self.client_install = config.client_install.clone();
        self
    }

    pub fn with_resource_config(self, config: &ResourceConfig) -> Result<Self, AssetError> {
        self.with_mod_sources(config).with_ini_roots(&config.ini)
    }

    pub fn with_ini_roots(
        mut self,
        config: &crate::util::ini_roots::IniRootConfig,
    ) -> Result<Self, AssetError> {
        self.ini_roots = config
            .resolve(|name| {
                self.resolve_ref(name)
                    .is_some_and(|source| !source.bytes.is_empty())
            })
            .map_err(|detail| AssetError::ParseError {
                format: "INI root selection".into(),
                detail,
            })?;
        log::info!("Selected INI roots: {:?}", self.ini_roots);
        Ok(self)
    }

    pub fn with_selected_ini_roots(mut self, roots: crate::util::ini_roots::IniRoots) -> Self {
        self.ini_roots = roots;
        self
    }

    pub fn ini_roots(&self) -> &crate::util::ini_roots::IniRoots {
        &self.ini_roots
    }

    pub fn archive_names(&self) -> &ArchiveNames {
        &self.archive_names
    }

    pub fn mod_selected(&self) -> bool {
        self.mod_dir.is_some()
    }

    pub fn from_mod_folder(&self, file: &str) -> bool {
        self.mod_loose_asset(file).is_some()
    }

    pub fn mod_dir(&self) -> Option<&Path> {
        self.mod_dir.as_deref()
    }

    pub fn ships_ares(&self) -> bool {
        use crate::util::ares_launch::AresSetting;
        match self.ares_setting {
            AresSetting::On => true,
            AresSetting::Off => false,
            AresSetting::Auto => self.ares_mix_mounted(),
        }
    }

    pub fn ares_mix_mounted(&self) -> bool {
        self.archives
            .iter()
            .any(|archive| archive_name_matches(&archive.name, "ares.mix"))
    }

    pub fn ares_setting(&self) -> crate::util::ares_launch::AresSetting {
        self.ares_setting
    }

    pub fn kratos_setting(&self) -> crate::util::kratos_launch::KratosSetting {
        self.kratos_setting
    }

    pub fn npatch_setting(&self) -> crate::util::npatch_launch::NpatchSetting {
        self.npatch_setting
    }

    pub fn set_kratos_setting(&mut self, setting: crate::util::kratos_launch::KratosSetting) {
        self.kratos_setting = setting;
    }

    pub fn set_npatch_setting(&mut self, setting: crate::util::npatch_launch::NpatchSetting) {
        self.npatch_setting = setting;
    }

    pub fn auto_mounts_ares(&self) -> bool {
        self.mod_selected() && self.loose_path("ares.mix").is_some()
    }

    pub fn open_for_play(&self) {
        crate::util::ares_launch::open_for_play(self.ships_ares());
    }

    pub fn from_ini_probe_root(ra2_dir: &Path) -> Result<Self, AssetError> {
        Self::from_roots(ra2_dir, None)
    }

    fn from_roots(ra2_dir: &Path, mod_dir: Option<&Path>) -> Result<Self, AssetError> {
        let mut loose_files = Self::open_loose_root(ra2_dir)?;
        if let Some(mod_dir) = mod_dir {

            for (name, mut asset) in Self::open_loose_root(mod_dir)? {
                asset.installation_copy = loose_files.remove(&name).map(Box::new);
                loose_files.insert(name, asset);
            }
        }
        Ok(Self {
            archives: Vec::new(),
            deferred_md_archives: Vec::new(),
            archive_catalog: Vec::new(),
            lookup_index: HashMap::new(),
            mix_file_cache: Mutex::new(HashMap::new()),
            loose_files,
            audio_pairs: Vec::new(),
            ini_roots: Default::default(),
            archive_names: Default::default(),
            active_theater: None,
            active_theater_archives: Vec::new(),
            active_sidebar_archives: Vec::new(),
            ra2_dir: ra2_dir.to_path_buf(),
            mod_dir: mod_dir
                .map(|dir| crate::util::mod_package::ModFolder::loose(dir.to_path_buf())),
            client_install: None,
            ares_setting: Default::default(),
            kratos_setting: Default::default(),
            npatch_setting: Default::default(),
            pinned_names: None,
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn from_loose_root_for_test(ra2_dir: &Path) -> Self {
        let mut manager = Self::from_ini_probe_root(ra2_dir).expect("open loose test root");
        manager.select_audio_pair();
        manager
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn from_loose_root_with_ares_for_test(ra2_dir: &Path) -> Self {
        let mut manager = Self::from_loose_root_for_test(ra2_dir);
        manager.ares_setting = crate::util::ares_launch::AresSetting::On;
        manager
    }

    pub fn new(ra2_dir: &Path, media_mode: MediaArchiveMode) -> Result<Self, AssetError> {
        Self::with_mod(ra2_dir, None, media_mode)
    }

    pub fn with_mod(
        ra2_dir: &Path,
        mod_dir: Option<&Path>,
        media_mode: MediaArchiveMode,
    ) -> Result<Self, AssetError> {
        Self::open_startup_archives(
            ra2_dir,
            mod_dir,
            media_mode,
            Default::default(),
            &ArchiveNames::default(),
            StartupArchivePolicy::OptionalWarnings,
        )
    }

    pub fn with_mod_and_ares(
        ra2_dir: &Path,
        mod_dir: Option<&Path>,
        media_mode: MediaArchiveMode,
        ares_setting: crate::util::ares_launch::AresSetting,
        archive_names: &ArchiveNames,
    ) -> Result<Self, AssetError> {
        let manager = Self::open_startup_archives(
            ra2_dir,
            mod_dir,
            media_mode,
            ares_setting,
            archive_names,
            StartupArchivePolicy::OptionalWarnings,
        )?;
        if ares_setting == crate::util::ares_launch::AresSetting::On && !manager.ares_mix_mounted()
        {
            log::warn!(
                "The Ares setting is On, but no ares.mix was found: the game reads the Ares way \
                 without Ares' own archive"
            );
        }
        Ok(manager)
    }

    pub fn inspect_install(
        ra2_dir: &Path,
        media_mode: MediaArchiveMode,
    ) -> Result<(Self, Vec<ArchiveIssue>), AssetError> {
        let mut issues = Vec::new();
        let manager = Self::open_startup_archives(
            ra2_dir,
            None,
            media_mode,
            Default::default(),
            &ArchiveNames::default(),
            StartupArchivePolicy::Inspect(&mut issues),
        )?;
        Ok((manager, issues))
    }

    fn open_startup_archives(
        ra2_dir: &Path,
        mod_dir: Option<&Path>,
        media_mode: MediaArchiveMode,
        ares_setting: crate::util::ares_launch::AresSetting,
        archive_names: &ArchiveNames,
        mut policy: StartupArchivePolicy<'_>,
    ) -> Result<Self, AssetError> {

        let ra2_names = ArchiveNames::ra2();
        let ra2_mode = crate::util::ra2_launch::enabled();
        let archive_names = if ra2_mode {
            &ra2_names
        } else {
            archive_names
        };

        let media_mode = if ra2_mode {
            MediaArchiveMode::CdWildcard
        } else {
            media_mode
        };
        archive_names
            .validate()
            .map_err(|detail| AssetError::ParseError {
                format: "archive names".into(),
                detail,
            })?;
        let mut manager = Self::from_roots(ra2_dir, mod_dir)?;
        manager.ares_setting = ares_setting;
        manager.archive_names = archive_names.clone();

        let ares = match ares_setting {
            crate::util::ares_launch::AresSetting::Auto => manager.auto_mounts_ares(),
            crate::util::ares_launch::AresSetting::On => true,
            crate::util::ares_launch::AresSetting::Off => false,
        };
        if !ares {
            manager.mount_language_archives(&mut policy)?;
        }
        manager.mount_base_mix_files(ares, archive_names, &mut policy)?;
        if ares {
            manager.mount_language_archives(&mut policy)?;
        }

        if !manager.mount_startup_archive("audiomd.mix", false, &mut policy)? {
            manager.mount_startup_archive("audio.mix", false, &mut policy)?;
        }

        manager.select_audio_pair();

        manager.mount_wildcard_archives(None, "ecache")?;
        manager.mount_wildcard_archives(None, "elocal")?;

        manager.mount_startup_archive("conqmd.mix", true, &mut policy)?;
        manager.mount_startup_archive("genermd.mix", false, &mut policy)?;
        manager.mount_startup_archive("generic.mix", false, &mut policy)?;
        manager.mount_startup_archive("isogenmd.mix", false, &mut policy)?;
        manager.mount_startup_archive("isogen.mix", false, &mut policy)?;
        manager.mount_startup_archive("conquer.mix", true, &mut policy)?;
        manager.mount_startup_archive("cameomd.mix", true, &mut policy)?;
        manager.mount_startup_archive("cameo.mix", true, &mut policy)?;

        manager.mount_startup_map_media(media_mode, archive_names, &mut policy)?;
        manager.mount_reported_archive(&archive_names.multiplayer, &mut policy)?;
        manager.mount_startup_archive(&archive_names.theme, false, &mut policy)?;

        manager.mount_startup_archive("theme.mix", false, &mut policy)?;
        manager.mount_startup_movie_media(media_mode, archive_names, &mut policy)?;

        manager.mount_deferred_md_archives();

        manager.catalog_named_nested_archives();
        log::info!(
            "Retail archive search order ({} registered archives, first match wins):",
            manager.archives.len()
        );
        for (i, named) in manager.archives.iter().enumerate() {
            log::info!(
                "  [{:2}] {} ({} entries)",
                i,
                named.name,
                named.archive.entry_count()
            );
        }

        Ok(manager)
    }

    fn select_audio_pair(&mut self) {
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let select = |name: &str| {
            let file = self.resolve_file(name)?;
            let entry = file.entry();
            Some(SelectedAudioFile {
                source_archive: entry.source_archive.to_owned(),
                entry_id: entry.entry_id,
                loose_name: matches!(file, ResolvedAssetFile::Loose { .. })
                    .then(|| name.to_owned()),
            })
        };

        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let select = |name: &str| {
            if let Some(loose) = self.loose_asset(name)
                && loose.bytes().is_some()
            {
                return Some(SelectedAudioFile {
                    source_archive: loose.source_name.clone(),
                    entry_id: mix_hash(name),
                    loose_name: Some(name.to_owned()),
                });
            }
            let (named, entry_id) = self.lookup_asset_entry(name)?;
            named.archive.get_reread_by_id(entry_id)?;
            Some(SelectedAudioFile {
                source_archive: named.name.clone(),
                entry_id,
                loose_name: None,
            })
        };

        let stems = if self.ships_ares() {
            ["audio".to_owned(), "ares".to_owned()]
                .into_iter()
                .chain((1..100).map(|i| format!("audio{i:02}")))
                .collect::<Vec<_>>()
        } else {
            vec!["audio".to_owned()]
        };
        self.audio_pairs = stems
            .into_iter()
            .map(|stem| SelectedAudioPair {
                idx: select(&format!("{stem}.idx")),
                bag: select(&format!("{stem}.bag")),
            })
            .collect();
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    fn selected_audio_ref<'a>(
        &'a self,
        selected: &'a SelectedAudioFile,
    ) -> Option<AssetResolutionRef<'a>> {
        let bytes = if let Some(name) = selected.loose_name.as_deref() {
            self.loose_asset(name)?.bytes()?
        } else {
            self.archives
                .iter()
                .chain(self.archive_catalog.iter())
                .find(|archive| archive.name == selected.source_archive)?
                .archive
                .get_by_id(selected.entry_id)?
        };
        Some(AssetResolutionRef {
            bytes,
            source_archive: &selected.source_archive,
            entry_id: selected.entry_id,
        })
    }

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    fn selected_audio_reread(
        &self,
        selected: &SelectedAudioFile,
    ) -> Option<crate::assets::mix_archive::Reread> {
        if let Some(name) = selected.loose_name.as_deref() {
            return self.loose_asset(name)?.snapshot().clone().map(Into::into);
        }
        self.archives
            .iter()
            .chain(self.archive_catalog.iter())
            .find(|archive| archive.name == selected.source_archive)?
            .archive
            .get_reread_by_id(selected.entry_id)
    }

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    fn load_reread_audio_pair(
        &self,
        idx: &SelectedAudioFile,
        bag: &SelectedAudioFile,
        layout_ares: bool,
        missing: impl Fn(&SelectedAudioFile) -> AssetError,
    ) -> Result<LoadedAudioIndex, AssetError> {
        let idx_bytes = self
            .selected_audio_reread(idx)
            .and_then(|file| file.read())
            .ok_or_else(|| missing(idx))?;
        let bag_file = self
            .selected_audio_reread(bag)
            .ok_or_else(|| missing(bag))?;
        let mut digest = crate::util::sha256::Sha256::new();
        if !bag_file.read_chunks(|piece| digest.update(piece)) {
            return Err(missing(bag));
        }
        let sources = AudioIndexSources {
            idx: AudioSourceIdentity {
                source_archive: idx.source_archive.clone(),
                entry_id: idx.entry_id,
                payload_len: idx_bytes.len(),
                source_sha256: crate::util::sha256::sha256_hex(&idx_bytes),
            },
            bag: AudioSourceIdentity {
                source_archive: bag.source_archive.clone(),
                entry_id: bag.entry_id,
                payload_len: bag_file.len(),
                source_sha256: crate::util::sha256::digest_hex(digest.finalize()),
            },
        };
        let index = if layout_ares {
            AudioIndex::from_ares_idx_reread(&idx_bytes, bag_file)
        } else {
            AudioIndex::from_idx_reread(&idx_bytes, bag_file)
        };
        let index = index.ok_or_else(|| AssetError::ParseError {
            format: "audio.idx".to_owned(),
            detail: format!("unsupported or truncated index from {}", idx.source_archive),
        })?;
        Ok(LoadedAudioIndex {
            index,
            sources,
            additional_sources: Vec::new(),
        })
    }

    pub fn load_audio_index(&self) -> Result<Option<LoadedAudioIndex>, AssetError> {
        let missing = |source: &SelectedAudioFile| AssetError::AssetNotFound {
            name: format!(
                "retained audio entry {:08X} in {}",
                source.entry_id, source.source_archive
            ),
        };
        if !self.ships_ares() {
            let Some(pair) = self.audio_pairs.first() else {
                return Ok(None);
            };
            let (Some(idx), Some(bag)) = (&pair.idx, &pair.bag) else {
                return Ok(None);
            };
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            {
                let idx_bytes = self.selected_audio_ref(idx).ok_or_else(|| missing(idx))?;
                let bag_bytes = self.selected_audio_ref(bag).ok_or_else(|| missing(bag))?;
                return load_audio_index_pair(idx_bytes, bag_bytes).map(Some);
            }

            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            return self
                .load_reread_audio_pair(idx, bag, false, &missing)
                .map(Some);
        }
        {
            let mut indexes = Vec::new();
            let mut sources = Vec::new();
            for pair in &self.audio_pairs {
                let (Some(idx), Some(bag)) = (&pair.idx, &pair.bag) else {
                    continue;
                };

                #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
                match self.load_reread_audio_pair(idx, bag, true, &missing) {
                    Ok(loaded) => {
                        sources.push(loaded.sources);
                        indexes.push(loaded.index);
                    }
                    Err(AssetError::ParseError { .. }) => log::warn!(
                        "Ares audio pair skipped: malformed index from {}",
                        idx.source_archive
                    ),
                    Err(error) => log::warn!("Ares audio pair skipped: {error}"),
                }
                #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
                {
                    let Some(idx_bytes) = self.selected_audio_ref(idx) else {
                        log::warn!("Ares audio pair skipped: {}", missing(idx));
                        continue;
                    };
                    let Some(bag_bytes) = self.selected_audio_ref(bag) else {
                        log::warn!("Ares audio pair skipped: {}", missing(bag));
                        continue;
                    };

                    let Some(index) =
                        AudioIndex::from_ares_idx_bag(idx_bytes.bytes, bag_bytes.bytes.to_vec())
                    else {
                        log::warn!(
                            "Ares audio pair skipped: malformed index from {}",
                            idx_bytes.source_archive
                        );
                        continue;
                    };
                    sources.push(audio_index_sources(idx_bytes, bag_bytes));
                    indexes.push(index);
                }
            }
            let mut sources = sources.into_iter();
            let Some(first) = sources.next() else {
                return Ok(None);
            };
            Ok(Some(LoadedAudioIndex {
                index: AudioIndex::merge_ares(indexes),
                sources: first,
                additional_sources: sources.collect(),
            }))
        }
    }

    pub fn get(&self, name: &str) -> Option<Vec<u8>> {
        if let Some((loose, bytes)) = self.loose_bytes(name) {
            log::trace!("Found loose '{}' at {}", name, loose.path.display());
            return Some(bytes.to_vec());
        }
        let (named, entry_id) = self.lookup_asset_entry(name)?;
        log::trace!("Found '{}' in {}", name, named.name);

        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        if let Some(data) = named.archive.get_shared_by_id(entry_id) {
            return Some(data.to_vec());
        }
        named.archive.get_by_id(entry_id).map(|data| data.to_vec())
    }

    pub fn get_ref(&self, name: &str) -> Option<&[u8]> {
        if let Some((loose, bytes)) = self.loose_bytes(name) {
            log::trace!("Found loose '{}' at {}", name, loose.path.display());
            return Some(bytes);
        }
        let (named, entry_id) = self.lookup_asset_entry(name)?;
        log::trace!("Found '{}' in {}", name, named.name);
        named.archive.get_by_id(entry_id)
    }

    pub fn get_shared(&self, name: &str) -> Option<SharedBytes> {
        if let Some(bytes) = self
            .loose_asset(name)
            .and_then(|loose| loose.snapshot().clone())
        {
            return Some(bytes.into());
        }
        let (named, entry_id) = self.lookup_asset_entry(name)?;
        named.archive.get_shared_by_id(entry_id)
    }

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub fn get_reread(&self, name: &str) -> Option<crate::assets::mix_archive::Reread> {
        if let Some(bytes) = self
            .loose_asset(name)
            .and_then(|loose| loose.snapshot().clone())
        {
            return Some(bytes.into());
        }
        let (named, entry_id) = self.lookup_asset_entry(name)?;
        named.archive.get_reread_by_id(entry_id)
    }

    pub fn get_archive_ref(&self, name: &str) -> Option<&[u8]> {
        let (named, entry_id) = self.lookup_asset_entry(name)?;
        named.archive.get_by_id(entry_id)
    }

    pub fn get_with_source(&self, name: &str) -> Option<(Vec<u8>, String)> {
        let (bytes, source) = self.get_with_source_ref(name)?;
        Some((bytes.to_vec(), source.to_owned()))
    }

    pub fn get_with_source_ref(&self, name: &str) -> Option<(&[u8], &str)> {
        let resolved = self.resolve_ref(name)?;
        Some((resolved.bytes, resolved.source_archive))
    }

    pub fn resolve_ref(&self, name: &str) -> Option<AssetResolutionRef<'_>> {
        self.resolve_file(name).map(ResolvedAssetFile::entry)
    }

    fn resolve_file(&self, name: &str) -> Option<ResolvedAssetFile<'_>> {
        self.resolve_file_with_limit(name, None)
            .expect("unbounded asset resolution cannot exceed a read limit")
    }

    pub fn resolve_ref_bounded(
        &self,
        name: &str,
        maximum: usize,
    ) -> Result<Option<AssetResolutionRef<'_>>, AssetError> {
        Ok(self
            .resolve_file_with_limit(name, Some(maximum))?
            .map(ResolvedAssetFile::entry))
    }

    pub fn mod_asset_candidates<'a>(
        &'a self,
        name: &str,
        maximum: usize,
    ) -> impl Iterator<Item = (&'a [u8], &'a str)> + use<'a> {
        self.presentation_asset_candidates(name, maximum, true)
    }

    pub fn base_asset_candidates<'a>(
        &'a self,
        name: &str,
        maximum: usize,
    ) -> impl Iterator<Item = (&'a [u8], &'a str)> + use<'a> {
        self.presentation_asset_candidates(name, maximum, false)
    }

    fn presentation_asset_candidates<'a>(
        &'a self,
        name: &str,
        maximum: usize,
        from_selected_mod: bool,
    ) -> impl Iterator<Item = (&'a [u8], &'a str)> + use<'a> {
        let from_mod = |path: &Path| self.mod_dir().is_some_and(|root| path.starts_with(root));
        let loose = self
            .loose_asset(name)
            .and_then(|loose| match (from_mod(&loose.path), from_selected_mod) {
                (true, true) | (false, false) => Some(loose),
                (true, false) => loose.installation_copy.as_deref(),
                (false, true) => None,
            })
            .into_iter()
            .filter_map(move |loose| {
                let bytes = loose.bytes_bounded(maximum).ok()??;
                Some((bytes, loose.source_name.as_str()))
            });
        let entry_id = mix_hash(name);
        let archives = self
            .archives
            .iter()
            .filter(move |named| {
                named.archive.container_path().is_some_and(from_mod) == from_selected_mod
            })
            .filter_map(move |named| {
                let bytes = named.archive.get_by_id(entry_id)?;
                (bytes.len() <= maximum).then_some((bytes, named.name.as_str()))
            });
        loose.chain(archives)
    }

    pub(crate) fn resolve_file_with_limit(
        &self,
        name: &str,
        maximum: Option<usize>,
    ) -> Result<Option<ResolvedAssetFile<'_>>, AssetError> {
        if let Some(loose) = self.loose_asset(name) {
            let bytes = match maximum {
                Some(maximum) => loose.bytes_bounded(maximum)?,
                None => loose.bytes(),
            };
            if let Some(bytes) = bytes {
                return Ok(Some(ResolvedAssetFile::Loose {
                    path: &loose.path,
                    entry: AssetResolutionRef {
                        bytes,
                        source_archive: &loose.source_name,
                        entry_id: mix_hash(name),
                    },
                }));
            }
        }
        let Some((named, entry_id)) = self.lookup_asset_entry(name) else {
            return Ok(None);
        };
        let Some(bytes) = named.archive.get_by_id(entry_id) else {
            return Ok(None);
        };
        if let Some(maximum) = maximum {
            check_asset_read_limit(bytes.len() as u64, maximum)?;
        }
        Ok(Some(ResolvedAssetFile::Mix(AssetResolutionRef {
            bytes,
            source_archive: &named.name,
            entry_id,
        })))
    }

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub(crate) fn resolve_file_unkept_with_limit(
        &self,
        name: &str,
        maximum: Option<usize>,
    ) -> Result<Option<UnkeptAssetFile<'_>>, AssetError> {
        if let Some(loose) = self.loose_asset(name) {
            let bytes = match maximum {
                Some(maximum) => loose.bytes_bounded(maximum)?,
                None => loose.bytes(),
            };
            if let Some(bytes) = bytes {
                return Ok(Some(UnkeptAssetFile::Loose(ResolvedAssetFile::Loose {
                    path: &loose.path,
                    entry: AssetResolutionRef {
                        bytes,
                        source_archive: &loose.source_name,
                        entry_id: mix_hash(name),
                    },
                })));
            }
        }
        let Some((named, entry_id)) = self.lookup_asset_entry(name) else {
            return Ok(None);
        };
        let Some(bytes) = named.archive.get_shared_by_id(entry_id) else {
            return Ok(None);
        };
        if let Some(maximum) = maximum {
            check_asset_read_limit(bytes.len() as u64, maximum)?;
        }
        Ok(Some(UnkeptAssetFile::Mix {
            bytes,
            source_archive: &named.name,
            entry_id,
        }))
    }

    pub fn load_file_from_mix(&self, name: &str) -> Option<MixFileLoad> {
        let cache_key = mix_hash(name);
        if let Some(cached) = self
            .mix_file_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(&cache_key)
            .cloned()
        {
            return Some(cached);
        }

        let candidate = if let Some((loose, bytes)) = self.loose_bytes(name) {
            MixFileLoad {
                bytes: Arc::from(bytes),
                source_archive: Arc::from(loose.source_name.as_str()),
                #[cfg(test)]
                entry_id: cache_key,
            }
        } else {
            let (named, entry_id) = self.lookup_asset_entry(name)?;
            MixFileLoad {
                #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
                bytes: Arc::from(named.archive.get_by_id(entry_id)?),

                #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
                bytes: named.archive.get_shared_by_id(entry_id)?.into_arc(),
                source_archive: Arc::from(named.name.as_str()),
                #[cfg(test)]
                entry_id,
            }
        };

        let mut cache = self
            .mix_file_cache
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        Some(cache.entry(cache_key).or_insert(candidate).clone())
    }

    pub fn register_loading_archives(&mut self) -> Result<bool, AssetError> {

        if crate::util::ra2_launch::enabled() {
            if !self.mount_named_archive("load.mix", false)? {
                return Ok(false);
            }
            self.mount_named_archive("loadmd.mix", false)?;
            return Ok(true);
        }
        if !self.mount_named_archive("loadmd.mix", false)? {
            return Ok(false);
        }
        if !self.mount_named_archive("load.mix", false)? {
            return Ok(false);
        }
        Ok(true)
    }

    pub fn register_neutral_archives(&mut self) -> Result<bool, AssetError> {

        if crate::util::ra2_launch::enabled() {
            if !self.mount_named_archive("neutral.mix", false)? {
                return Ok(false);
            }
            self.mount_named_archive("ntrlmd.mix", false)?;
            return Ok(true);
        }
        if !self.mount_named_archive("ntrlmd.mix", false)? {
            return Ok(false);
        }
        if !self.mount_named_archive("neutral.mix", false)? {
            return Ok(false);
        }
        Ok(true)
    }

    pub fn load_nested(&mut self, name: &str) -> Result<(), AssetError> {
        self.mount_named_archive(name, true).map(|_| ())
    }

    pub fn activate_sidebar_archives(&mut self, mix_index: i32) -> Result<bool, AssetError> {
        let adjusted = mix_index.wrapping_sub(1);
        if adjusted < 0 {

            return Ok(false);
        }
        let index = adjusted.wrapping_add(1);
        let old = std::mem::take(&mut self.active_sidebar_archives);
        self.retire_registered_archives(&old);
        for (name, required) in [
            (format!("sidec{index:02}md.mix"), false),
            (format!("sidec{index:02}.mix"), true),
            (format!("sidenc{index:02}.mix"), false),
        ] {
            let mounted = self.mount_named_archive(&name, false)?;
            if mounted {
                self.active_sidebar_archives.push(name);
            } else if required {
                return Ok(false);
            }
        }

        let mut cache = self
            .mix_file_cache
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        for name in SIDEBAR_RETIRED_PALETTES {
            cache.remove(&mix_hash(name));
        }
        Ok(true)
    }

    fn retire_registered_archives(&mut self, names: &[String]) {
        if names.is_empty() {
            return;
        }
        let mut retained = Vec::with_capacity(self.archives.len());
        for archive in self.archives.drain(..) {
            if names
                .iter()
                .any(|name| archive_name_matches(&archive.name, name))
            {
                self.archive_catalog.push(archive);
            } else {
                retained.push(archive);
            }
        }
        self.archives = retained;
        self.rebuild_indexes();
    }

    pub fn activate_theater_archives(
        &mut self,
        theater_name: &str,
        archive_names: &[&str],
    ) -> Result<(), AssetError> {
        if self
            .active_theater
            .as_deref()
            .is_some_and(|active| active.eq_ignore_ascii_case(theater_name))
        {
            return Ok(());
        }

        if !self.active_theater_archives.is_empty() {
            let old_names = std::mem::take(&mut self.active_theater_archives);
            self.retire_registered_archives(&old_names);
        }

        for &name in archive_names {
            match self.mount_named_archive(name, false) {
                Ok(true) => self.active_theater_archives.push(name.to_string()),
                Ok(false) => {}
                Err(err) => {
                    log::warn!("Theater {theater_name}: skipping optional archive {name}: {err}");
                }
            }
        }
        self.active_theater = Some(theater_name.to_string());
        Ok(())
    }

    pub fn prepare_saved_load<T, E>(
        &mut self,
        prepare: impl FnOnce(&mut Self) -> Result<T, E>,
    ) -> Result<T, E> {
        let previous = SavedLoadLookupAuthority {
            pinned_names: self.pinned_names.clone(),
            archives: self.archives.clone(),
            active_theater: self.active_theater.clone(),
            active_theater_archives: self.active_theater_archives.clone(),
            active_sidebar_archives: self.active_sidebar_archives.clone(),
        };
        let previous_sidebar_cache: Vec<_> = {
            let cache = self
                .mix_file_cache
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            SIDEBAR_RETIRED_PALETTES
                .iter()
                .map(|name| {
                    let key = mix_hash(name);
                    (key, cache.get(&key).cloned())
                })
                .collect()
        };
        let result = prepare(self);
        if result.is_err() {

            for archive in std::mem::take(&mut self.archives) {
                if !previous.archives.iter().any(|old| old.name == archive.name)
                    && !self
                        .archive_catalog
                        .iter()
                        .any(|cached| cached.name == archive.name)
                {
                    self.archive_catalog.push(archive);
                }
            }
            self.archive_catalog
                .retain(|cached| !previous.archives.iter().any(|old| old.name == cached.name));
            self.pinned_names = previous.pinned_names;
            self.archives = previous.archives;
            self.active_theater = previous.active_theater;
            self.active_theater_archives = previous.active_theater_archives;
            {
                self.active_sidebar_archives = previous.active_sidebar_archives;
                let mut cache = self
                    .mix_file_cache
                    .lock()
                    .unwrap_or_else(|p| p.into_inner());
                for (key, value) in previous_sidebar_cache {
                    if let Some(value) = value {
                        cache.insert(key, value);
                    } else {
                        cache.remove(&key);
                    }
                }
            }
            self.rebuild_indexes();
        }
        result
    }

    pub fn load_all_disk_mixes(&mut self) -> Result<usize, AssetError> {
        let mut paths: Vec<PathBuf> = crate::util::file_system::read_dir(&self.ra2_dir)?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| {
                crate::util::file_system::is_file(&path)
                    && path
                        .extension()
                        .and_then(OsStr::to_str)
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("mix"))
            })
            .collect();
        paths.sort_by(|a, b| {
            a.file_name()
                .unwrap_or_default()
                .cmp(b.file_name().unwrap_or_default())
        });

        let mut loaded_count = 0usize;
        for path in paths {
            let Some(file_name) = path.file_name().and_then(OsStr::to_str) else {
                continue;
            };
            if self.archive_is_known(file_name) {
                continue;
            }

            let archive = match MixArchive::load(&path) {
                Ok(archive) => archive,
                Err(err) => {
                    log::debug!("Skipping {}: {}", path.display(), err);
                    continue;
                }
            };
            log::info!(
                "Loaded extra disk archive {} ({} entries)",
                file_name,
                archive.entry_count()
            );
            self.append_registered_archive(NamedArchive {
                name: file_name.to_string(),
                archive,
            });
            loaded_count += 1;
        }
        if loaded_count > 0 {
            self.catalog_named_nested_archives();
        }

        Ok(loaded_count)
    }

    pub fn contains(&self, name: &str) -> bool {
        self.lookup_asset_entry(name).is_some() || self.loose_asset(name).is_some()
    }

    pub fn archive(&self, name: &str) -> Option<&MixArchive> {
        self.archive_with_source(name).map(|(_, archive)| archive)
    }

    pub fn archive_with_source(&self, name: &str) -> Option<(&str, &MixArchive)> {
        self.archives
            .iter()
            .chain(self.archive_catalog.iter())
            .find(|archive| archive_name_matches(&archive.name, name))
            .map(|archive| (archive.name.as_str(), &archive.archive))
    }

    pub fn visit_archives<F>(&self, mut visitor: F)
    where
        F: FnMut(&str, &MixArchive),
    {
        for archive in &self.archives {
            visitor(&archive.name, &archive.archive);
        }
        for archive in &self.archive_catalog {
            visitor(&archive.name, &archive.archive);
        }
    }

    pub fn loaded_archive_names(&self) -> Vec<String> {
        self.archives
            .iter()
            .chain(self.archive_catalog.iter())
            .map(|archive| archive.name.clone())
            .collect()
    }

    pub fn registered_archive_names(&self) -> Vec<String> {
        self.archives
            .iter()
            .map(|archive| archive.name.clone())
            .collect()
    }

    pub fn registered_archives(&self) -> impl Iterator<Item = (&str, &MixArchive)> {
        self.archives
            .iter()
            .map(|archive| (archive.name.as_str(), &archive.archive))
    }

    pub fn theater_archives_unmounted(&self, archive_names: &[&str]) -> Vec<UnmountedArchive<'_>> {
        let mut found: Vec<UnmountedArchive<'_>> = Vec::new();
        for &name in archive_names {
            let (source, archive) = match self.locate_named_archive(name) {
                Some(NamedArchiveLocation::Registered) => continue,
                Some(NamedArchiveLocation::Loose(path)) => (
                    name.to_string(),
                    MixArchive::load(&path).ok().map(Cow::Owned),
                ),
                Some(NamedArchiveLocation::Catalogued(position)) => {
                    let archive = &self.archive_catalog[position];
                    (archive.name.clone(), Some(Cow::Borrowed(&archive.archive)))
                }
                Some(NamedArchiveLocation::Nested {
                    parent_index,
                    entry_id,
                }) => {
                    let parent = &self.archives[parent_index];
                    (
                        format!("{} -> {name}", parent.name),
                        nested_archive(&parent.archive, entry_id),
                    )
                }

                None => {
                    let id = mix_hash(name);
                    let Some((parent, archive)) = found.iter().find_map(|earlier| {
                        let archive = earlier.archive.as_deref()?;
                        archive
                            .contains_id(id)
                            .then_some((&earlier.source, archive))
                    }) else {
                        continue;
                    };
                    (format!("{parent} -> {name}"), nested_archive(archive, id))
                }
            };
            found.push(UnmountedArchive { source, archive });
        }
        found
    }

    pub fn installed_file(&self, name: &str) -> Option<(&str, &[u8])> {
        self.resolve_ref_with_unmounted(name, &[])
    }

    pub fn resolve_ref_with_unmounted<'a>(
        &'a self,
        name: &str,
        unmounted: &'a [UnmountedArchive<'a>],
    ) -> Option<(&'a str, &'a [u8])> {
        if let Some(loose) = self.installed_loose_asset(name)
            && let Some(bytes) = loose.bytes()
        {
            return Some((loose.source_name.as_str(), bytes));
        }
        if let Some((named, entry_id)) = self.lookup_registered_entry(name) {
            return named
                .archive
                .get_by_id(entry_id)
                .map(|bytes| (named.name.as_str(), bytes));
        }
        let id = mix_hash(name);
        unmounted.iter().find_map(|unmounted| {
            let archive = unmounted.archive.as_deref()?;
            archive.contains_id(id).then(|| {
                archive
                    .get_by_id(id)
                    .map(|bytes| (unmounted.source.as_str(), bytes))
            })
        })?
    }

    pub fn ra2_dir(&self) -> &Path {
        &self.ra2_dir
    }

    pub fn read_install_file(&self, relative: &str) -> Option<Vec<u8>> {
        self.install_roots().find_map(|root| {
            let mut path = root.to_path_buf();
            for component in relative.split(['\\', '/']).filter(|part| !part.is_empty()) {
                let exact = path.join(component);
                path = if crate::util::file_system::exists(&exact) {
                    exact
                } else {
                    crate::util::case_insensitive_path::find(&path, component)?
                };
            }
            crate::util::file_system::read(&path).ok()
        })
    }

    fn install_roots(&self) -> impl Iterator<Item = &Path> {
        self.mod_dir
            .as_deref()
            .into_iter()
            .chain(std::iter::once(self.ra2_dir.as_path()))
    }

    pub fn pin_names(&mut self, pinned: Option<PinnedNames>) -> Option<PinnedNames> {
        std::mem::replace(&mut self.pinned_names, pinned)
    }

    pub fn names_pinned(&self) -> bool {
        self.pinned_names.is_some()
    }

    fn pinned(&self, name: &str) -> Option<(&PinnedNames, i32)> {
        let pinned = self.pinned_names.as_ref()?;
        let id = mix_hash(name);
        pinned.names.contains(&id).then_some((pinned, id))
    }

    fn lookup_asset_entry(&self, name: &str) -> Option<(&NamedArchive, i32)> {
        if let Some((pinned, id)) = self.pinned(name) {
            return Some((&pinned.archives[*pinned.found.get(&id)?], id));
        }
        self.lookup_registered_entry(name)
    }

    fn lookup_registered_entry(&self, name: &str) -> Option<(&NamedArchive, i32)> {
        let location = self.lookup_location_for_name(name)?;
        let archive = self.archives.get(location.archive_index)?;
        Some((archive, location.entry_id))
    }

    fn lookup_location_for_name(&self, name: &str) -> Option<AssetLocation> {
        self.lookup_index.get(&mix_hash(name)).copied()
    }

    fn append_registered_archive(&mut self, named: NamedArchive) {
        let archive_index = self.archives.len();
        index_first_matches(&mut self.lookup_index, archive_index, &named.archive);
        log::info!(
            "Registered {} at priority {} ({} entries)",
            named.name,
            archive_index,
            named.archive.entry_count()
        );
        self.archives.push(named);
    }

    #[cfg(test)]
    fn mount_native_map_media(&mut self, mode: MediaArchiveMode) -> Result<(), AssetError> {
        self.mount_startup_map_media(
            mode,
            &ArchiveNames::default(),
            &mut StartupArchivePolicy::FailFast,
        )
    }

    fn mount_startup_map_media(
        &mut self,
        mode: MediaArchiveMode,
        archives: &ArchiveNames,
        policy: &mut StartupArchivePolicy<'_>,
    ) -> Result<(), AssetError> {
        let maps = &archives.map_prefix;
        match mode {
            MediaArchiveMode::Numbered { media_index } => {
                let number = media_index.wrapping_add(1);
                self.mount_reported_archive(&format!("{maps}{number:02}.mix"), policy)?;
                self.mount_startup_archive(&format!("maps{number:02}.mix"), false, policy)?;
            }
            MediaArchiveMode::CdWildcard => {
                let wildcard = format!("{}*.MIX", maps.to_ascii_uppercase());
                let result = (|| {
                    let md = self.mount_wildcard_archives(None, maps)?;
                    if !md.matched {

                        self.mount_wildcard_archives(None, "maps")?;
                    }
                    if !md.first_registered {
                        return Err(AssetError::AssetNotFound {
                            name: wildcard.clone(),
                        });
                    }
                    Ok(())
                })();
                if let Err(error) = result {
                    Self::record_archive_issue(&wildcard, false, error, policy)?;
                }
            }
        }
        Ok(())
    }

    #[cfg(test)]
    fn mount_native_movie_media(&mut self, mode: MediaArchiveMode) -> Result<(), AssetError> {
        self.mount_startup_movie_media(
            mode,
            &ArchiveNames::default(),
            &mut StartupArchivePolicy::FailFast,
        )
    }

    fn mount_startup_movie_media(
        &mut self,
        mode: MediaArchiveMode,
        archives: &ArchiveNames,
        policy: &mut StartupArchivePolicy<'_>,
    ) -> Result<(), AssetError> {
        let movmd = &archives.movie_prefix;
        match mode {
            MediaArchiveMode::Numbered { media_index } => {
                let number = media_index.wrapping_add(1);
                if !self.mount_startup_archive(&format!("{movmd}{number:02}.mix"), false, policy)? {
                    self.mount_reported_archive(&format!("movies{number:02}.mix"), policy)?;
                }
            }
            MediaArchiveMode::CdWildcard => {

                let upper = movmd.to_ascii_uppercase();
                let (md01, md03) = (format!("{upper}01.MIX"), format!("{upper}03.MIX"));
                let (sub01, sub03) = (format!("MIXFILES/{md01}"), format!("MIXFILES/{md03}"));
                let mut directory = None;
                let mut family = movmd.as_str();
                for (probe, selected_directory, selected_family) in [
                    ("MOVIES01.MIX", None, "movies"),
                    ("MIXFILES/MOVIES01.MIX", Some("MIXFILES"), "movies"),
                    (md01.as_str(), None, movmd.as_str()),
                    (sub01.as_str(), Some("MIXFILES"), movmd.as_str()),
                    (md03.as_str(), None, movmd.as_str()),
                    (sub03.as_str(), Some("MIXFILES"), movmd.as_str()),
                ] {
                    if self.raw_relative_file_available(probe) {
                        directory = selected_directory;
                        family = selected_family;
                    }
                }

                let name = if family == movmd.as_str() {
                    format!("{upper}*.MIX")
                } else {
                    "MOVIES*.MIX".to_string()
                };
                let result = (|| {
                    let mut mounted = self.mount_wildcard_archives(directory, family)?;
                    if !mounted.matched {
                        mounted = self.mount_wildcard_archives(None, "movies")?;
                    }
                    if !mounted.first_registered {
                        return Err(AssetError::AssetNotFound {
                            name: name.to_string(),
                        });
                    }
                    Ok(())
                })();
                if let Err(error) = result {
                    Self::record_archive_issue(&name, false, error, policy)?;
                }
            }
        }
        Ok(())
    }

    fn mount_wildcard_archives(
        &mut self,
        relative_directory: Option<&str>,
        family_prefix: &str,
    ) -> Result<WildcardMount, AssetError> {

        let directories: Vec<PathBuf> = [Some(self.ra2_dir.as_path()), self.mod_dir.as_deref()]
            .into_iter()
            .flatten()
            .map(|root| {
                relative_directory
                    .map_or_else(|| root.to_path_buf(), |relative| root.join(relative))
            })
            .collect();
        let entries = match crate::util::case_insensitive_path::native_listing_over(&directories) {
            Ok(entries) => entries,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Ok(WildcardMount::default());
            }
            Err(err) => return Err(err.into()),
        };

        let mut result = WildcardMount::default();
        for path in entries {
            if !retail_enumerated_file(&path) {
                continue;
            }
            let Some(file_name) = path.file_name().and_then(OsStr::to_str) else {
                continue;
            };
            if !mix_wildcard_family_matches(file_name, family_prefix) {
                continue;
            }

            if crate::util::ra2_launch::enabled() && is_md_startup_archive(file_name) {
                log::debug!("-ra2: skipping md wildcard archive {file_name}");
                continue;
            }

            let first_match = !result.matched;
            result.matched = true;
            let display_name = relative_directory
                .map(|relative| format!("{relative}\\{file_name}"))
                .unwrap_or_else(|| file_name.to_string());
            let registered = self.try_register_disk_archive(&path, &display_name);
            if first_match {
                result.first_registered = registered;
            }
        }
        Ok(result)
    }

    fn try_register_disk_archive(&mut self, path: &Path, display_name: &str) -> bool {
        if self.archive_is_known(display_name) {
            return true;
        }
        let archive = match MixArchive::load(path) {
            Ok(archive) => archive,
            Err(err) => {
                log::debug!("Skipping media archive {}: {}", path.display(), err);
                return false;
            }
        };
        self.append_registered_archive(NamedArchive {
            name: display_name.to_string(),
            archive,
        });
        true
    }

    fn raw_relative_file_available(&self, relative: &str) -> bool {
        self.install_roots()
            .any(|root| retail_enumerated_file(&root.join(relative)))
    }

    fn record_archive_issue(
        name: &str,
        required: bool,
        error: AssetError,
        policy: &mut StartupArchivePolicy<'_>,
    ) -> Result<(), AssetError> {
        match policy {
            StartupArchivePolicy::Inspect(issues) => {
                issues.push(ArchiveIssue {
                    name: name.to_owned(),
                    required,
                    detail: error.to_string(),
                });
                Ok(())
            }
            StartupArchivePolicy::OptionalWarnings if !required => {

                log::warn!("Skipping unavailable optional archive {name}: {error}");
                Ok(())
            }
            _ => Err(error),
        }
    }

    fn mount_language_archives(
        &mut self,
        policy: &mut StartupArchivePolicy<'_>,
    ) -> Result<(), AssetError> {
        self.mount_startup_archive("langmd.mix", false, policy)?;
        self.mount_startup_archive("language.mix", false, policy)?;
        Ok(())
    }

    fn mount_base_mix_files(
        &mut self,
        ares: bool,
        archive_names: &ArchiveNames,
        policy: &mut StartupArchivePolicy<'_>,
    ) -> Result<(), AssetError> {
        for index in (0..=99).rev() {
            self.mount_startup_archive(
                &format!("{}{index:02}.mix", archive_names.expansion_prefix),
                false,
                policy,
            )?;
        }

        if ares {
            self.mount_startup_archive("ares.mix", false, policy)?;
        }
        for name in MASTER_ARCHIVES {
            self.mount_startup_archive(name, true, policy)?;
        }
        for name in ["cachemd.mix", "cache.mix", "localmd.mix", "local.mix"] {
            self.mount_startup_archive(name, true, policy)?;
        }
        Ok(())
    }

    fn skip_md_for_ra2(name: &str) -> bool {
        crate::util::ra2_launch::enabled() && is_md_startup_archive(name)
    }

    fn mount_deferred_md_archives(&mut self) {
        if self.deferred_md_archives.is_empty() {
            return;
        }
        let deferred = std::mem::take(&mut self.deferred_md_archives);
        for name in deferred {
            match self.mount_named_archive(&name, false) {
                Ok(mounted) => log::debug!("-ra2: mounted md fallback archive {name}: {mounted}"),
                Err(error) => log::debug!("-ra2: could not mount md fallback {name}: {error}"),
            }
        }
    }

    fn mount_startup_archive(
        &mut self,
        name: &str,
        required: bool,
        policy: &mut StartupArchivePolicy<'_>,
    ) -> Result<bool, AssetError> {
        if Self::skip_md_for_ra2(name) {

            if !self.deferred_md_archives.iter().any(|n| n == name) {
                self.deferred_md_archives.push(name.to_string());
            }
            return Ok(false);
        }
        match self.mount_named_archive(name, required) {
            Ok(mounted) => Ok(mounted),
            Err(error) => {
                Self::record_archive_issue(name, required, error, policy)?;
                Ok(false)
            }
        }
    }

    fn mount_reported_archive(
        &mut self,
        name: &str,
        policy: &mut StartupArchivePolicy<'_>,
    ) -> Result<bool, AssetError> {
        match self.mount_named_archive(name, true) {
            Ok(mounted) => Ok(mounted),
            Err(error) => {
                Self::record_archive_issue(name, false, error, policy)?;
                Ok(false)
            }
        }
    }

    fn locate_named_archive(&self, name: &str) -> Option<NamedArchiveLocation> {
        if self
            .archives
            .iter()
            .any(|archive| archive_name_matches(&archive.name, name))
        {
            return Some(NamedArchiveLocation::Registered);
        }
        if let Some(path) = self.loose_path(name) {
            return Some(NamedArchiveLocation::Loose(path.to_path_buf()));
        }
        if let Some(position) = self
            .archive_catalog
            .iter()
            .position(|archive| archive_name_matches(&archive.name, name))
        {
            return Some(NamedArchiveLocation::Catalogued(position));
        }
        self.lookup_location_for_name(name)
            .map(|location| NamedArchiveLocation::Nested {
                parent_index: location.archive_index,
                entry_id: location.entry_id,
            })
    }

    fn mount_named_archive(&mut self, name: &str, required: bool) -> Result<bool, AssetError> {
        match self.locate_named_archive(name) {
            Some(NamedArchiveLocation::Registered) => Ok(true),
            Some(NamedArchiveLocation::Loose(disk_path)) => {
                let archive = MixArchive::load(&disk_path)?;
                if let Some(position) = self
                    .archive_catalog
                    .iter()
                    .position(|catalogued| archive_name_matches(&catalogued.name, name))
                {
                    self.archive_catalog.remove(position);
                }
                self.append_registered_archive(NamedArchive {
                    name: name.to_string(),
                    archive,
                });
                Ok(true)
            }
            Some(NamedArchiveLocation::Catalogued(position)) => {
                let archive = self.archive_catalog.remove(position);
                self.append_registered_archive(archive);
                Ok(true)
            }
            Some(NamedArchiveLocation::Nested {
                parent_index,
                entry_id,
            }) => {
                let parent_name = self.archives[parent_index].name.clone();
                let archive = self.archives[parent_index]
                    .archive
                    .nested_archive_by_id(entry_id)?
                    .ok_or_else(|| AssetError::AssetNotFound {
                        name: name.to_string(),
                    })?;
                self.append_registered_archive(NamedArchive {
                    name: format!("{parent_name} -> {name}"),
                    archive,
                });
                Ok(true)
            }
            None if required => Err(AssetError::AssetNotFound {
                name: name.to_string(),
            }),
            None => {
                log::debug!("{name} not found (optional, skipping)");
                Ok(false)
            }
        }
    }

    fn catalog_named_nested_archives(&mut self) {
        let mut discovered = Vec::with_capacity(KNOWN_NESTED_MIX_NAMES.len());

        for parent in &self.archives {
            for &nested_name in KNOWN_NESTED_MIX_NAMES {
                if self.archive_is_known(nested_name)
                    || discovered.iter().any(|archive: &NamedArchive| {
                        archive_name_matches(&archive.name, nested_name)
                    })
                {
                    continue;
                }

                let entry_id = mix_hash(nested_name);
                let Ok(Some(archive)) = parent.archive.nested_archive_by_id(entry_id) else {
                    continue;
                };
                if archive.entry_count() == 0 {
                    continue;
                }
                discovered.push(NamedArchive {
                    name: format!("{} -> {nested_name}", parent.name),
                    archive,
                });
            }
        }

        if !discovered.is_empty() {
            log::info!(
                "Catalogued {} unregistered named nested archives",
                discovered.len()
            );
            self.archive_catalog.extend(discovered);
        }
    }

    pub(crate) fn register_loose_yro_archive(&mut self, path: &Path) -> Result<bool, AssetError> {
        if !retail_enumerated_file(path)
            || !path
                .extension()
                .and_then(OsStr::to_str)
                .is_some_and(|extension| extension.eq_ignore_ascii_case("yro"))
        {
            return Ok(false);
        }
        let Some(file_name) = path.file_name().and_then(OsStr::to_str) else {
            return Ok(false);
        };
        if self.archive_is_known(file_name) {
            return Ok(true);
        }

        let archive = MixArchive::load(path)?;
        self.append_registered_archive(NamedArchive {
            name: file_name.to_string(),
            archive,
        });
        Ok(true)
    }

    fn archive_is_known(&self, name: &str) -> bool {
        self.archives
            .iter()
            .chain(self.archive_catalog.iter())
            .any(|archive| archive_name_matches(&archive.name, name))
    }

    fn open_loose_root(ra2_dir: &Path) -> Result<HashMap<String, LooseAsset>, AssetError> {
        let mut files: HashMap<String, LooseAsset> = HashMap::new();

        for entry in crate::util::file_system::read_dir(ra2_dir)? {
            let entry = entry?;
            let path = entry.path();
            if !crate::util::file_system::is_file(&path) {
                continue;
            }
            let Some(file_name) = path.file_name().and_then(OsStr::to_str) else {
                continue;
            };
            let key = file_name.to_ascii_lowercase();

            if files
                .get(&key)
                .is_some_and(|kept| kept.path.file_name() <= path.file_name())
            {
                continue;
            }

            files.insert(
                key,
                LooseAsset {
                    path: path.clone(),
                    source_name: format!("loose:{}", path.display()),
                    bytes: OnceLock::new(),
                    installation_copy: None,
                },
            );
        }

        Ok(files)
    }

    fn loose_asset(&self, name: &str) -> Option<&LooseAsset> {
        if self.pinned(name).is_some() {
            return None;
        }
        self.installed_loose_asset(name)
    }

    fn installed_loose_asset(&self, name: &str) -> Option<&LooseAsset> {
        let key = loose_lookup_key(name)?;
        self.loose_files.get(key.as_ref())
    }

    fn mod_loose_asset(&self, name: &str) -> Option<&LooseAsset> {
        let directory = self.mod_dir()?;
        self.installed_loose_asset(name)
            .filter(|asset| asset.path.parent() == Some(directory))
    }

    fn loose_bytes(&self, name: &str) -> Option<(&LooseAsset, &[u8])> {
        let asset = self.loose_asset(name)?;
        Some((asset, asset.bytes()?))
    }

    fn loose_path(&self, name: &str) -> Option<&Path> {
        self.loose_asset(name).map(|asset| asset.path.as_path())
    }

    fn rebuild_indexes(&mut self) {
        self.lookup_index.clear();

        for (archive_index, named) in self.archives.iter().enumerate() {
            index_first_matches(&mut self.lookup_index, archive_index, &named.archive);
        }
    }
}

fn index_first_matches(
    index: &mut HashMap<i32, AssetLocation>,
    archive_index: usize,
    archive: &MixArchive,
) {
    for entry in archive.entries() {
        index.entry(entry.id).or_insert(AssetLocation {
            archive_index,
            entry_id: entry.id,
        });
    }
}

fn archive_name_matches(stored_name: &str, requested_name: &str) -> bool {
    archive_lookup_keys(stored_name)
        .iter()
        .any(|key| key.eq_ignore_ascii_case(requested_name))
}

fn loose_lookup_key(name: &str) -> Option<std::borrow::Cow<'_, str>> {
    let path = Path::new(name);
    if path
        .parent()
        .is_some_and(|parent| !parent.as_os_str().is_empty())
    {
        return None;
    }
    let file = path.file_name().and_then(OsStr::to_str)?;
    // Retail callers often already pass lowercase MIX-style names; skip the alloc.
    if file.bytes().all(|b| !b.is_ascii_uppercase()) {
        Some(std::borrow::Cow::Borrowed(file))
    } else {
        Some(std::borrow::Cow::Owned(file.to_ascii_lowercase()))
    }
}

pub(crate) fn retail_enumerated_file(path: &Path) -> bool {
    let Ok(metadata) = crate::util::file_system::metadata(path) else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x116 == 0
    }
    #[cfg(not(windows))]
    {
        true
    }
}

fn mix_wildcard_family_matches(file_name: &str, family_prefix: &str) -> bool {
    let path = Path::new(file_name);
    path.extension()
        .and_then(OsStr::to_str)
        .is_some_and(|extension| extension.eq_ignore_ascii_case("mix"))
        && path
            .file_stem()
            .and_then(OsStr::to_str)
            .is_some_and(|stem| {
                stem.get(..family_prefix.len())
                    .is_some_and(|prefix| prefix.eq_ignore_ascii_case(family_prefix))
            })
}

fn archive_lookup_keys(name: &str) -> Vec<String> {
    let mut keys = Vec::with_capacity(3);
    keys.push(name.to_ascii_lowercase());

    if let Some(rest) = name.strip_prefix("nested:") {
        keys.push(rest.trim().to_ascii_lowercase());
    }
    if let Some((_, leaf)) = name.rsplit_once("->") {
        keys.push(leaf.trim().to_ascii_lowercase());
    }

    keys.sort();
    keys.dedup();
    keys
}

#[cfg(any(test, feature = "test-support"))]
pub mod test_support {
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    use crate::assets::mix_hash::mix_hash;

    static TEST_SEQUENCE: AtomicU64 = AtomicU64::new(1);

    pub struct TestDirectory(PathBuf);

    impl TestDirectory {
        pub fn new(label: &str) -> Self {
            let sequence = TEST_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "jimao-asset-manager-{label}-{}-{sequence}",
                std::process::id()
            ));
            std::fs::create_dir(&path).expect("create test directory");
            Self(path)
        }

        pub fn path(&self) -> &Path {
            &self.0
        }

        pub fn write_mix(&self, archive_name: &str, entry_name: &str, body: &[u8]) {
            let path = self.0.join(archive_name);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).expect("create archive parent");
            }
            std::fs::write(path, make_new_format_mix_bytes(entry_name, body))
                .expect("write test MIX");
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub fn make_new_format_mix_bytes(name: &str, body: &[u8]) -> Vec<u8> {
        let mut data = Vec::new();
        let entry_id = mix_hash(name);

        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&(body.len() as u32).to_le_bytes());
        data.extend_from_slice(&entry_id.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&(body.len() as u32).to_le_bytes());
        data.extend_from_slice(body);
        data
    }

    pub fn audio_test_install(label: &str) -> TestDirectory {
        let dir = TestDirectory::new(label);
        for name in [
            "ra2md.mix",
            "ra2.mix",
            "cachemd.mix",
            "cache.mix",
            "localmd.mix",
            "local.mix",
            "conqmd.mix",
            "conquer.mix",
            "cameomd.mix",
            "cameo.mix",
            "mapsmd03.mix",
            "multimd.mix",
            "movmd03.mix",
        ] {
            dir.write_mix(name, "unrelated.bin", b"fixture");
        }
        dir
    }

    pub fn write_audio_archive(dir: &TestDirectory, name: &str, idx: &[u8], bag: &[u8]) {
        std::fs::write(
            dir.path().join(name),
            crate::map::source::test_support::make_new_format_mix_bytes(&[
                ("audio.idx", idx),
                ("audio.bag", bag),
            ]),
        )
        .expect("write audio archive");
    }
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::test_support::{
        TestDirectory, audio_test_install, make_new_format_mix_bytes, write_audio_archive,
    };
    use super::*;

    fn empty_manager(ra2_dir: &Path) -> AssetManager {
        AssetManager::from_roots(ra2_dir, None).expect("open loose test root")
    }

    fn make_new_format_mix(name: &str, body: &[u8]) -> MixArchive {
        MixArchive::from_bytes(make_new_format_mix_bytes(name, body))
            .expect("new-format test mix should parse")
    }

    #[test]
    fn an_install_folder_holds_both_masters_in_any_case() {
        let dir = TestDirectory::new("masters");
        std::fs::write(dir.path().join("RA2MD.MIX"), b"").unwrap();
        assert!(!holds_master_archives(dir.path()));
        std::fs::write(dir.path().join("Ra2.mix"), b"").unwrap();
        assert!(holds_master_archives(dir.path()));
        assert!(!holds_master_archives(&dir.path().join("missing")));
    }

    #[test]
    fn audio_pair_cannot_appear_from_a_later_bulk_mount() {
        let dir = audio_test_install("late-audio");
        let idx = crate::assets::audio_bag::test_support::build_idx(&[("late", 0, 2, 22050, 4)]);
        write_audio_archive(&dir, "conqmd.mix", &idx, &[1, 2]);
        let manager = AssetManager::new(dir.path(), MediaArchiveMode::STOCK_DIGITAL).unwrap();
        assert!(
            manager.resolve_ref("audio.idx").is_some(),
            "bulk mount is live"
        );
        assert!(
            manager.load_audio_index().unwrap().is_none(),
            "startup pair stays absent"
        );
    }

    #[test]
    fn ra2_music_archive_preserves_yr_winners_and_optional_fallback() {
        for (has_md, has_base) in [(true, true), (false, true), (true, false), (false, false)] {
            let dir = audio_test_install("theme-archives");
            if has_md {
                dir.write_mix("thememd.mix", "shared.wav", b"YR music");
            }
            if has_base {
                dir.write_mix("THEME.MIX", "shared.wav", b"RA2 music");
            }
            let manager = AssetManager::new(dir.path(), MediaArchiveMode::STOCK_DIGITAL).unwrap();
            let names = manager.registered_archive_names();
            assert_eq!(
                names.iter().filter(|name| *name == "thememd.mix").count(),
                usize::from(has_md)
            );
            assert_eq!(
                names.iter().filter(|name| *name == "theme.mix").count(),
                usize::from(has_base)
            );
            match manager.resolve_ref("shared.wav") {
                Some(source) if has_md => {
                    assert_eq!(source.source_archive, "thememd.mix");
                    assert_eq!(source.bytes, b"YR music");
                }
                Some(source) if has_base => {
                    assert_eq!(source.source_archive, "theme.mix");
                    assert_eq!(source.bytes, b"RA2 music");
                }
                None => assert!(!has_md && !has_base),
                _ => panic!("unexpected music source"),
            }
        }
    }

    #[test]
    fn audio_pair_members_select_independently_and_keep_consumed_loose_bytes() {
        for loose_idx in [false, true] {
            let dir = audio_test_install("split-audio");
            let idx =
                crate::assets::audio_bag::test_support::build_idx(&[("sample", 0, 2, 22050, 4)]);
            let bag = [1, 2];
            let (loose_name, loose_bytes, mixed_name, mixed_bytes): (&str, &[u8], &str, &[u8]) =
                if loose_idx {
                    ("audio.idx", &idx, "audio.bag", &bag)
                } else {
                    ("audio.bag", &bag, "audio.idx", &idx)
                };
            std::fs::write(dir.path().join(loose_name), loose_bytes).unwrap();
            dir.write_mix("audiomd.mix", mixed_name, mixed_bytes);
            let manager = AssetManager::new(dir.path(), MediaArchiveMode::STOCK_DIGITAL).unwrap();

            std::fs::write(dir.path().join(loose_name), b"changed after startup").unwrap();
            let loaded = manager.load_audio_index().unwrap().unwrap();
            assert!(loaded.index.get("sample").is_some());
            assert_eq!(
                loaded.sources.idx.source_sha256,
                crate::util::sha256::sha256_hex(&idx)
            );
            assert_eq!(
                loaded.sources.bag.source_sha256,
                crate::util::sha256::sha256_hex(&bag)
            );
            assert_eq!(loaded.sources.idx.payload_len, idx.len());
            assert_eq!(loaded.sources.bag.payload_len, bag.len());
            assert_eq!(loaded.sources.idx.entry_id, mix_hash("audio.idx"));
            assert_eq!(loaded.sources.bag.entry_id, mix_hash("audio.bag"));
            let (loose, mixed) = if loose_idx {
                (&loaded.sources.idx, &loaded.sources.bag)
            } else {
                (&loaded.sources.bag, &loaded.sources.idx)
            };
            assert_eq!(
                loose.source_archive,
                format!("loose:{}", dir.path().join(loose_name).display())
            );
            assert_eq!(mixed.source_archive, "audiomd.mix");
        }
    }

    #[test]
    fn malformed_selected_audio_index_does_not_retry_base_archive() {
        let dir = audio_test_install("invalid-audio");
        let base =
            crate::assets::audio_bag::test_support::build_idx(&[("base_only", 0, 2, 22050, 4)]);
        write_audio_archive(&dir, "audiomd.mix", b"truncated", &[1, 2]);
        write_audio_archive(&dir, "audio.mix", &base, &[3, 4]);
        let manager = AssetManager::new(dir.path(), MediaArchiveMode::STOCK_DIGITAL).unwrap();
        if manager.ships_ares() {
            assert!(
                manager.load_audio_index().unwrap().is_none(),
                "Ares skips the malformed pair without opening another audio archive"
            );
        } else {
            assert!(matches!(
                manager.load_audio_index(),
                Err(AssetError::ParseError { .. })
            ));
        }
    }

    #[test]
    fn install_files_resolve_each_component_without_regard_to_case() {
        let dir = TestDirectory::new("install-subdirectory");
        std::fs::create_dir(dir.path().join("Taunts")).expect("subdirectory");
        std::fs::write(dir.path().join("Taunts").join("TAUAM01.WAV"), b"am").expect("file");
        std::fs::write(dir.path().join("Taunts").join("tauyu01.wav"), b"yu").expect("file");
        let manager = empty_manager(dir.path());
        assert_eq!(
            manager.read_install_file("taunts\\tauam01.wav").as_deref(),
            Some(&b"am"[..])
        );
        assert_eq!(
            manager.read_install_file("TAUNTS/TAUYU01.WAV").as_deref(),
            Some(&b"yu"[..])
        );
        assert_eq!(manager.read_install_file("taunts\\tauam02.wav"), None);
        assert!(
            !manager.contains("taunts\\tauam01.wav"),
            "the startup loose catalog stays top-level"
        );
    }

    #[test]
    fn bounded_loose_resolution_refuses_sparse_winner_without_snapshot_or_mix_fallback() {
        let dir = TestDirectory::new("bounded-sparse-loose");
        let path = dir.path().join("child.ini");
        let sparse = std::fs::File::create(&path).unwrap();
        sparse.set_len(64 * 1024 * 1024).unwrap();
        drop(sparse);
        let mut manager = empty_manager(dir.path());
        manager.archives.push(NamedArchive {
            name: "fallback.mix".into(),
            archive: make_new_format_mix("child.ini", b"small"),
        });
        manager.rebuild_indexes();
        assert!(matches!(
            manager.resolve_ref_bounded("CHILD.INI", 32 * 1024 * 1024),
            Err(AssetError::ReadLimitExceeded {
                actual: 67_108_864,
                ..
            })
        ));
        assert!(
            manager
                .loose_asset("child.ini")
                .unwrap()
                .bytes
                .get()
                .is_none()
        );

        std::fs::write(&path, b"loose").unwrap();
        let selected = manager
            .resolve_ref_bounded("child.ini", 5)
            .unwrap()
            .unwrap();
        assert_eq!(selected.bytes, b"loose");
        assert!(selected.source_archive.starts_with("loose:"));
        std::fs::write(&path, b"replacement").unwrap();
        assert!(matches!(
            manager.resolve_ref_bounded("child.ini", 4),
            Err(AssetError::ReadLimitExceeded { actual: 5, .. })
        ));
        assert_eq!(manager.resolve_ref("child.ini").unwrap().bytes, b"loose");
    }

    #[test]
    fn bounded_resolution_keeps_unreadable_loose_fallback_and_archive_borrows() {
        let dir = TestDirectory::new("bounded-mix-winner");
        let path = dir.path().join("child.ini");
        std::fs::write(&path, b"loose").unwrap();
        let mut manager = empty_manager(dir.path());
        for (name, bytes) in [("first.mix", &b"archived"[..]), ("second.mix", &b"ok"[..])] {
            manager.archives.push(NamedArchive {
                name: name.into(),
                archive: make_new_format_mix("child.ini", bytes),
            });
        }
        manager.rebuild_indexes();
        std::fs::remove_file(&path).unwrap();
        assert!(matches!(
            manager.resolve_ref_bounded("child.ini", 2),
            Err(AssetError::ReadLimitExceeded { actual: 8, .. })
        ));
        let bounded = manager
            .resolve_ref_bounded("child.ini", 8)
            .unwrap()
            .unwrap();
        let ordinary = manager.resolve_ref("child.ini").unwrap();
        assert_eq!(bounded.bytes, b"archived");
        assert!(std::ptr::eq(bounded.bytes, ordinary.bytes));
        assert_eq!(bounded.source_archive, "first.mix");
        assert_eq!(bounded.entry_id, ordinary.entry_id);
        assert!(
            manager
                .resolve_ref_bounded("missing.ini", 0)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn two_spellings_of_a_loose_file_keep_the_first_in_byte_order() {
        let dir = TestDirectory::new("loose-spellings");
        for name in ["rulesmd.ini", "RulesMD.ini", "RULESMD.INI"] {
            std::fs::write(dir.path().join(name), name).expect("loose spelling");
        }
        if std::fs::read_dir(dir.path()).unwrap().count() < 3 {
            return;
        }
        let manager = empty_manager(dir.path());
        assert_eq!(manager.get_ref("rulesmd.ini"), Some(&b"RULESMD.INI"[..]));
    }

    #[test]
    fn loose_payloads_are_lazy_stable_and_do_not_lock_writable_files() {
        let dir = TestDirectory::new("mutable-loose");
        for name in ["SAVE0001.SED", "RandMap.Sed", "RandMap.img", "RandMap.PCX"] {
            std::fs::write(dir.path().join(name), b"old payload").expect("initial file");
        }
        std::fs::write(dir.path().join("empty.bin"), b"").expect("empty file");
        let manager = empty_manager(dir.path());
        assert!(manager.contains("RANDMAP.PCX"));
        assert!(
            manager
                .loose_files
                .values()
                .all(|file| file.bytes.get().is_none())
        );

        for name in ["SAVE0001.SED", "RandMap.Sed", "RandMap.img", "RandMap.PCX"] {
            let path = dir.path().join(name);
            std::fs::write(&path, b"first lookup").expect("write after catalog creation");
            let borrowed = manager.get_ref(name).expect("loose payload");
            assert_eq!(borrowed, b"first lookup");
            std::fs::write(&path, b"new").expect("truncate while borrowed payload lives");
            assert_eq!(std::fs::read(&path).expect("current disk bytes"), b"new");
            assert_eq!(borrowed, b"first lookup", "owned borrow remains stable");
            assert_eq!(manager.get_ref(name), Some(borrowed));
        }
        assert_eq!(manager.get_ref("empty.bin"), Some(&b""[..]));
    }

    #[test]
    fn unreadable_loose_snapshot_falls_through_all_byte_apis_to_mix() {
        let dir = TestDirectory::new("unreadable-loose");
        let path = dir.path().join("duplicate.shp");
        std::fs::write(&path, b"loose").expect("initial loose file");
        let mut manager = empty_manager(dir.path());
        manager.archives.push(NamedArchive {
            name: "first.mix".to_string(),
            archive: make_new_format_mix("duplicate.shp", b"archived"),
        });
        manager.rebuild_indexes();
        std::fs::remove_file(&path).expect("remove before first payload read");
        assert_eq!(
            manager.get("duplicate.shp").as_deref(),
            Some(&b"archived"[..])
        );
        assert_eq!(manager.get_ref("duplicate.shp"), Some(&b"archived"[..]));
        assert_eq!(
            manager.get_with_source("duplicate.shp"),
            Some((b"archived".to_vec(), "first.mix".to_string()))
        );
        assert_eq!(
            manager.get_with_source_ref("duplicate.shp"),
            Some((&b"archived"[..], "first.mix"))
        );
        let resolved = manager.resolve_ref("duplicate.shp").expect("MIX fallback");
        assert_eq!(resolved.bytes, b"archived");
        assert_eq!(resolved.source_archive, "first.mix");
        let cached = manager
            .load_file_from_mix("duplicate.shp")
            .expect("sticky fallback");
        assert_eq!(&*cached.bytes, b"archived");
        assert_eq!(&*cached.source_archive, "first.mix");
    }

    #[test]
    fn numbered_media_uses_media_plus_one_and_movie_family_fallback() {
        let directory = TestDirectory::new("numbered-media");
        directory.write_mix("MAPSMD03.MIX", "md-map.bin", b"md");
        directory.write_mix("MAPS03.MIX", "base-map.bin", b"base");
        directory.write_mix("MOVIES03.MIX", "movie.bin", b"movie");

        let mut manager = empty_manager(directory.path());
        let mode = MediaArchiveMode::Numbered { media_index: 2 };
        manager
            .mount_native_map_media(mode)
            .expect("numbered map media");
        manager
            .mount_native_movie_media(mode)
            .expect("numbered movie fallback");

        assert_eq!(
            manager.loaded_archive_names(),
            vec![
                "mapsmd03.mix".to_string(),
                "maps03.mix".to_string(),
                "movies03.mix".to_string(),
            ]
        );
    }

    #[test]
    fn cd_map_wildcard_uses_md_family_in_native_name_order() {
        let directory = TestDirectory::new("cd-map-media");
        directory.write_mix("MAPSMD01.MIX", "one.bin", b"one");
        directory.write_mix("mapsmd03.mix", "three.bin", b"three");
        directory.write_mix("MAPS01.MIX", "base.bin", b"base");
        directory.write_mix("mapsmd02.mix", "two.bin", b"two");

        let mut manager = empty_manager(directory.path());
        manager
            .mount_native_map_media(MediaArchiveMode::CdWildcard)
            .expect("CD wildcard map media");

        assert_eq!(
            manager.loaded_archive_names(),
            ["MAPSMD01.MIX", "mapsmd02.mix", "mapsmd03.mix"]
        );
    }

    #[test]
    fn a_mod_folder_reads_as_if_copied_on_top_of_the_installation() {
        let install = audio_test_install("mod-under");
        std::fs::write(install.path().join("rulesmd.ini"), b"game rules").unwrap();
        std::fs::write(install.path().join("artmd.ini"), b"game art").unwrap();
        install.write_mix("expandmd50.mix", "unit.shp", b"game unit");
        let mod_dir = TestDirectory::new("mod-over");
        std::fs::write(mod_dir.path().join("RULESMD.INI"), b"mod rules").unwrap();
        mod_dir.write_mix("ExpandMD50.mix", "unit.shp", b"mod unit");
        mod_dir.write_mix("expandmd60.mix", "new.vxl", b"mod model");
        std::fs::create_dir(mod_dir.path().join("Taunts")).unwrap();
        std::fs::write(
            mod_dir.path().join("Taunts").join("tauam01.wav"),
            b"mod taunt",
        )
        .unwrap();

        let stock = MediaArchiveMode::STOCK_DIGITAL;
        let modded = AssetManager::with_mod(install.path(), Some(mod_dir.path()), stock).unwrap();
        assert_eq!(modded.get_ref("rulesmd.ini"), Some(&b"mod rules"[..]));
        assert_eq!(modded.get_ref("artmd.ini"), Some(&b"game art"[..]));

        assert_eq!(modded.get_ref("unit.shp"), Some(&b"mod unit"[..]));
        assert_eq!(modded.get_ref("new.vxl"), Some(&b"mod model"[..]));
        assert_eq!(
            modded.read_install_file("taunts\\tauam01.wav").as_deref(),
            Some(&b"mod taunt"[..])
        );

        let original = AssetManager::new(install.path(), stock).unwrap();
        assert_eq!(original.get_ref("rulesmd.ini"), Some(&b"game rules"[..]));
        assert_eq!(original.get_ref("unit.shp"), Some(&b"game unit"[..]));
        assert_eq!(original.get_ref("new.vxl"), None);
    }

    #[test]
    fn a_client_folder_keeps_stock_names_beside_a_renamed_family() {
        use crate::map::source::test_support::make_new_format_mix_bytes;
        use crate::util::mod_package::ModFolder;
        let files = TestDirectory::new("client-stock-names");
        std::fs::create_dir_all(files.path().join("Resources")).unwrap();
        std::fs::write(
            files.path().join("Resources/ClientDefinitions.ini"),
            "[Settings]\nMPMapsPath=maps.ini\n",
        )
        .unwrap();
        std::fs::write(files.path().join("maps.ini"), "[GameModes]\n").unwrap();
        std::fs::write(
            files.path().join("expandalt99.mix"),
            make_new_format_mix_bytes(&[
                ("rulesalt.ini", b"[General]\n"),
                ("artalt.ini", b"[Unit]\n"),
                ("aialt.ini", b"[AI]\n"),
            ]),
        )
        .unwrap();
        let select = |definition: &str| {
            mod_resources(
                &ModFolder::loose(files.path().to_owned()),
                &ModDefinition::parse(definition).unwrap(),
                &IniRootConfig::default(),
            )
            .unwrap()
        };
        let stock = select("");
        assert!(stock.client_install.is_some());
        assert_eq!(stock.archives, ArchiveNames::default());
        let declared = select("[Archives]\nExpansionPrefix=expandalt\n");
        assert_eq!(declared.archives.expansion_prefix, "expandalt");
    }

    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    #[test]
    fn a_layered_mod_reads_the_declared_rules_from_its_renamed_archive() {
        use super::super::resource_filename_patch::fixture;
        use crate::util::mod_package::ModFolder;
        use std::io::Write;

        let install = audio_test_install("patch-base");
        std::fs::write(install.path().join("artmd.ini"), b"retail art").unwrap();
        std::fs::write(install.path().join("aimd.ini"), b"retail ai").unwrap();
        let package = TestDirectory::new("patch-package");
        let mut zip =
            zip::ZipWriter::new(std::fs::File::create(package.path().join("a.zip")).unwrap());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("settings.DLL", options).unwrap();
        zip.write_all(&fixture(&[(0x826260, b"before.ini\0")]))
            .unwrap();
        zip.start_file("settings.dll.inj", options).unwrap();
        zip.start_file("addon99.mix", options).unwrap();
        zip.write_all(&make_new_format_mix_bytes("config.ini", b"patched rules"))
            .unwrap();
        zip.finish().unwrap();
        let update = package.path().join("b");
        std::fs::create_dir(&update).unwrap();
        std::fs::write(
            update.join("SETTINGS.dll"),
            fixture(&[(0x826260, b"config.ini\0"), (0x82668c, b"addon%02d.mix\0")]),
        )
        .unwrap();

        let folder = ModFolder::open(package.path(), None).unwrap();
        let request = mod_resources(
            &folder,
            &ModDefinition::read(&folder).unwrap(),
            &IniRootConfig::default(),
        )
        .unwrap();
        let assets = AssetManager::with_mod_and_ares(
            install.path(),
            Some(&folder),
            MediaArchiveMode::STOCK_DIGITAL,
            Default::default(),
            &request.archives,
        )
        .unwrap()
        .with_resource_config(&request)
        .unwrap();
        assert_eq!(
            assets.ini_roots().names(),
            ["config.ini", "artmd.ini", "aimd.ini"]
        );
        assert_eq!(
            assets.get_ref(assets.ini_roots().rules()),
            Some(&b"patched rules"[..])
        );
    }

    #[test]
    fn each_media_mode_mounts_the_map_family_its_filename_record_names() {
        use crate::assets::resource_filename_patch::fixture;
        use crate::util::mod_package::ModFolder;

        let install = audio_test_install("patch-media-base");
        let files = TestDirectory::new("patch-media-mod");
        files.write_mix("land03.mix", "selected.map", b"numbered");
        files.write_mix("disc02.mix", "selected.map", b"CD");
        std::fs::write(
            files.path().join("media.dll"),
            fixture(&[(0x81c2ec, b"land%02d.mix\0"), (0x82679c, b"disc*.mix\0")]),
        )
        .unwrap();
        let folder = ModFolder::loose(files.path().to_owned());
        for (mode, expected) in [
            (MediaArchiveMode::STOCK_DIGITAL, b"numbered".as_slice()),
            (MediaArchiveMode::CdWildcard, b"CD".as_slice()),
        ] {
            let selected =
                mod_resources_for_media(&folder, &Default::default(), &Default::default(), mode)
                    .unwrap();
            let assets = AssetManager::with_mod_and_ares(
                install.path(),
                Some(&folder),
                mode,
                Default::default(),
                &selected.archives,
            )
            .unwrap();
            assert_eq!(assets.get_ref("selected.map"), Some(expected));
        }
    }

    #[test]
    fn only_unambiguous_module_names_override_the_selected_files() {
        use super::super::resource_filename_patch::fixture;
        use crate::util::mod_package::ModFolder;

        let files = TestDirectory::new("patch-precedence");
        let folder = ModFolder::loose(files.path().to_owned());
        let host = IniRootConfig {
            profile: IniProfile::Custom,
            rules: Some("host.ini".into()),
            art: Some("host-art.ini".into()),
            ai: Some("host-ai.ini".into()),
            ..Default::default()
        };
        std::fs::write(folder.join("mod.ini"), b"[Mod]\nName=Sample\n").unwrap();
        let rules = |name: &[u8]| fixture(&[(0x826260, name)]);
        let select = |base: &IniRootConfig| {
            mod_resources(&folder, &ModDefinition::read(&folder).unwrap(), base)
        };
        std::fs::write(folder.join("first.dll"), rules(b"RULESMD.INI\0")).unwrap();
        assert_eq!(select(&host).unwrap().ini, host);
        std::fs::write(folder.join("second.dll"), rules(b"unit.ini\0")).unwrap();
        std::fs::write(folder.join("first.dll"), rules(b"UNIT.INI\0")).unwrap();
        assert_eq!(
            select(&host).unwrap().ini,
            IniRootConfig {
                rules: Some("unit.ini".into()),
                ..host.clone()
            }
        );

        std::fs::write(folder.join("first.dll"), rules(b"other.ini\0")).unwrap();
        let error = select(&host).unwrap_err();
        assert!(
            error.contains("Rules") && error.contains("mod.ini"),
            "{error}"
        );
        let ra2 = IniRootConfig {
            profile: IniProfile::Ra2,
            ..Default::default()
        };
        assert_eq!(select(&ra2).unwrap().ini, ra2);
        std::fs::write(
            folder.join("mod.ini"),
            b"[Archives]\nExpansionPrefix=chosen\n",
        )
        .unwrap();
        assert_eq!(select(&host).unwrap().ini, host);
        assert_eq!(select(&host).unwrap().archives.expansion_prefix, "chosen");
    }

    #[test]
    fn a_sidecar_selects_only_its_root_dll_when_it_declares_a_hook() {
        use super::super::resource_filename_patch::fixture;
        use crate::util::mod_package::ModFolder;

        let files = TestDirectory::new("patch-sidecar");
        let folder = ModFolder::loose(files.path().to_owned());
        let image = fixture(&[(0x826260, b"changed.ini\0")]);
        std::fs::create_dir(folder.join("backup")).unwrap();
        std::fs::write(folder.join("backup/library.dll"), &image).unwrap();
        let mut runtime = image.clone();
        let data = runtime.windows(8).position(|s| s == b".patch\0\0").unwrap();
        runtime[data..data + 8].copy_from_slice(b".rsrc\0\0\0");
        let unrelated = folder.join("runtime.dll");
        std::fs::write(&unrelated, runtime).unwrap();

        std::fs::OpenOptions::new()
            .write(true)
            .open(unrelated)
            .unwrap()
            .set_len(257 * 1024 * 1024)
            .unwrap();
        let mut external = image;

        let marker = external.windows(8).position(|s| s == b".syhks00").unwrap();
        external[marker..marker + 8].copy_from_slice(b".data\0\0\0");
        std::fs::write(folder.join("Library.DLL"), external).unwrap();
        let sidecar = folder.join("library.dll.INJ");
        let select = || {
            mod_resources(
                &folder,
                &ModDefinition::default(),
                &IniRootConfig::default(),
            )
        };
        std::fs::write(&sidecar, b"; old hook\n[General]\n1234=; disabled\n").unwrap();
        assert_eq!(select().unwrap().ini, IniRootConfig::default());
        std::fs::write(&sidecar, b"1234 = SampleHook, 0\r\n").unwrap();
        assert_eq!(select().unwrap().ini.rules.as_deref(), Some("changed.ini"));
        std::fs::File::create(&sidecar)
            .unwrap()
            .set_len(256 * 1024 + 1)
            .unwrap();
        assert!(select().unwrap_err().contains("scan limits"));
    }

    #[test]
    fn selected_classic_mod_uses_its_rules_and_modes_and_the_base_ai() {
        use crate::util::{ares_launch::AresSetting, mod_package::ModFolder};
        let install = audio_test_install("classic-base");
        install.write_mix("local.mix", "ai.ini", b"[AITriggerTypes]\n");
        let files = TestDirectory::new("classic-mod");
        for (name, data) in [
            ("RuLeS.INI", "[General]\n"),
            ("ART.ini", "[Vehicle]\n"),
            (
                "MPModes.ini",
                "[Battle]\n1=GUI:Battle,STT:ModeBattle,Alt.ini,standard,true\n",
            ),
        ] {
            std::fs::write(files.path().join(name), data).unwrap();
        }
        files.write_mix("Expand50.mix", "Alt.ini", b"[General]\nCrateMinimum=7\n");
        let folder = ModFolder::loose(files.path().to_owned());
        let request = mod_resources(
            &folder,
            &ModDefinition::default(),
            &IniRootConfig::default(),
        )
        .unwrap();
        let assets = AssetManager::with_mod_and_ares(
            install.path(),
            Some(&folder),
            MediaArchiveMode::STOCK_DIGITAL,
            AresSetting::Auto,
            &request.archives,
        )
        .unwrap()
        .with_resource_config(&request)
        .unwrap();
        let roots = assets.ini_roots();
        assert_eq!(roots.names(), ["rules.ini", "art.ini", "ai.ini"]);
        assert_eq!(assets.get_ref(roots.ai()), Some(&b"[AITriggerTypes]\n"[..]));
        assert!(
            String::from_utf8_lossy(assets.get_ref(roots.modes()).unwrap()).contains("Alt.ini")
        );
        assert_eq!(
            assets.get_ref("Alt.ini"),
            Some(&b"[General]\nCrateMinimum=7\n"[..])
        );
    }

    #[test]
    fn the_ares_setting_decides_the_ares_game_and_its_archive() {
        use crate::util::ares_launch::AresSetting;
        let install = audio_test_install("ares-setting");
        install.write_mix("ares.mix", "ares.txt", b"installed Ares");
        let mod_dir = TestDirectory::new("ares-setting-mod");
        mod_dir.write_mix("ares.mix", "ares.txt", b"mod Ares");
        let open = |mod_dir: Option<&Path>, setting| {
            AssetManager::with_mod_and_ares(
                install.path(),
                mod_dir,
                MediaArchiveMode::STOCK_DIGITAL,
                setting,
                &ArchiveNames::default(),
            )
            .unwrap()
        };

        let auto = open(None, AresSetting::Auto);
        assert!(!auto.ships_ares() && !auto.ares_mix_mounted());
        let on = open(None, AresSetting::On);
        assert!(on.ships_ares());
        assert_eq!(on.get_ref("ares.txt"), Some(&b"installed Ares"[..]));

        assert!(!crate::util::ares_launch::game_ships_ares());
        let off = open(Some(mod_dir.path()), AresSetting::Off);
        assert!(!off.ships_ares() && !off.ares_mix_mounted());
        assert_eq!(off.get_ref("ares.txt"), None);

        assert!(!auto.auto_mounts_ares() && !on.auto_mounts_ares());
        assert!(off.auto_mounts_ares());
        let auto_with_mod = open(Some(mod_dir.path()), AresSetting::Auto);
        let on_with_mod = open(Some(mod_dir.path()), AresSetting::On);
        assert!(auto_with_mod.ships_ares() && on_with_mod.ships_ares());
        assert_eq!(auto_with_mod.get_ref("ares.txt"), Some(&b"mod Ares"[..]));
        assert_eq!(on_with_mod.get_ref("ares.txt"), Some(&b"mod Ares"[..]));
    }

    #[test]
    fn startup_mounts_ecache_then_elocal_archives_between_expansions_and_core() {
        let install = audio_test_install("ecache-elocal");
        install.write_mix("expandmd01.mix", "shared.shp", b"expansion");
        install.write_mix("ECACHE01.MIX", "shared.shp", b"ecache one");
        install.write_mix("ecachemd02.mix", "cache.shp", b"ecache two");
        install.write_mix("elocal99.mix", "cache.shp", b"elocal");
        let mod_dir = TestDirectory::new("ecache-elocal-mod");
        mod_dir.write_mix("ecachemod.mix", "mod.vxl", b"mod model");

        let stock = MediaArchiveMode::STOCK_DIGITAL;
        let manager = AssetManager::with_mod(install.path(), Some(mod_dir.path()), stock).unwrap();

        assert_eq!(manager.get_ref("shared.shp"), Some(&b"expansion"[..]));

        assert_eq!(manager.get_ref("cache.shp"), Some(&b"ecache two"[..]));
        assert_eq!(manager.get_ref("mod.vxl"), Some(&b"mod model"[..]));
        let names = manager.loaded_archive_names();
        let at = |name: &str| {
            names
                .iter()
                .position(|loaded| loaded.eq_ignore_ascii_case(name))
                .unwrap_or_else(|| panic!("{name} is registered: {names:?}"))
        };
        assert!(at("expandmd01.mix") < at("ECACHE01.MIX"));
        assert!(at("ECACHE01.MIX") < at("ecachemd02.mix"));
        assert!(at("ecachemod.mix") < at("elocal99.mix"));
        assert!(at("elocal99.mix") < at("conqmd.mix"));
    }

    #[test]
    fn cd_wildcard_lists_a_mod_folder_merged_into_the_installation() {
        let install = TestDirectory::new("cd-mod-under");
        install.write_mix("MAPSMD01.MIX", "one.bin", b"one");
        install.write_mix("mapsmd03.mix", "three.bin", b"three");
        let mod_dir = TestDirectory::new("cd-mod-over");
        mod_dir.write_mix("mapsmd02.mix", "two.bin", b"two");
        mod_dir.write_mix("MAPSMD03.MIX", "mod-three.bin", b"mod three");

        let mut manager = AssetManager::from_roots(install.path(), Some(mod_dir.path())).unwrap();
        manager
            .mount_native_map_media(MediaArchiveMode::CdWildcard)
            .expect("CD wildcard map media");

        assert_eq!(
            manager.loaded_archive_names(),
            ["MAPSMD01.MIX", "mapsmd02.mix", "MAPSMD03.MIX"]
        );
        assert_eq!(manager.get_ref("three.bin"), None);
        assert_eq!(manager.get_ref("mod-three.bin"), Some(&b"mod three"[..]));
    }

    #[test]
    fn cd_movie_probe_order_selects_movmd_before_movies_family() {
        let directory = TestDirectory::new("cd-movie-media");
        directory.write_mix("MOVIES01.MIX", "base-movie.bin", b"base");
        directory.write_mix("MOVMD03.MIX", "md-three.bin", b"three");
        directory.write_mix("MOVMD04.MIX", "md-four.bin", b"four");

        let mut manager = empty_manager(directory.path());
        manager
            .mount_native_movie_media(MediaArchiveMode::CdWildcard)
            .expect("CD wildcard movie media");

        let expected = ["MOVMD03.MIX", "MOVMD04.MIX"];

        assert_eq!(manager.loaded_archive_names(), expected);
    }

    #[test]
    fn loose_yro_is_absent_until_scenario_time_registration() {
        let directory = TestDirectory::new("scenario-yro");
        directory.write_mix("CUSTOM.YRO", "custom.map", b"[Basic]\nName=Custom");
        let yro_path = directory.path().join("CUSTOM.YRO");

        let mut manager = empty_manager(directory.path());
        assert!(manager.lookup_asset_entry("custom.map").is_none());

        assert!(
            manager
                .register_loose_yro_archive(&yro_path)
                .expect("register scenario YRO")
        );
        assert_eq!(
            manager.get_ref("custom.map"),
            Some(&b"[Basic]\nName=Custom"[..])
        );
    }

    #[test]
    fn rejected_saved_load_restores_lookup_authority_and_keeps_resident_bytes() {
        let directory = TestDirectory::new("saved-theater-rollback");
        directory.write_mix("temperat.mix", "tile.bin", b"temperate");
        directory.write_mix("snow.mix", "tile.bin", b"snow");
        let mut manager = empty_manager(directory.path());
        manager
            .activate_theater_archives("TEMPERATE", &["temperat.mix"])
            .unwrap();
        let before = manager.registered_archive_names();
        let result: Result<(), &'static str> = manager.prepare_saved_load(|candidate| {
            candidate
                .activate_theater_archives("SNOW", &["snow.mix"])
                .unwrap();
            assert_eq!(candidate.get_ref("tile.bin"), Some(&b"snow"[..]));
            Err("invalid restored object reference after theater binding")
        });
        assert!(result.is_err());
        assert_eq!(manager.registered_archive_names(), before);
        assert_eq!(manager.get_ref("tile.bin"), Some(&b"temperate"[..]));
        assert_eq!(manager.active_theater.as_deref(), Some("TEMPERATE"));
        assert!(
            manager
                .archive_catalog
                .iter()
                .any(|entry| archive_name_matches(&entry.name, "snow.mix"))
        );

        manager
            .prepare_saved_load(|candidate| {
                candidate.activate_theater_archives("SNOW", &["snow.mix"])
            })
            .unwrap();
        assert_eq!(manager.get_ref("tile.bin"), Some(&b"snow"[..]));
        assert_eq!(manager.active_theater.as_deref(), Some("SNOW"));
    }

    #[test]
    fn loading_archives_register_md_then_base_once_at_resource_setup() {
        let mut manager = AssetManager {
            archives: vec![NamedArchive {
                name: "base.mix".to_string(),
                archive: make_new_format_mix("base.bin", b"base"),
            }],

            archive_catalog: vec![
                NamedArchive {
                    name: "master.mix -> load.mix".to_string(),
                    archive: make_new_format_mix("loading.bin", b"base-loading"),
                },
                NamedArchive {
                    name: "master.mix -> loadmd.mix".to_string(),
                    archive: make_new_format_mix("loading.bin", b"md-loading"),
                },
            ],
            deferred_md_archives: Vec::new(),
            lookup_index: HashMap::new(),
            mix_file_cache: Mutex::new(HashMap::new()),
            loose_files: HashMap::new(),
            audio_pairs: Vec::new(),
            ini_roots: Default::default(),
            archive_names: Default::default(),
            active_theater: None,
            active_theater_archives: Vec::new(),
            active_sidebar_archives: Vec::new(),
            ra2_dir: PathBuf::new(),
            mod_dir: None,
            client_install: None,
            ares_setting: Default::default(),
            kratos_setting: Default::default(),
            npatch_setting: Default::default(),
            pinned_names: None,
        };
        manager.rebuild_indexes();

        assert!(
            manager
                .register_loading_archives()
                .expect("register loading archives")
        );
        assert_eq!(
            manager.loaded_archive_names(),
            vec![
                "base.mix".to_string(),
                "master.mix -> loadmd.mix".to_string(),
                "master.mix -> load.mix".to_string(),
            ]
        );
        assert_eq!(manager.get_ref("loading.bin"), Some(&b"md-loading"[..]));

        assert!(
            manager
                .register_loading_archives()
                .expect("repeat loading setup")
        );
        assert_eq!(manager.archives.len(), 3);
    }

    #[test]
    fn loading_archive_setup_returns_at_each_missing_archive_boundary() {
        let directory = TestDirectory::new("loading-archive-failure");
        let mut missing_md = empty_manager(directory.path());
        missing_md.archive_catalog.push(NamedArchive {
            name: "master.mix -> load.mix".to_string(),
            archive: make_new_format_mix("base-loading.bin", b"base"),
        });
        assert!(
            !missing_md
                .register_loading_archives()
                .expect("missing MD archive is not an I/O failure")
        );
        assert!(missing_md.archives.is_empty());

        let mut missing_base = empty_manager(directory.path());
        missing_base.archive_catalog.push(NamedArchive {
            name: "master.mix -> loadmd.mix".to_string(),
            archive: make_new_format_mix("md-loading.bin", b"md"),
        });
        assert!(
            !missing_base
                .register_loading_archives()
                .expect("missing base archive is not an I/O failure")
        );
        assert_eq!(
            missing_base.loaded_archive_names(),
            vec!["master.mix -> loadmd.mix".to_string()]
        );
    }

    #[test]
    fn load_file_from_mix_cache_survives_theater_replacement_and_normalizes_case() {
        let mut manager = AssetManager {
            archives: vec![NamedArchive {
                name: "base.mix".to_string(),
                archive: make_new_format_mix("base.bin", b"base"),
            }],
            archive_catalog: vec![
                NamedArchive {
                    name: "master.mix -> snow.mix".to_string(),
                    archive: make_new_format_mix("weather.bin", b"snow"),
                },
                NamedArchive {
                    name: "master.mix -> temperat.mix".to_string(),
                    archive: make_new_format_mix("weather.bin", b"temperate"),
                },
            ],
            deferred_md_archives: Vec::new(),
            lookup_index: HashMap::new(),
            mix_file_cache: Mutex::new(HashMap::new()),
            loose_files: HashMap::new(),
            audio_pairs: Vec::new(),
            ini_roots: Default::default(),
            archive_names: Default::default(),
            active_theater: None,
            active_theater_archives: Vec::new(),
            active_sidebar_archives: Vec::new(),
            ra2_dir: PathBuf::new(),
            mod_dir: None,
            client_install: None,
            ares_setting: Default::default(),
            kratos_setting: Default::default(),
            npatch_setting: Default::default(),
            pinned_names: None,
        };
        manager.rebuild_indexes();
        manager
            .activate_theater_archives("SNOW", &["snow.mix"])
            .expect("activate snow");

        let first = manager
            .load_file_from_mix("Weather.Bin")
            .expect("first MIX load");
        assert_eq!(&*first.bytes, b"snow");

        manager
            .activate_theater_archives("TEMPERATE", &["temperat.mix"])
            .expect("replace theater");
        assert_eq!(
            manager
                .resolve_ref("WEATHER.BIN")
                .map(|result| result.bytes),
            Some(&b"temperate"[..])
        );

        let cached = manager
            .load_file_from_mix("WEATHER.BIN")
            .expect("cached MIX load");
        assert_eq!(&*cached.bytes, b"snow");
        assert!(Arc::ptr_eq(&first.bytes, &cached.bytes));
        assert_eq!(cached.source_archive.as_ref(), "master.mix -> snow.mix");
    }

    #[test]
    fn first_registered_crc_duplicate_wins() {
        let directory = TestDirectory::new("first-registered-crc-duplicate");
        let mut manager = empty_manager(directory.path());
        manager.append_registered_archive(NamedArchive {
            name: "first.mix".to_string(),
            archive: make_new_format_mix("audio.idx", b"first"),
        });
        manager.append_registered_archive(NamedArchive {
            name: "second.mix".to_string(),
            archive: make_new_format_mix("audio.idx", b"second"),
        });

        let (bytes, source) = manager
            .get_with_source("audio.idx")
            .expect("indexed lookup should find audio.idx");
        assert_eq!(bytes, b"first");
        assert_eq!(source, "first.mix");

        let resolved = manager
            .resolve_ref("audio.idx")
            .expect("observational resolution should preserve first match");
        assert_eq!(resolved.bytes, b"first");
        assert_eq!(resolved.source_archive, "first.mix");
        assert_eq!(resolved.entry_id, mix_hash("audio.idx"));
    }

    #[test]
    fn archive_lookup_matches_nested_leaf_aliases() {
        let mut manager = AssetManager {
            archives: vec![NamedArchive {
                name: "language.mix -> audio.mix".to_string(),
                archive: make_new_format_mix("audio.idx", b"test"),
            }],
            archive_catalog: Vec::new(),
            deferred_md_archives: Vec::new(),
            lookup_index: HashMap::new(),
            mix_file_cache: Mutex::new(HashMap::new()),
            loose_files: HashMap::new(),
            audio_pairs: Vec::new(),
            ini_roots: Default::default(),
            archive_names: Default::default(),
            active_theater: None,
            active_theater_archives: Vec::new(),
            active_sidebar_archives: Vec::new(),
            ra2_dir: PathBuf::new(),
            mod_dir: None,
            client_install: None,
            ares_setting: Default::default(),
            kratos_setting: Default::default(),
            npatch_setting: Default::default(),
            pinned_names: None,
        };
        manager.rebuild_indexes();

        assert!(manager.archive("audio.mix").is_some());
        assert!(manager.archive("language.mix -> audio.mix").is_some());
    }

    #[test]
    fn neutral_sidebar_mix_names_match_retail_hashes_and_catalog() {
        let expected = [("sidenc01.mix", 0x330A_4ADF), ("sidenc02.mix", 0x74AA_300F)];

        for (name, entry_id) in expected {
            assert_eq!(mix_hash(name), entry_id);
            assert!(KNOWN_NESTED_MIX_NAMES.contains(&name));
        }
    }

    #[test]
    fn registering_nested_archive_appends_without_displacing_first_winner() {
        let nested_bytes = make_new_format_mix_bytes("duplicate.bin", b"late");
        let mut manager = AssetManager {
            archives: vec![
                NamedArchive {
                    name: "early.mix".to_string(),
                    archive: make_new_format_mix("duplicate.bin", b"early"),
                },
                NamedArchive {
                    name: "master.mix".to_string(),
                    archive: make_new_format_mix("audio.mix", &nested_bytes),
                },
            ],
            archive_catalog: Vec::new(),
            deferred_md_archives: Vec::new(),
            lookup_index: HashMap::new(),
            mix_file_cache: Mutex::new(HashMap::new()),
            loose_files: HashMap::new(),
            audio_pairs: Vec::new(),
            ini_roots: Default::default(),
            archive_names: Default::default(),
            active_theater: None,
            active_theater_archives: Vec::new(),
            active_sidebar_archives: Vec::new(),
            ra2_dir: PathBuf::new(),
            mod_dir: None,
            client_install: None,
            ares_setting: Default::default(),
            kratos_setting: Default::default(),
            npatch_setting: Default::default(),
            pinned_names: None,
        };
        manager.rebuild_indexes();
        manager.catalog_named_nested_archives();

        manager
            .load_nested("audio.mix")
            .expect("named child archive should register");

        assert_eq!(manager.loaded_archive_names()[2], "master.mix -> audio.mix");
        let (bytes, source) = manager
            .get_with_source("duplicate.bin")
            .expect("duplicate should resolve");
        assert_eq!(bytes, b"early");
        assert_eq!(source, "early.mix");
    }

    #[test]
    fn neutral_archive_registration_preserves_md_first_winner() {
        let mut manager = AssetManager {
            archives: Vec::new(),
            archive_catalog: vec![
                NamedArchive {
                    name: "ra2md.mix -> ntrlmd.mix".to_string(),
                    archive: make_new_format_mix("duplicate.shp", b"yr"),
                },
                NamedArchive {
                    name: "ra2.mix -> neutral.mix".to_string(),
                    archive: make_new_format_mix("duplicate.shp", b"base"),
                },
            ],
            deferred_md_archives: Vec::new(),
            lookup_index: HashMap::new(),
            mix_file_cache: Mutex::new(HashMap::new()),
            loose_files: HashMap::new(),
            audio_pairs: Vec::new(),
            ini_roots: Default::default(),
            archive_names: Default::default(),
            active_theater: None,
            active_theater_archives: Vec::new(),
            active_sidebar_archives: Vec::new(),
            ra2_dir: PathBuf::new(),
            mod_dir: None,
            client_install: None,
            ares_setting: Default::default(),
            kratos_setting: Default::default(),
            npatch_setting: Default::default(),
            pinned_names: None,
        };
        manager.rebuild_indexes();

        assert!(
            manager
                .register_neutral_archives()
                .expect("register neutral pair")
        );
        assert_eq!(
            manager.loaded_archive_names(),
            [
                "ra2md.mix -> ntrlmd.mix".to_string(),
                "ra2.mix -> neutral.mix".to_string(),
            ]
        );

        let loaded = manager
            .load_file_from_mix("DUPLICATE.SHP")
            .expect("registered neutral asset");
        assert_eq!(&*loaded.bytes, b"yr");
        assert_eq!(loaded.source_archive.as_ref(), "ra2md.mix -> ntrlmd.mix");
    }

    #[test]
    fn neutral_archive_registration_stops_when_md_archive_is_missing() {
        let mut manager = AssetManager {
            archives: Vec::new(),
            archive_catalog: vec![NamedArchive {
                name: "ra2.mix -> neutral.mix".to_string(),
                archive: make_new_format_mix("base-only.shp", b"base"),
            }],
            deferred_md_archives: Vec::new(),
            lookup_index: HashMap::new(),
            mix_file_cache: Mutex::new(HashMap::new()),
            loose_files: HashMap::new(),
            audio_pairs: Vec::new(),
            ini_roots: Default::default(),
            archive_names: Default::default(),
            active_theater: None,
            active_theater_archives: Vec::new(),
            active_sidebar_archives: Vec::new(),
            ra2_dir: PathBuf::new(),
            mod_dir: None,
            client_install: None,
            ares_setting: Default::default(),
            kratos_setting: Default::default(),
            npatch_setting: Default::default(),
            pinned_names: None,
        };
        manager.rebuild_indexes();

        assert!(
            !manager
                .register_neutral_archives()
                .expect("missing MD archive is the native optional path")
        );
        assert!(manager.load_file_from_mix("BASE-ONLY.SHP").is_none());
    }

    #[test]
    fn load_file_from_mix_fills_from_loose_before_mix_and_stays_sticky() {
        let mut manager = AssetManager {
            archives: vec![NamedArchive {
                name: "first.mix".to_string(),
                archive: make_new_format_mix("ra2md.csf", b"archived"),
            }],
            archive_catalog: Vec::new(),
            deferred_md_archives: Vec::new(),
            lookup_index: HashMap::new(),
            mix_file_cache: Mutex::new(HashMap::new()),
            loose_files: HashMap::from([(
                "ra2md.csf".to_string(),
                LooseAsset {
                    path: PathBuf::from("RA2MD.CSF"),
                    source_name: "loose:RA2MD.CSF".to_string(),
                    bytes: OnceLock::from(Some(Arc::from(&b"loose"[..]))),
                    installation_copy: None,
                },
            )]),
            audio_pairs: Vec::new(),
            ini_roots: Default::default(),
            archive_names: Default::default(),
            active_theater: None,
            active_theater_archives: Vec::new(),
            active_sidebar_archives: Vec::new(),
            ra2_dir: PathBuf::new(),
            mod_dir: None,
            client_install: None,
            ares_setting: Default::default(),
            kratos_setting: Default::default(),
            npatch_setting: Default::default(),
            pinned_names: None,
        };
        manager.rebuild_indexes();

        assert!(manager.contains("Ra2Md.CsF"));
        let (bytes, source) = manager
            .get_with_source("Ra2Md.CsF")
            .expect("case-insensitive loose file should resolve");
        assert_eq!(bytes, b"loose");
        assert_eq!(source, "loose:RA2MD.CSF");

        let first = manager
            .load_file_from_mix("RA2MD.CSF")
            .expect("loose file should fill cache before registered MIX");
        assert_eq!(&*first.bytes, b"loose");
        assert_eq!(first.source_archive.as_ref(), "loose:RA2MD.CSF");
        assert_eq!(first.entry_id, mix_hash("RA2MD.CSF"));

        manager.loose_files.clear();
        assert_eq!(
            manager.resolve_ref("RA2MD.CSF").map(|found| found.bytes),
            Some(&b"archived"[..])
        );
        let cached = manager
            .load_file_from_mix("ra2md.csf")
            .expect("cached loose winner");
        assert_eq!(&*cached.bytes, b"loose");
        assert!(Arc::ptr_eq(&first.bytes, &cached.bytes));
        assert_eq!(cached.source_archive.as_ref(), "loose:RA2MD.CSF");
    }

    #[test]
    fn theater_group_replaces_old_archives_and_repeated_identity_is_noop() {
        let mut manager = AssetManager {
            archives: vec![NamedArchive {
                name: "base.mix".to_string(),
                archive: make_new_format_mix("base.bin", b"base"),
            }],
            archive_catalog: vec![
                NamedArchive {
                    name: "master.mix -> snow.mix".to_string(),
                    archive: make_new_format_mix("snow.bin", b"snow"),
                },
                NamedArchive {
                    name: "master.mix -> temperat.mix".to_string(),
                    archive: make_new_format_mix("temperate.bin", b"temperate"),
                },
            ],
            deferred_md_archives: Vec::new(),
            lookup_index: HashMap::new(),
            mix_file_cache: Mutex::new(HashMap::new()),
            loose_files: HashMap::new(),
            audio_pairs: Vec::new(),
            ini_roots: Default::default(),
            archive_names: Default::default(),
            active_theater: None,
            active_theater_archives: Vec::new(),
            active_sidebar_archives: Vec::new(),
            ra2_dir: PathBuf::new(),
            mod_dir: None,
            client_install: None,
            ares_setting: Default::default(),
            kratos_setting: Default::default(),
            npatch_setting: Default::default(),
            pinned_names: None,
        };
        manager.rebuild_indexes();

        manager
            .activate_theater_archives("SNOW", &["snow.mix"])
            .expect("snow group");
        assert!(manager.contains("snow.bin"));
        assert_eq!(manager.archives.len(), 2);

        manager
            .activate_theater_archives("snow", &["snow.mix"])
            .expect("same theater is a no-op");
        assert_eq!(manager.archives.len(), 2);

        manager
            .activate_theater_archives("TEMPERATE", &["temperat.mix"])
            .expect("temperate group");
        assert!(!manager.contains("snow.bin"));
        assert!(manager.contains("temperate.bin"));
        assert_eq!(manager.archives.len(), 2);
    }

    #[test]
    fn theater_group_skips_malformed_middle_slot_and_commits_new_identity() {
        let directory = TestDirectory::new("theater-middle-failure");
        directory.write_mix("snow.mix", "snow.bin", b"snow");
        directory.write_mix("temperat.mix", "temperate.bin", b"temperate");
        std::fs::write(directory.path().join("tem.mix"), b"not a MIX")
            .expect("write malformed middle archive");
        directory.write_mix("isotemmd.mix", "iso-md.bin", b"iso-md");

        let mut manager = empty_manager(directory.path());
        manager
            .activate_theater_archives("SNOW", &["snow.mix"])
            .expect("activate initial snow group");
        manager
            .activate_theater_archives(
                "TEMPERATE",
                &["temperat.mix", "tem.mix", "isotemmd.mix", "isotemp.mix"],
            )
            .expect("malformed optional slot is skipped");

        assert_eq!(manager.active_theater.as_deref(), Some("TEMPERATE"));
        assert_eq!(
            manager.active_theater_archives,
            ["temperat.mix", "isotemmd.mix"]
        );
        assert_eq!(
            manager.registered_archive_names(),
            ["temperat.mix", "isotemmd.mix"]
        );
        assert!(!manager.contains("snow.bin"));
        assert_eq!(manager.get_ref("iso-md.bin"), Some(&b"iso-md"[..]));

        manager
            .activate_theater_archives(
                "temperate",
                &["temperat.mix", "tem.mix", "isotemmd.mix", "isotemp.mix"],
            )
            .expect("same theater is a no-op");
        assert_eq!(
            manager.registered_archive_names(),
            ["temperat.mix", "isotemmd.mix"]
        );
    }
}

#[cfg(all(test, tests_assets))]
mod ra2_archive_name_tests {
    use super::is_md_startup_archive;

    #[test]
    fn md_startup_archives_are_recognised_with_and_without_numeric_slots() {
        for name in [
            "ra2md.mix",
            "langmd.mix",
            "audiomd.mix",
            "conqmd.mix",
            "genermd.mix",
            "isogenmd.mix",
            "cameomd.mix",
            "cachemd.mix",
            "localmd.mix",
            "loadmd.mix",
            "sidec01md.mix",
            "sidec02md.mix",
            "expandmd01.mix",
            "expandmd96.mix",
            "mapsmd03.mix",
            "multimd.mix",
            "thememd.mix",
            "movmd03.mix",
            "isourbmd.mix",
            "isotemmd.mix",
        ] {
            assert!(is_md_startup_archive(name), "expected md: {name}");
        }
    }

    #[test]
    fn base_archives_are_never_treated_as_md() {
        for name in [
            "ra2.mix",
            "language.mix",
            "audio.mix",
            "conquer.mix",
            "generic.mix",
            "isogen.mix",
            "cameo.mix",
            "cache.mix",
            "local.mix",
            "load.mix",
            "sidec01.mix",
            "sidec02.mix",
            "expand01.mix",
            "maps01.mix",
            "multi.mix",
            "theme.mix",
            "movies01.mix",
            "isourb.mix",
            "isotemp.mix",
        ] {
            assert!(!is_md_startup_archive(name), "unexpected md: {name}");
        }
    }
}
