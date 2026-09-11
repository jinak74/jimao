use std::sync::Arc;

use crate::assets::asset_manager::{AssetManager, AssetResolutionRef};
use crate::assets::error::AssetError;
use crate::assets::mix_archive::MixArchive;
use crate::rules::ini_parser::IniFile;
use crate::rules::ini_parser::directives::{
    DirectiveDiagnostic, DirectiveOptions, include_identity, process_directives,
};
use crate::rules::personal_rules::PersonalRules;
use crate::rules::process_owner::{NativeLangRuleSource, NativeRulesProcessOwner};
use crate::rules::ruleset::RuleSet;
use crate::rules::sound_ini::{EvaRegistry, SoundRegistry};
use crate::util::sha256::sha256_hex;

const MAX_INCLUDED_SOURCE_BYTES: usize = 32 * 1024 * 1024;
const INCLUDE_BYTES_EXCEEDED: &str = "INI included sources exceed the 32 MiB expansion budget";

#[derive(Clone, Debug, serde::Serialize)]
pub struct IniSourceIdentity {
    pub(crate) logical_name: String,
    pub source_archive: String,
    pub(crate) entry_id: i32,
    pub(crate) payload_len: usize,
    pub(crate) source_sha256: String,
}

#[derive(Debug)]
#[cfg_attr(any(test, feature = "test-support"), derive(Clone))]
pub struct SelectedIni {
    pub ini: IniFile,

    pub(crate) physical_ini: IniFile,
    pub source: IniSourceIdentity,

    pub included_sources: Vec<IniSourceIdentity>,
    pub directive_diagnostics: Vec<DirectiveDiagnostic>,
}

enum OptionalIniSelection {
    Absent,
    Selected(SelectedIni),
    SelectionFailed(String),
}

pub fn select_ini(assets: &AssetManager, name: &str) -> Result<SelectedIni, String> {
    select_game_ini(assets, name, assets.ships_ares())
}

pub(crate) fn select_game_ini(
    assets: &AssetManager,
    name: &str,
    ships_ares: bool,
) -> Result<SelectedIni, String> {
    let _ares_way = crate::rules::ares_switch::read_ares_way(ships_ares);
    if expands_directives(ships_ares) {
        select_ini_with_options(assets, name, DirectiveOptions::production())
    } else {
        select_physical_ini(assets, name)
    }
}

fn expands_directives(ships_ares: bool) -> bool {
    ships_ares || crate::rules::PHOBOS_ENABLED
}

pub fn select_ini_with_options(
    assets: &AssetManager,
    name: &str,
    options: DirectiveOptions,
) -> Result<SelectedIni, String> {
    let mut selected = select_physical_ini(assets, name)?;
    let (expanded, included_sources) = expand_ini_with_assets(assets, selected.ini, name, options)?;
    selected.ini = expanded.ini;
    selected.included_sources = included_sources;
    selected.directive_diagnostics = expanded.diagnostics;
    Ok(selected)
}

pub(crate) fn expand_ini_with_assets(
    assets: &AssetManager,
    ini: IniFile,
    name: &str,
    options: DirectiveOptions,
) -> Result<
    (
        crate::rules::ini_parser::directives::ExpandedIni,
        Vec<IniSourceIdentity>,
    ),
    String,
> {
    let mut included_sources = Vec::new();
    let mut included_bytes = 0usize;
    let mut exceeded_budget = false;
    let expanded = process_directives(
        ini,
        name,
        |reference| {

            let logical = include_identity(reference);
            let remaining = MAX_INCLUDED_SOURCE_BYTES - included_bytes;
            let resolved = match assets.resolve_ref_bounded(&logical, remaining) {
                Ok(Some(resolved)) => resolved,
                Ok(None) => return Ok(None),
                Err(AssetError::ReadLimitExceeded { .. }) => {
                    exceeded_budget = true;
                    return Err(INCLUDE_BYTES_EXCEEDED.into());
                }
                Err(error) => return Err(error.to_string()),
            };

            included_bytes += resolved.bytes.len();
            log::info!(
                "Including {logical} ({} bytes) from {}",
                resolved.bytes.len(),
                resolved.source_archive
            );
            included_sources.push(source_identity(&logical, &resolved));
            Ok(Some(resolved.bytes.to_vec()))
        },
        options,
    );
    if exceeded_budget {
        return Err(INCLUDE_BYTES_EXCEEDED.into());
    }
    let expanded = expanded.map_err(|error| error.to_string())?;
    for diagnostic in &expanded.diagnostics {
        log::warn!("INI directive: {diagnostic}");
    }
    Ok((expanded, included_sources))
}

fn select_physical_ini(assets: &AssetManager, name: &str) -> Result<SelectedIni, String> {
    let selected = assets
        .resolve_ref(name)
        .ok_or_else(|| format!("retail INI {name} is unavailable"))?;
    parse_physical_ini(name, selected)
}

fn parse_physical_ini(name: &str, selected: AssetResolutionRef<'_>) -> Result<SelectedIni, String> {
    log::info!(
        "Loading {name} ({} bytes) from {}",
        selected.bytes.len(),
        selected.source_archive
    );
    let ini = IniFile::from_bytes(selected.bytes)
        .map_err(|error| format!("parse {name} from {}: {error}", selected.source_archive))?;
    Ok(SelectedIni {
        ini: ini.clone(),
        physical_ini: ini,
        included_sources: Vec::new(),
        directive_diagnostics: Vec::new(),
        source: source_identity(name, &selected),
    })
}

fn source_identity(name: &str, selected: &AssetResolutionRef<'_>) -> IniSourceIdentity {
    IniSourceIdentity {
        logical_name: name.to_owned(),
        source_archive: selected.source_archive.to_owned(),
        entry_id: selected.entry_id,
        payload_len: selected.bytes.len(),
        source_sha256: sha256_hex(selected.bytes),
    }
}

pub fn select_mode_ini(
    assets: &AssetManager,
    selected_name: Option<&str>,
) -> Result<Option<IniFile>, String> {
    let Some(name) = selected_name else {
        return Ok(None);
    };
    let name = name.trim();
    if name.is_empty() {
        return Ok(Some(IniFile::empty()));
    }
    if assets.resolve_ref(name).is_none() {
        log::warn!("Selected mode INI {name} is missing; processing an empty layer");
        return Ok(Some(IniFile::empty()));
    }
    select_ini(assets, name).map(|selected| Some(selected.ini))
}

#[cfg_attr(any(test, feature = "test-support"), derive(Clone))]
pub struct RetailRulesSources {
    pub rulesmd: SelectedIni,
    pub langrule: Option<SelectedIni>,
    langrule_selection_failure: Option<String>,
    pub artmd: SelectedIni,
    personal_rules: PersonalRules,

    ships_ares: bool,

    ares_keys_off: bool,

    kratos_setting: crate::util::kratos_launch::KratosSetting,

    npatch_setting: crate::util::npatch_launch::NpatchSetting,
}

impl RetailRulesSources {

    pub fn select(assets: &AssetManager) -> Result<Self, String> {
        Self::select_for_game(assets, assets.ships_ares())
    }

    pub(crate) fn select_for_game(assets: &AssetManager, ships_ares: bool) -> Result<Self, String> {
        let rulesmd = select_game_ini(assets, assets.ini_roots().rules(), ships_ares)?;

        let langrule = if assets.mod_selected() {
            select_optional_ini(assets, "langrule.ini", ships_ares)
        } else {
            OptionalIniSelection::Absent
        };
        let (langrule, langrule_selection_failure) = match langrule {
            OptionalIniSelection::Absent => (None, None),
            OptionalIniSelection::Selected(selected) => (Some(selected), None),
            OptionalIniSelection::SelectionFailed(error) => (None, Some(error)),
        };
        let artmd = select_game_ini(assets, assets.ini_roots().art(), ships_ares)?;
        Ok(Self {
            rulesmd,
            langrule,
            langrule_selection_failure,
            artmd,
            personal_rules: PersonalRules::default(),
            ships_ares,
            ares_keys_off: assets.ares_setting() == crate::util::ares_launch::AresSetting::Off,
            kratos_setting: assets.kratos_setting(),
            npatch_setting: assets.npatch_setting(),
        })
    }

    pub fn with_personal_rules(mut self, personal_rules: PersonalRules) -> Self {
        self.personal_rules = personal_rules;
        self
    }

    pub fn into_owner(
        self,
        sounds: Arc<SoundRegistry>,
        eva: Arc<EvaRegistry>,
    ) -> Result<NativeRulesProcessOwner, String> {
        let langrule = match (self.langrule, self.langrule_selection_failure) {
            (Some(source), _) => Some(NativeLangRuleSource::Selected(source)),
            (None, Some(error)) => Some(NativeLangRuleSource::SelectionFailed(error)),
            (None, None) => None,
        };
        let owner = NativeRulesProcessOwner::from_named_cold_start_sources(
            self.rulesmd.ini,
            langrule,
            self.artmd.ini,
            sounds,
            eva,
            [
                self.rulesmd.source.logical_name,
                self.artmd.source.logical_name,
            ],
            self.personal_rules,
            self.ships_ares,
            self.ares_keys_off,
            self.kratos_setting,
            self.npatch_setting,
        )
        .map_err(|error| format!("Native rules cold startup failed: {error}"))?;
        Ok(owner)
    }

    pub fn into_startup(
        self,
        sounds: Arc<SoundRegistry>,
        eva: Arc<EvaRegistry>,
    ) -> Result<StartupRulesLoad, String> {
        let native_owner = self.into_owner(sounds, eva)?;
        let (compatibility_rules, compatibility_projection) =
            match native_owner.startup_compatibility_projection() {
                Ok(processed) => {
                    let mut compatibility_rules = RuleSet::from_processed_rules(&processed)
                        .map_err(|error| {
                            log::warn!("Failed to parse startup rules projection: {error}")
                        })
                        .ok();
                    if let Some(rules) = compatibility_rules.as_mut() {
                        native_owner.bind_type_audio_references(rules, &processed);
                    }
                    let compatibility_projection =
                        processed.into_projection_discarding_native_receipt();
                    (compatibility_rules, Some(compatibility_projection))
                }
                Err(error) => {
                    log::warn!("Failed to build startup rules projection: {error}");
                    (None, None)
                }
            };

        Ok(StartupRulesLoad {
            compatibility_rules,
            compatibility_projection,
            native_owner,
        })
    }
}

fn select_optional_ini(
    assets: &AssetManager,
    name: &str,
    ships_ares: bool,
) -> OptionalIniSelection {
    if assets.resolve_ref(name).is_none() {
        return OptionalIniSelection::Absent;
    }
    match select_game_ini(assets, name, ships_ares) {
        Ok(selected) => OptionalIniSelection::Selected(selected),
        Err(error) => OptionalIniSelection::SelectionFailed(error),
    }
}

const SHIPPED_ARCHIVES: [&str; 5] = [
    "langmd.mix",
    "language.mix",
    "expandmd01.mix",
    "ra2md.mix",
    "ra2.mix",
];

const SHIPPED_MASTER: &str = "ra2md.mix";
const SHIPPED_LOCAL: &str = "localmd.mix";

pub fn shipped_source(source: &str) -> bool {
    !source.starts_with("loose:")
        && SHIPPED_ARCHIVES
            .iter()
            .any(|shipped| outermost_archive(source).eq_ignore_ascii_case(shipped))
}

pub fn game_folder_file(source: &str) -> String {
    match source.strip_prefix("loose:") {
        Some(path) => std::path::Path::new(path).file_name().map_or_else(
            || path.to_owned(),
            |file| file.to_string_lossy().into_owned(),
        ),
        None => outermost_archive(source).to_owned(),
    }
}

pub(crate) type RetailArchive<'a> = (&'a str, Option<&'a str>, std::borrow::Cow<'a, MixArchive>);

pub(crate) fn registered_retail(asset_manager: &AssetManager) -> Vec<RetailArchive<'_>> {
    asset_manager
        .registered_archives()
        .filter_map(|(source, archive)| {
            let (replaces, retail) = retail_archive(asset_manager, source, Some(archive))?;
            Some((source, replaces, retail))
        })
        .collect()
}

pub(crate) fn retail_archive<'a>(
    assets: &AssetManager,
    source: &'a str,
    archive: Option<&'a MixArchive>,
) -> Option<(Option<&'a str>, std::borrow::Cow<'a, MixArchive>)> {
    if let Some(archive) = archive.filter(|_| shipped_source(source)) {
        return Some((None, std::borrow::Cow::Borrowed(archive)));
    }
    let name = source.rsplit("->").next().unwrap_or(source).trim();
    shipped_nested_archive(assets, name).map(|copy| (Some(source), std::borrow::Cow::Owned(copy)))
}

pub(crate) struct FolderFiles<'a> {
    assets: &'a AssetManager,

    retail: std::cell::OnceCell<Vec<RetailArchive<'a>>>,
}

impl<'a> FolderFiles<'a> {
    pub(crate) fn new(assets: &'a AssetManager) -> Self {
        Self {
            assets,
            retail: std::cell::OnceCell::new(),
        }
    }

    pub(crate) fn read(&self, name: &str) -> Option<(&'a [u8], Option<String>)> {
        let (bytes, source) = self.assets.get_with_source_ref(name)?;
        Some((
            bytes,
            (!shipped_source(source)).then(|| game_folder_file(source)),
        ))
    }

    pub(crate) fn shipped(&self, name: &str) -> Option<&[u8]> {
        let id = crate::assets::mix_hash::mix_hash(name);
        self.retail
            .get_or_init(|| registered_retail(self.assets))
            .iter()
            .find(|(_, _, archive)| archive.contains_id(id))
            .and_then(|(_, _, archive)| archive.get_by_id(id))
    }

    pub(crate) fn read_noting<V: PartialEq>(
        &self,
        name: &str,
        value: impl Fn(&[u8]) -> V,
        changed: &mut std::collections::BTreeSet<String>,
    ) -> Option<&'a [u8]> {
        let (bytes, folder_file) = self.read(name)?;
        if let Some(file) = folder_file
            && self.shipped(name).map(&value) != Some(value(bytes))
        {
            changed.insert(file);
        }
        Some(bytes)
    }

    pub(crate) fn note_stand_in<V: PartialEq, N: AsRef<str>>(
        &self,
        file: &str,
        taken: Option<V>,
        retail: impl IntoIterator<Item = N>,
        value: impl FnOnce(&[u8]) -> Option<V>,
        changed: &mut std::collections::BTreeSet<String>,
    ) -> bool {
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let shipped = retail
            .into_iter()
            .find_map(|name| self.shipped(name.as_ref()))
            .and_then(value);

        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let shipped = retail
            .into_iter()
            .find_map(|name| self.shipped_shared(name.as_ref()))
            .and_then(|bytes| value(&*bytes));
        if shipped == taken {
            return false;
        }
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        match self.assets.get_with_source_ref(file) {
            Some((_, source)) if shipped_source(source) => {}
            Some((_, source)) => {
                changed.insert(game_folder_file(source));
            }
            None => {
                changed.insert(file.to_owned());
            }
        }

        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        match self
            .assets
            .resolve_file_unkept_with_limit(file, None)
            .expect("unbounded asset resolution cannot exceed a read limit")
            .map(|resolved| resolved.source_archive())
        {
            Some(source) if shipped_source(source) => {}
            Some(source) => {
                changed.insert(game_folder_file(source));
            }
            None => {
                changed.insert(file.to_owned());
            }
        }
        true
    }

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    fn shipped_shared(&self, name: &str) -> Option<crate::assets::mix_archive::SharedBytes> {
        let id = crate::assets::mix_hash::mix_hash(name);
        self.retail
            .get_or_init(|| registered_retail(self.assets))
            .iter()
            .find(|(_, _, archive)| archive.contains_id(id))
            .and_then(|(_, _, archive)| archive.get_shared_by_id(id))
    }
}

fn outermost_archive(source: &str) -> &str {
    source.split(" -> ").next().unwrap_or(source).trim()
}

pub(crate) fn shipped_nested_archive(assets: &AssetManager, name: &str) -> Option<MixArchive> {
    let id = crate::assets::mix_hash::mix_hash(name);
    SHIPPED_ARCHIVES.iter().find_map(|archive| {
        assets
            .archive_with_source(archive)?
            .1
            .nested_archive_by_id(id)
            .ok()
            .flatten()
    })
}

pub fn files_changing_shipped_inis(assets: &AssetManager, names: &[&str]) -> Vec<String> {
    let shipped = ShippedInis::new(assets);
    let mut files = Vec::with_capacity(names.len());
    for name in names {
        let Some(used) = shipped.used(name) else {
            continue;
        };
        if used.shipped == ShippedCopy::Same {
            continue;
        }
        let file = game_folder_file(used.source);
        if !files.contains(&file) {
            files.push(file);
        }
    }
    files
}

pub struct ShippedInis<'a> {
    assets: &'a AssetManager,

    local: std::cell::OnceCell<Option<MixArchive>>,
}

pub struct UsedIni<'a> {

    pub source: &'a str,
    pub bytes: &'a [u8],
    pub shipped: ShippedCopy<'a>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShippedCopy<'a> {

    Same,

    Changed(Option<&'a [u8]>),
}

impl<'a> UsedIni<'a> {

    pub fn shipped_bytes(&self) -> Option<&'a [u8]> {
        match self.shipped {
            ShippedCopy::Same => Some(self.bytes),
            ShippedCopy::Changed(shipped) => shipped,
        }
    }
}

impl<'a> ShippedInis<'a> {
    pub fn new(assets: &'a AssetManager) -> Self {
        Self {
            assets,
            local: std::cell::OnceCell::new(),
        }
    }

    pub fn used(&self, name: &str) -> Option<UsedIni<'_>> {
        let name = name.trim();
        let (source, bytes) = (!name.is_empty())
            .then(|| self.assets.installed_file(name))
            .flatten()?;
        let mut found = UsedIni {
            source,
            bytes,
            shipped: ShippedCopy::Same,
        };
        if shipped_source(source) {
            return Some(found);
        }
        let shipped = self.shipped(name).map(|(_, bytes)| bytes);
        let dropped = jim_drawing_keys(self.assets, name);
        if !shipped.is_some_and(|shipped| same_entries(shipped, bytes, dropped)) {
            found.shipped = ShippedCopy::Changed(shipped);
        }
        Some(found)
    }

    fn shipped(&self, name: &str) -> Option<(&'static str, &[u8])> {
        SHIPPED_ARCHIVES
            .iter()
            .find_map(|&archive| {
                self.assets
                    .archive_with_source(archive)
                    .and_then(|(_, mix)| mix.get_by_name(name))
                    .map(|bytes| (archive, bytes))
            })
            .or_else(|| Some((SHIPPED_MASTER, self.local()?.get_by_name(name)?)))
    }

    fn local(&self) -> Option<&MixArchive> {
        self.local
            .get_or_init(|| {
                self.assets
                    .archive_with_source(SHIPPED_MASTER)
                    .and_then(|(_, master)| {
                        master
                            .nested_archive_by_id(crate::assets::mix_hash::mix_hash(SHIPPED_LOCAL))
                            .ok()
                            .flatten()
                    })
            })
            .as_ref()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OriginalFiles {

    pub unpatched: bool,

    pub edited: Vec<String>,
}

pub fn original_files(
    assets: &AssetManager,
    rules_root: &str,
    inis: &[(&str, bool)],
) -> OriginalFiles {
    let shipped = ShippedInis::new(assets);
    let mut found = OriginalFiles::default();
    for &(name, reads_shipped) in inis {
        if !reads_shipped
            && shipped
                .used(name)
                .is_some_and(|used| used.shipped != ShippedCopy::Same)
        {
            continue;
        }
        let Some((archive, _)) = shipped.shipped(name) else {
            continue;
        };
        if name.eq_ignore_ascii_case(rules_root) && archive == SHIPPED_MASTER {
            log::warn!(
                "Yuri's Revenge without patch 1.001: {name} comes from {archive}'s \
                 {SHIPPED_LOCAL}, as no expandmd01.mix holds one"
            );
            found.unpatched = true;
        } else {
            log::warn!("{name} in {archive} is not the original game's");
            if !found.edited.iter().any(|edited| edited == archive) {
                found.edited.push(archive.to_owned());
            }
        }
    }
    found
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiFile {

    GameFolder,

    Original,
}

pub fn match_ai_file(assets: &AssetManager, network: bool, computers: bool) -> AiFile {
    let stock_root = assets
        .ini_roots()
        .ai()
        .eq_ignore_ascii_case(crate::util::ini_roots::IniRoots::default().ai());
    if network && !computers && !assets.mod_selected() && stock_root {
        AiFile::Original
    } else {
        AiFile::GameFolder
    }
}

pub fn select_ai_ini(assets: &AssetManager, file: AiFile) -> Result<IniFile, String> {
    let name = assets.ini_roots().ai();
    let shipped = ShippedInis::new(assets);
    let from_folder = assets
        .resolve_ref(name)
        .is_some_and(|used| !shipped_source(used.source_archive));
    if file == AiFile::Original
        && from_folder
        && let Some((_, bytes)) = shipped.shipped(name)
    {
        let ships_ares = assets.ships_ares();
        let _ares_way = crate::rules::ares_switch::read_ares_way(ships_ares);
        let ini = IniFile::from_bytes(bytes)
            .map_err(|error| format!("parse the original {name}: {error}"))?;
        if !expands_directives(ships_ares) {
            return Ok(ini);
        }
        return expand_ini_with_assets(assets, ini, name, DirectiveOptions::production())
            .map(|(expanded, _)| expanded.ini);
    }
    select_ini(assets, name).map(|selected| selected.ini)
}

fn same_entries(shipped: &[u8], used: &[u8], dropped: &[&str]) -> bool {
    shipped == used
        || match (IniFile::from_bytes(shipped), IniFile::from_bytes(used)) {
            (Ok(shipped), Ok(used)) => {
                shipped.multiplayer_digest_without(dropped)
                    == used.multiplayer_digest_without(dropped)
            }
            _ => false,
        }
}

pub fn jim_drawing_keys(assets: &AssetManager, name: &str) -> &'static [&'static str] {
    let name = name.trim();
    if name.eq_ignore_ascii_case(assets.ini_roots().art()) {
        crate::rules::art_data::JIM_ART_KEYS
    } else if crate::rules::theater::theater_ini_names(assets)
        .iter()
        .any(|theater| theater.eq_ignore_ascii_case(name))
    {
        crate::rules::theater::JIM_THEATER_KEYS
    } else {
        &[]
    }
}

pub struct StartupRulesLoad {
    compatibility_rules: Option<RuleSet>,
    compatibility_projection: Option<IniFile>,
    native_owner: NativeRulesProcessOwner,
}

impl StartupRulesLoad {
    pub fn into_parts(self) -> (Option<RuleSet>, Option<IniFile>, NativeRulesProcessOwner) {
        (
            self.compatibility_rules,
            self.compatibility_projection,
            self.native_owner,
        )
    }
}

pub fn load_startup_rules(
    assets: &AssetManager,
    sounds: Arc<SoundRegistry>,
    eva: Arc<EvaRegistry>,
) -> Option<NativeRulesProcessOwner> {
    RetailRulesSources::select(assets)
        .and_then(|sources| sources.into_owner(sounds, eva))
        .map_err(|error| log::warn!("{error}"))
        .ok()
}

#[cfg(all(test, tests_rules_o_z))]
#[path = "ini_root_tests.rs"]
mod ini_root_tests;

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::map::source::test_support::TestDirectory;

    #[test]
    fn include_byte_limit_refuses_sparse_source_before_retaining_a_snapshot() {
        let directory = TestDirectory::new("include-sparse-limit");
        directory.write("root.ini", b"[#include]\n0=child.ini\n");
        let child = directory.path().join("child.ini");
        let sparse = std::fs::File::create(&child).unwrap();
        sparse.set_len(32 * 1024 * 1024 + 1).unwrap();
        drop(sparse);
        let assets = AssetManager::from_loose_root_for_test(directory.path());
        let error = select_ini_with_options(&assets, "root.ini", DirectiveOptions::default())
            .err()
            .expect("even non-strict traversal must refuse an over-budget source");
        assert!(error.contains("32 MiB expansion budget"));

        let bytes = b"[Unit]\nValue=bounded\n";
        std::fs::write(child, bytes).unwrap();
        let selected =
            select_ini_with_options(&assets, "root.ini", DirectiveOptions::default()).unwrap();
        assert_eq!(selected.included_sources.len(), 1);
        assert_eq!(selected.included_sources[0].payload_len, bytes.len());
        assert_eq!(
            selected.included_sources[0].source_sha256,
            sha256_hex(bytes)
        );
        assert_eq!(
            selected
                .ini
                .section_or_empty("Unit")
                .read_string("Value", "", 32),
            "bounded"
        );
    }

    #[test]
    fn selected_sources_hash_consumed_bytes_and_survive_disk_changes() {
        let directory = TestDirectory::new("rules-selection");
        let root = b"[General]\r\nBuildSpeed=.7\r\nFlightLevel=1500\r\n";
        directory.write("rulesmd.ini", root);
        directory.write("artmd.ini", b"[TECH]\nFoundation=2x3\n");
        let assets = AssetManager::from_loose_root_for_test(directory.path());
        let selected = RetailRulesSources::select(&assets).expect("selected sources");
        assert_eq!(selected.rulesmd.source.source_sha256, sha256_hex(root));
        assert_eq!(selected.rulesmd.source.payload_len, root.len());
        assert!(selected.langrule.is_none());
        directory.write("rulesmd.ini", b"[General]\nBuildSpeed=9\n");
        directory.write("artmd.ini", b"[TECH]\nFoundation=8x8\n");
        let (_, _, mut owner) = selected
            .into_startup(Arc::default(), Default::default())
            .expect("cold startup")
            .into_parts();
        let (rules, projection, art, _) = owner
            .load_scenario(
                crate::rules::process_owner::NativeScenarioRulesPrefix::NonCampaign(None),
                &IniFile::empty(),
            )
            .expect("scenario from retained startup")
            .into_parts();
        assert_eq!(
            projection
                .section("General")
                .unwrap()
                .get_for_test("BuildSpeed"),
            Some(".7")
        );
        assert_eq!(
            art.section("TECH").unwrap().get_for_test("Foundation"),
            Some("2x3")
        );
        assert_eq!(
            rules.production.build_speed.bits(),
            f64::from(0.7_f32).to_bits()
        );
        assert_eq!(
            owner
                .selected_rules_root()
                .section("General")
                .unwrap()
                .get_for_test("FlightLevel"),
            Some("1500")
        );
    }

    #[test]
    fn optional_langrule_selection_preserves_absent_empty_and_bad_digest_sources() {
        use crate::assets::asset_manager::{MediaArchiveMode, test_support::audio_test_install};

        let install = audio_test_install("langrule-mod-install");
        let directory = TestDirectory::new("optional-langrule-physical-source");
        directory.write("rulesmd.ini", b"[General]\nBuildSpeed=.7\n");
        directory.write("artmd.ini", b"[TECH]\nFoundation=2x3\n");

        let open = || {
            AssetManager::with_mod(
                install.path(),
                Some(directory.path()),
                MediaArchiveMode::STOCK_DIGITAL,
            )
            .unwrap()
        };
        let absent_assets = open();
        assert!(
            RetailRulesSources::select(&absent_assets)
                .expect("required sources")
                .langrule
                .is_none(),
            "a missing physical source has no retained parsed layer"
        );

        directory.write("langrule.ini", b"");
        let empty_assets = open();
        let empty = RetailRulesSources::select(&empty_assets)
            .expect("required sources")
            .langrule
            .expect("present empty LANGRULE remains selected");
        assert_eq!(empty.source.payload_len, 0);
        assert!(empty.ini.is_empty());

        let invalid = b"[General]\nBuildSpeed=.58\n[Digest]\n1=AAAAAAAAAAAAAAAAAAAAAAAAAAA=\n";
        directory.write("langrule.ini", invalid);
        let invalid_assets = open();
        let selected = RetailRulesSources::select(&invalid_assets)
            .expect("required sources")
            .langrule
            .expect("a rejected digest is still a present physical source");
        assert_eq!(selected.source.payload_len, invalid.len());
        assert!(selected.ini.section("Digest").is_some());
    }

    #[test]
    fn a_game_with_ares_mix_selects_its_rules_with_ares_syntax() {
        use crate::assets::asset_manager::MediaArchiveMode;
        for ares_way in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
            let directory = crate::assets::asset_manager::test_support::audio_test_install(
                "ares-mix-rules-syntax",
            );
            std::fs::write(
                directory.path().join("rulesmd.ini"),
                b"[BuildingTypes]\n+=GAPOWR\n",
            )
            .unwrap();
            std::fs::write(
                directory.path().join("artmd.ini"),
                b"[GAPOWR]\nFoundation=2x2\n",
            )
            .unwrap();
            let mod_dir = TestDirectory::new("ares-rules-mod");
            let keys = |selected_mod: bool| {
                let assets = AssetManager::with_mod(
                    directory.path(),
                    selected_mod.then_some(mod_dir.path()),
                    MediaArchiveMode::STOCK_DIGITAL,
                )
                .unwrap();
                let sources = RetailRulesSources::select(&assets).unwrap();
                let keys: Vec<String> = sources
                    .rulesmd
                    .ini
                    .section_or_empty("BuildingTypes")
                    .keys()
                    .map(str::to_owned)
                    .collect();
                (assets.ships_ares(), sources.ships_ares, keys)
            };
            assert_eq!(keys(false), (false, false, vec!["+".to_owned()]));
            directory.write_mix("ares.mix", "ares.txt", b"ares");
            assert_eq!(keys(false), (false, false, vec!["+".to_owned()]));
            assert_eq!(keys(true), (true, true, vec!["var_0".to_owned()]));
        }
    }

    #[test]
    fn langrule_selection_expands_ares_includes_and_keeps_physical_root_for_digest() {
        use crate::assets::asset_manager::{MediaArchiveMode, test_support::audio_test_install};

        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let install = audio_test_install("langrule-include-install");
        let directory = TestDirectory::new("langrule-ares-include");
        directory.write("rulesmd.ini", b"[General]\nBuildSpeed=.7\n");
        directory.write("artmd.ini", b"[TECH]\nFoundation=2x3\n");
        directory.write(
            "langrule.ini",
            b"[#include]\n0=lang-extra.ini\n[General]\nBuildSpeed=.58\n",
        );
        directory.write(
            "lang-extra.ini",
            b"[General]\nBuildSpeed=.4\n[ColorAdd]\nLANG0=7,8,9\n",
        );

        install.write_mix("ares.mix", "ares.txt", b"ares");
        let assets = AssetManager::with_mod(
            install.path(),
            Some(directory.path()),
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        let selected = RetailRulesSources::select(&assets)
            .expect("required sources")
            .langrule
            .expect("physical LANGRULE");

        assert_eq!(selected.included_sources.len(), 1);
        assert_eq!(
            selected
                .ini
                .section_or_empty("General")
                .read_string("BuildSpeed", "", 16),
            ".4",
            "the Ares include wins in the composed LANGRULE layer"
        );
        assert_eq!(
            selected
                .physical_ini
                .section_or_empty("General")
                .read_string("BuildSpeed", "", 16),
            ".58",
            "Digest sees the selected physical root before include expansion"
        );
        assert!(selected.physical_ini.section("#include").is_some());
    }

    #[test]
    fn optional_mode_ini_missing_file_continues_with_an_empty_layer() {

        let directory = TestDirectory::new("optional-mode-ini-missing");
        directory.write(
            "rulesmd.ini",
            b"[General]\nBuildSpeed=.7\n[AudioVisual]\nSmoke=LATE\n",
        );
        directory.write("artmd.ini", b"[LATE]\nNext=CHILD\n[CHILD]\nRate=1\n");
        directory.write("MPEmptyMD.ini", b"");
        let assets = AssetManager::from_loose_root_for_test(directory.path());
        assert!(
            select_ini(&assets, "MPMissingMD.ini").is_err(),
            "the required-INI selector keeps a missing file fatal (rulesmd policy)"
        );
        let load = |name| {
            let selected = select_mode_ini(&assets, Some(name)).expect("select mode");
            let mut owner =
                load_startup_rules(&assets, Arc::default(), Default::default()).expect("startup");
            let (rules, ini, _, receipt) = owner
                .load_scenario(
                    crate::rules::process_owner::NativeScenarioRulesPrefix::NonCampaign(
                        selected.as_ref(),
                    ),
                    &IniFile::from_str("[Animations]\n0=MAP\n[General]\nFlightLevel=1500\n"),
                )
                .expect("scenario rebuild with selected mode")
                .into_parts();
            assert_eq!(
                rules.production.build_speed.bits(),
                f64::from(0.7_f32).to_bits()
            );
            assert_eq!(
                ini.section("General").unwrap().get_for_test("FlightLevel"),
                Some("1500")
            );
            let (pre, post) = receipt.into_parts();
            (rules.source_ini_hash(), pre.into_parts(), post.into_parts())
        };
        let missing = load("MPMissingMD.ini");
        let empty = load("MPEmptyMD.ini");
        assert_eq!(
            missing.2, empty.2,
            "a missing file must retain the empty Process pass"
        );
        assert_eq!(
            missing.1, empty.1,
            "the pre-reset constructor prefix stays identical"
        );
        assert_eq!(
            missing.0, empty.0,
            "selected empty sources have the same rules identity"
        );
        assert_eq!(
            load(""),
            empty,
            "an object with an empty filename still processes its INI"
        );
    }

    #[test]
    fn no_selected_mode_object_selects_no_layer() {
        let directory = TestDirectory::new("no-mode-ini");
        directory.write("rulesmd.ini", b"[General]\nBuildSpeed=.7\n");
        directory.write("artmd.ini", b"[TECH]\nFoundation=2x3\n");
        let assets = AssetManager::from_loose_root_for_test(directory.path());
        let selected = select_mode_ini(&assets, None).expect("no selected mode");
        assert!(selected.is_none());
    }

    #[test]
    fn optional_mode_ini_present_file_overlays_rulesmd_under_the_map() {
        let directory = TestDirectory::new("optional-mode-ini-present");
        directory.write(
            "rulesmd.ini",
            b"[General]\nBuildSpeed=.7\nFlightLevel=1500\n",
        );
        directory.write("artmd.ini", b"[TECH]\nFoundation=2x3\n");
        directory.write("MPBattleMD.ini", b"[General]\nFlightLevel=1200\n");
        let assets = AssetManager::from_loose_root_for_test(directory.path());
        let selected = select_mode_ini(&assets, Some("MPBattleMD.ini"))
            .expect("present optional INI selects")
            .expect("a present file yields a layer");
        assert_eq!(
            selected
                .section("General")
                .unwrap()
                .get_for_test("FlightLevel"),
            Some("1200")
        );
        let mut owner =
            load_startup_rules(&assets, Arc::default(), Default::default()).expect("startup");
        let (_, ini, _, _) = owner
            .load_scenario(
                crate::rules::process_owner::NativeScenarioRulesPrefix::NonCampaign(Some(
                    &selected,
                )),
                &IniFile::from_str("[General]\nBuildSpeed=1\n"),
            )
            .expect("scenario rebuild with the mode layer")
            .into_parts();
        let general = ini.section("General").unwrap();
        assert_eq!(
            general.get_for_test("FlightLevel"),
            Some("1200"),
            "the mode layer beats rulesmd"
        );
        assert_eq!(
            general.get_for_test("BuildSpeed"),
            Some("1"),
            "the map layer beats the mode layer"
        );
    }

    #[test]
    fn langrule_overlays_standalone_rulesmd_through_retained_owner() {

        let owner = NativeRulesProcessOwner::from_cold_start_sources(
            IniFile::from_str("[General]\nBuildSpeed=.7\nFlightLevel=1500\n"),
            Some(IniFile::from_str("[General]\nBuildSpeed=.58\n")),
            IniFile::empty(),
            Arc::default(),
            Default::default(),
        )
        .expect("cold startup");
        let processed = owner
            .startup_compatibility_projection()
            .expect("startup projection");
        let ini = processed.ini();
        assert_eq!(
            ini.section("General").unwrap().get_for_test("BuildSpeed"),
            Some(".58")
        );
        assert_eq!(
            ini.section("General").unwrap().get_for_test("FlightLevel"),
            Some("1500")
        );
        let rules = RuleSet::from_processed_rules(&processed).expect("processed rules");
        assert_eq!(
            rules.production.build_speed.bits(),
            f64::from(0.58_f32).to_bits()
        );
    }

    #[test]
    fn random_map_catalog_uses_retained_root_langrule_and_fixed_art() {
        use crate::assets::asset_manager::{MediaArchiveMode, test_support::audio_test_install};

        let install = audio_test_install("rmg-langrule-install");
        let directory = TestDirectory::new("rmg-retained-rules");

        directory.write(
            "rulesmd.ini",
            b"[BuildingTypes]\n0=TECH2\n[AI]\nNeutralTechBuildings=TECH1\n",
        );

        directory.write(
            "langrule.ini",
            b"[AI]\nNeutralTechBuildings=TECH2\n[Digest]\n1=CGLFHoNX2UiC0RYwRTmgBnJVpec=\n",
        );
        directory.write("artmd.ini", b"[TECH2]\nFoundation=2x3\n");
        let assets = AssetManager::with_mod(
            install.path(),
            Some(directory.path()),
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        let owner =
            load_startup_rules(&assets, Arc::default(), Default::default()).expect("startup");
        directory.write(
            "langrule.ini",
            b"[AI]\nNeutralTechBuildings=WRONG\n[Digest]\n1=CGLFHoNX2UiC0RYwRTmgBnJVpec=\n",
        );
        directory.write("artmd.ini", b"[TECH2]\nFoundation=1x1\n");
        let projected = owner
            .startup_compatibility_projection()
            .expect("read-only startup projection");
        let types = crate::map::rmg::tech_catalog::resolve(
            projected.neutral_tech_buildings(),
            owner.fixed_art(),
        );
        assert_eq!(types.len(), 1);
        assert_eq!(types[0].name, "TECH2");
        assert_eq!(
            types[0].footprint,
            vec![(0, 0), (1, 0), (0, 1), (1, 1), (0, 2), (1, 2)]
        );
        let again = owner
            .startup_compatibility_projection()
            .expect("repeated projection");
        assert_eq!(again.content_hash(), projected.content_hash());
    }

    #[test]
    #[ignore = "slow; run when changing what it covers"]
    fn stock_hills_battle_fields_match_retail_contracts() {
        use crate::util::fixed_math::SimFixed;
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = retail.rules;
        let gacnst = rules.object("GACNST").expect("retail GACNST");
        assert_eq!(gacnst.strength, 1000);
        assert_eq!(gacnst.armor, "concrete");
        assert_eq!(gacnst.adjacent, 2);
        assert_eq!(gacnst.power, 0);
        let gapowr = rules.object("GAPOWR").expect("retail GAPOWR");
        assert_eq!(gapowr.strength, 750);
        assert_eq!(gapowr.armor, "wood");
        assert_eq!(gapowr.adjacent, 2);
        assert_eq!(gapowr.power, 200);
        let amradr = rules.object("AMRADR").expect("retail AMRADR");
        assert_eq!(amradr.strength, 600);
        assert_eq!(amradr.armor, "steel");
        assert_eq!(amradr.adjacent, 2);
        assert_eq!(amradr.power, -50);
        assert!(amradr.radar);

        for id in ["GAWEAP", "NAWEAP", "GAYARD", "NAYARD", "YAWEAP", "YAYARD"] {
            assert!(
                rules
                    .object(id)
                    .is_some_and(|object| object.weapons_factory)
            );
        }
        for id in ["GAPILE", "GAPOWR"] {
            assert!(
                !rules
                    .object(id)
                    .is_some_and(|object| object.weapons_factory)
            );
        }

        assert_eq!(
            rules.object("APOC").expect("retail APOC").weight,
            SimFixed::lit("3.5")
        );
        assert_eq!(
            rules.object("MTNK").expect("retail MTNK").weight,
            SimFixed::ONE
        );
        assert_eq!(
            rules.object("DEST").expect("retail DEST").weight,
            SimFixed::lit("3")
        );
        assert_eq!(
            rules.general.direct_rocking_coefficient,
            SimFixed::lit("1.5")
        );
        assert_eq!(rules.general.fallback_coefficient, SimFixed::lit("0.1"));
        let v3wh = rules.warhead("V3WH").expect("processed retail V3WH");
        assert!(v3wh.rocker);
        assert!(!v3wh.direct_rocker);

        for id in ["GHOST", "TANY", "PTROOP"] {
            assert!(rules.object(id).is_some_and(|object| object.c4));
        }
        for id in ["CAMISC01", "CAMISC02", "CAMISC06", "AMMOCRAT"] {
            assert!(!rules.object(id).is_some_and(|object| object.can_c4));
        }
        let napowr = rules.object("NAPOWR").expect("retail NAPOWR");
        assert_eq!(napowr.strength, 750);
        assert!(napowr.can_c4);
        assert_eq!(rules.c4_delay_frames(), 26);
    }

    #[test]
    fn game_folder_files_that_change_shipped_inis_are_named() {
        use crate::assets::asset_manager::MediaArchiveMode;
        use crate::assets::asset_manager::test_support::audio_test_install;
        use crate::map::source::test_support::make_new_format_mix_bytes;
        let dir = audio_test_install("shipped-inis");
        let local = make_new_format_mix_bytes(&[("aimd.ini", b"[AI]\nValue=1\n")]);
        std::fs::remove_file(dir.path().join("localmd.mix")).unwrap();
        std::fs::write(
            dir.path().join("ra2md.mix"),
            make_new_format_mix_bytes(&[("localmd.mix", &local)]),
        )
        .unwrap();
        dir.write_mix(
            "expandmd01.mix",
            "rulesmd.ini",
            b"[General]\nBuildSpeed=.7\n",
        );
        let changed = || {
            let assets = AssetManager::new(dir.path(), MediaArchiveMode::STOCK_DIGITAL).unwrap();
            files_changing_shipped_inis(&assets, &["rulesmd.ini", "aimd.ini", "langrule.ini"])
        };
        assert!(changed().is_empty());

        dir.write_mix("langmd.mix", "langrule.ini", b"[General]\nName=x\n");
        assert!(changed().is_empty());
        let rules = dir.path().join("rulesmd.ini");
        std::fs::write(&rules, b"; same entries\r\n[General]\r\nBuildSpeed=.7\r\n").unwrap();
        assert!(changed().is_empty());
        std::fs::write(&rules, b"[General]\nBuildSpeed=.5\n").unwrap();
        dir.write_mix("expandmd99.mix", "aimd.ini", b"[AI]\nValue=2\n");
        assert_eq!(changed(), ["rulesmd.ini", "expandmd99.mix"]);
    }

    #[test]
    fn an_art_ini_that_only_adds_jims_drawing_keys_changes_no_game_file() {
        use crate::assets::asset_manager::MediaArchiveMode;
        use crate::assets::asset_manager::test_support::audio_test_install;
        use crate::map::source::test_support::make_new_format_mix_bytes;
        let dir = audio_test_install("shipped-art-pictures");
        let local = make_new_format_mix_bytes(&[
            ("artmd.ini", b"[GI]\nSequence=GISequence\n"),
            ("rulesmd.ini", b"[General]\nBuildSpeed=.7\n"),
        ]);
        std::fs::remove_file(dir.path().join("localmd.mix")).unwrap();
        std::fs::write(
            dir.path().join("ra2md.mix"),
            make_new_format_mix_bytes(&[("localmd.mix", &local)]),
        )
        .unwrap();
        let changed = || {
            let assets = AssetManager::new(dir.path(), MediaArchiveMode::STOCK_DIGITAL).unwrap();
            files_changing_shipped_inis(&assets, &["artmd.ini", "rulesmd.ini"])
        };
        let art = dir.path().join("artmd.ini");
        std::fs::write(
            &art,
            b"[GI]\nPicture=gi.png\nSequence=GISequence\nPictureSize=40,50\n\
              [APMUZZLE]\nPicture=apmuzzle.png\n",
        )
        .unwrap();
        assert!(changed().is_empty());
        std::fs::write(
            dir.path().join("rulesmd.ini"),
            b"[General]\nBuildSpeed=.7\nPicture=x.png\n",
        )
        .unwrap();
        assert_eq!(changed(), ["rulesmd.ini"]);
        std::fs::write(&art, b"[GI]\nPicture=gi.png\nSequence=Other\n").unwrap();
        assert_eq!(changed(), ["artmd.ini", "rulesmd.ini"]);
    }
}
