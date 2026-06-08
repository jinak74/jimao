use std::ffi::OsStr;
use std::path::PathBuf;

use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};
use crate::rules::ini_parser::IniFile;
use crate::test_fixture::once_per_process;

pub const GI_ART_EXCERPT: &str = "\
[GI]
Sequence=GISequence
Crawls=yes
FireUp=2
PrimaryFireFLH=80,0,105
SecondaryFireFLH=80,0,90
[GISequence]
Ready=0,1,1
Guard=0,1,1
Prone=86,1,6
Walk=8,6,6
FireUp=164,6,6
Down=260,2,2
Crawl=86,6,6
Up=276,2,2
FireProne=212,6,6
Idle1=56,15,0,S
Idle2=71,15,0,E
Die1=134,15,0
Die2=149,15,0
Die3=0,1,1
Die4=0,1,1
Die5=0,1,1
Deploy=300,15,0
Deployed=292,1,1
DeployedFire=315,6,6
DeployedIdle=0,0,0
Undeploy=276,2,2
Paradrop=363,1,0
Cheer=364,8,0,E
Panic=8,6,6
";

pub const DIGESTED_LANGRULE_CONTROL: &str = concat!(
    "[ColorAdd]\nLANG0=7,8,9\nLANG1=30,31,32\n",
    "[AudioVisual]\nLaserTargetColor=6\nBerserkColor=9\n",
    "[Digest]\n1=5Z9CTq3TQS20/wfWQHiRlHIBMME=\n",
);

pub(crate) const TRST_ART_EXCERPT: &str = "\
[TRST]
Sequence=TerroristSequence
Crawls=no
FireUp=1
[TerroristSequence]
Ready=0,1,1
Guard=0,1,1
Prone=0,1,1
Walk=8,6,6
Down=8,2,6
Crawl=8,6,6
Up=8,2,6
Idle1=56,15,0,S
Idle2=71,15,0,E
Die1=86,15,0
Die2=101,15,0
Die3=0,1,1
Die4=0,1,1
Die5=0,1,1
Paradrop=179,1,0
Cheer=180,8,0,E
FireUp=164,6,6
FireProne=164,6,6
Deploy=164,15,0
Panic=8,6,6
";

pub(crate) const REQUIRE_RETAIL_INI_ENV: &str = "JIMAO_REQUIRE_RETAIL_INI";

pub(crate) const REQUIRE_RETAIL_ASSETS_ENV: &str = "JIMAO_REQUIRE_RETAIL_ASSETS";

fn required(value: Option<&OsStr>) -> bool {
    value.is_some_and(|value| !value.is_empty() && value != "0")
}

fn retail_ini_path(name: &str) -> PathBuf {
    crate::test_fixture::checkout_root().join("ini").join(name)
}

pub(crate) fn require_retail_ini() -> bool {
    required(std::env::var_os(REQUIRE_RETAIL_INI_ENV).as_deref())
}

pub(crate) fn retail_ini_bytes(name: &str) -> Option<Vec<u8>> {
    let path = retail_ini_path(name);
    match std::fs::read(&path) {
        Ok(bytes) => Some(bytes),
        Err(error) if require_retail_ini() => panic!(
            "cannot read {}: {error} ({REQUIRE_RETAIL_INI_ENV} is set)",
            path.display()
        ),
        Err(error) => {
            eprintln!(
                "SKIPPED: {} is unavailable ({error}); run `cargo run --bin extract-ini` \
                 to extract the retail INIs",
                path.display()
            );
            None
        }
    }
}

pub(crate) fn retail_ini_text(name: &str) -> Option<String> {
    let bytes = retail_ini_bytes(name)?;
    Some(String::from_utf8(bytes).unwrap_or_else(|error| panic!("retail {name} is UTF-8: {error}")))
}

pub fn retail_ini(name: &str) -> Option<IniFile> {
    once_per_process(name.to_owned(), || {
        let bytes = retail_ini_bytes(name)?;
        Some(
            IniFile::from_bytes(&bytes)
                .unwrap_or_else(|error| panic!("retail {name} parses: {error}")),
        )
    })
}

pub fn retail_rules_and_art() -> Option<(IniFile, IniFile)> {
    Some((retail_ini("rulesmd.ini")?, retail_ini("artmd.ini")?))
}

pub fn retail_unlayered_rules() -> Option<crate::rules::ruleset::RuleSet> {
    once_per_process("rulesmd.ini over artmd.ini", || {
        let (ini, art) = retail_rules_and_art()?;
        Some(
            crate::rules::ruleset::RuleSet::from_ini_with_fixed_art_for_test(&ini, &art)
                .expect("retail rules"),
        )
    })
    .map(crate::rules::ruleset::RuleSet::with_fresh_serial)
}

pub fn art_registry(art: &IniFile) -> crate::rules::art_data::ArtRegistry {
    once_per_process(("art registry", art.content_hash()), || {
        Some(crate::rules::art_data::ArtRegistry::from_ini(art))
    })
    .expect("art registry")
}

pub fn retail_rulesmd_rules() -> Option<crate::rules::ruleset::RuleSet> {
    once_per_process("rulesmd.ini alone", || {
        Some(
            crate::rules::ruleset::RuleSet::from_ini(&retail_ini("rulesmd.ini")?)
                .expect("retail rulesmd.ini parses"),
        )
    })
    .map(crate::rules::ruleset::RuleSet::with_fresh_serial)
}

pub fn retail_unlayered_rules_with_art() -> Option<crate::rules::ruleset::RuleSet> {
    once_per_process("rulesmd.ini over artmd.ini, with art data", || {
        let mut rules = retail_unlayered_rules()?;
        let art = retail_ini("artmd.ini")?;
        rules.install_art_data(art_registry(&art));
        Some(rules)
    })
    .map(crate::rules::ruleset::RuleSet::with_fresh_serial)
}

fn open_retail_assets(
    root: Option<&OsStr>,
    required: bool,
) -> Result<Option<(PathBuf, AssetManager)>, String> {
    let Some(root) = root else {
        return if required {
            Err(format!(
                "RA2_DIR is unset ({REQUIRE_RETAIL_ASSETS_ENV} is set)"
            ))
        } else {
            Ok(None)
        };
    };
    let root = PathBuf::from(root);
    if root.as_os_str().is_empty() || !root.is_dir() {
        return Err(format!(
            "RA2_DIR is not a retail directory: {}",
            root.display()
        ));
    }
    let assets = AssetManager::new(&root, MediaArchiveMode::STOCK_DIGITAL)
        .map_err(|error| format!("load retail archive stack at {}: {error}", root.display()))?;
    Ok(Some((root, assets)))
}

pub fn retail_assets() -> Option<(PathBuf, AssetManager)> {
    let root = std::env::var_os("RA2_DIR");
    let required = required(std::env::var_os(REQUIRE_RETAIL_ASSETS_ENV).as_deref());
    let result = once_per_process(("retail install", root.clone(), required), || {
        let opened =
            open_retail_assets(root.as_deref(), required).unwrap_or_else(|error| panic!("{error}"));

        if cfg!(not(test)) && opened.is_some() {
            std::thread::spawn(retail_audio_index);
        }
        opened
    });
    if result.is_none() {
        eprintln!(
            "SKIPPED: archive fixture needs RA2_DIR; set {REQUIRE_RETAIL_ASSETS_ENV}=1 to require it"
        );
    }
    result
}

pub fn retail_audio_index() -> Option<&'static crate::assets::asset_manager::LoadedAudioIndex> {
    static INDEX: std::sync::OnceLock<Option<crate::assets::asset_manager::LoadedAudioIndex>> =
        std::sync::OnceLock::new();
    INDEX
        .get_or_init(|| {
            let (_, assets) = retail_assets()?;
            assets.load_audio_index().expect("retail audio index")
        })
        .as_ref()
}

pub fn retail_audio_definitions() -> Option<&'static crate::rules::audio_sources::AudioDefinitions>
{

    static DEFINITIONS: [std::sync::OnceLock<
        Option<crate::rules::audio_sources::AudioDefinitions>,
    >; 2] = [std::sync::OnceLock::new(), std::sync::OnceLock::new()];
    let ares_way = crate::rules::ares_switch::ares_way();
    DEFINITIONS[usize::from(ares_way)]
        .get_or_init(|| {
            let (_, assets) = retail_assets()?;
            Some(
                crate::rules::audio_sources::AudioDefinitions::select_for_game(
                    &assets,
                    None,
                    assets.ships_ares() || ares_way,
                ),
            )
        })
        .as_ref()
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn retail_scenario_assets() -> Option<(PathBuf, AssetManager)> {
    let root = std::env::var_os("RA2_DIR");
    let required = required(std::env::var_os(REQUIRE_RETAIL_ASSETS_ENV).as_deref());
    once_per_process(("after the Choose Map scan", root, required), || {
        let (root, mut assets) = retail_assets()?;
        assets
            .register_neutral_archives()
            .expect("register retail shell archives");
        crate::map::scenario_sources::list_skirmish_scenario_records_with_assets(
            &root,
            &mut assets,
            None,
        )
        .expect("register retail scenario archives");
        Some((root, assets))
    })
}

pub(crate) fn retail_archive_bytes(name: &str) -> Option<Vec<u8>> {
    let (_, assets) = retail_assets()?;
    let bytes = assets
        .get_ref(name)
        .unwrap_or_else(|| panic!("retail archives lack {name}"));
    Some(bytes.to_vec())
}

#[derive(Clone)]
pub struct RetailBattleRules {
    pub(crate) authored_rules: std::sync::Arc<IniFile>,
    pub fixed_art: std::sync::Arc<IniFile>,
    pub processed_rules: std::sync::Arc<IniFile>,
    pub rules: crate::rules::ruleset::RuleSet,
}

impl RetailBattleRules {

    pub(crate) fn with_fresh_serial(self) -> Self {
        Self {
            rules: self.rules.with_fresh_serial(),
            ..self
        }
    }
}

pub fn retail_rules_owner(
    assets: &AssetManager,
) -> crate::rules::process_owner::NativeRulesProcessOwner {
    use crate::rules::retail_sources::RetailRulesSources;

    let entries: Vec<_> = [
        "rulesmd.ini",
        "langrule.ini",
        "artmd.ini",
        "soundmd.ini",
        "evamd.ini",
    ]
    .into_iter()
    .map(|name| {
        if name == "langrule.ini" && !assets.mod_selected() {
            return None;
        }
        assets.resolve_ref(name).map(|entry| {
            (
                entry.source_archive.to_owned(),
                entry.entry_id,
                entry.bytes.len(),
            )
        })
    })
    .collect();
    let (sources, sounds, eva) = once_per_process(entries, || {

        let ships_ares = assets.ships_ares() || crate::rules::ares_switch::ares_way();
        let audio_definitions = crate::rules::audio_sources::AudioDefinitions::select_for_game(
            assets, None, ships_ares,
        );
        let sources = RetailRulesSources::select_for_game(assets, ships_ares)
            .expect("select active-YR startup sources");
        for (name, selected) in [
            (
                "langrule.ini",
                sources.langrule.as_ref().map(|source| &source.source),
            ),
            ("soundmd.ini", audio_definitions.sound_source()),
            ("evamd.ini", audio_definitions.eva_source()),
        ] {
            if name == "langrule.ini" && !assets.mod_selected() {
                continue;
            }
            assert!(
                selected.is_some() || assets.resolve_ref(name).is_none(),
                "present optional retail source {name} must parse"
            );
        }
        eprintln!(
            "retail root {:?}; fixed ART {:?}",
            sources.rulesmd.source, sources.artmd.source
        );
        Some((
            sources,
            std::sync::Arc::clone(audio_definitions.sounds()),
            std::sync::Arc::clone(audio_definitions.eva()),
        ))
    })
    .expect("selected retail startup sources");

    sources.into_owner(sounds, eva).expect("cold startup")
}

#[cfg(any(test, feature = "test-support"))]
pub fn retail_battle_rules() -> Option<RetailBattleRules> {
    retail_battle_rules_for_map("Hills.mmx")
}

#[cfg(any(test, feature = "test-support"))]
pub fn retail_battle_rules_for_map(map_name: &str) -> Option<RetailBattleRules> {
    retail_mode_rules_for_map(1, map_name)
}

#[cfg(any(test, feature = "test-support"))]
pub fn retail_battle_rules_for_map_with_patch(
    map_name: &str,
    patch: &IniFile,
) -> Option<RetailBattleRules> {
    retail_mode_rules_for_map_impl(1, map_name, Some(patch))
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn retail_battle_rules_with_map_patch(patch: &IniFile) -> Option<RetailBattleRules> {
    retail_mode_rules_for_map_impl(1, "Hills.mmx", Some(patch))
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn retail_mode_rules_for_map(mode_id: i32, map_name: &str) -> Option<RetailBattleRules> {
    retail_mode_rules_for_map_impl(mode_id, map_name, None)
}

#[cfg(any(test, feature = "test-support"))]
fn retail_mode_rules_for_map_impl(
    mode_id: i32,
    map_name: &str,
    patch: Option<&IniFile>,
) -> Option<RetailBattleRules> {

    if let Some(patch) = patch {
        return load_retail_mode_rules_for_map(mode_id, map_name, Some(patch));
    }
    once_per_process((mode_id, map_name.to_owned()), || {
        load_retail_mode_rules_for_map(mode_id, map_name, None)
    })
    .map(RetailBattleRules::with_fresh_serial)
}

#[cfg(any(test, feature = "test-support"))]
fn load_retail_mode_rules_for_map(
    mode_id: i32,
    map_name: &str,
    patch: Option<&IniFile>,
) -> Option<RetailBattleRules> {
    use crate::rules::retail_sources::select_ini;

    let (owner, scenario) = std::thread::scope(|scope| {
        let scenario = scope.spawn(retail_scenario_assets);
        let owner = retail_assets().map(|(_, assets)| retail_rules_owner(&assets));
        let scenario = scenario.join();
        (
            owner,
            scenario.unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
        )
    });
    let mut owner = owner?;
    let authored_rules = owner.selected_rules_root().clone();
    let (root, mut assets) = scenario?;
    let modes = crate::skirmish_modes::skirmish_modes_from_assets(&assets)
        .expect("load retail mode roster");
    let mode = crate::skirmish_modes::mode_by_id(&modes, mode_id).expect("stock skirmish mode");
    let mut map =
        crate::map::source::load_map_by_name_or_path_with_assets(&root, map_name, &assets)
            .expect("load requested retail Battle fixture");
    if let Some(patch) = patch {
        map.map.ini.merge(patch);
    }
    crate::map::theater::load_theater(&mut assets, &map.map.header.theater)
        .expect("load fixture theater before mode selection");
    let mode = select_ini(&assets, &mode.override_file).expect("select Battle override");
    eprintln!("retail mode {:?}; map {:?}", mode.source, map.source);
    let (mut rules, processed_rules, fixed_art, _) = owner
        .load_scenario(
            crate::rules::process_owner::NativeScenarioRulesPrefix::NonCampaign(Some(&mode.ini)),
            &map.map.ini,
        )
        .expect("process noncampaign retail Battle Rules")
        .into_parts();
    let art = art_registry(&fixed_art);
    rules.install_art_data(art);
    Some(RetailBattleRules {
        authored_rules: std::sync::Arc::new(authored_rules),
        fixed_art: std::sync::Arc::new(fixed_art),
        processed_rules: std::sync::Arc::new(processed_rules),
        rules,
    })
}

#[cfg(any(test, feature = "test-support"))]
#[test]
fn archive_gate_requires_only_explicit_inputs_without_environment_mutation() {
    assert!(open_retail_assets(None, false).unwrap().is_none());
    assert!(open_retail_assets(None, true).is_err());
    for mandatory in [false, true] {
        assert!(open_retail_assets(Some(OsStr::new("")), mandatory).is_err());
        let directory = crate::map::source::test_support::TestDirectory::new("retail-gate");
        assert!(open_retail_assets(Some(directory.path().as_os_str()), mandatory).is_err());
        assert!(
            open_retail_assets(Some(directory.path().join("absent").as_os_str()), mandatory)
                .is_err()
        );
        directory.write("ra2md.mix", b"malformed required archive");
        assert!(open_retail_assets(Some(directory.path().as_os_str()), mandatory).is_err());
    }
}

#[test]
fn retail_requirement_values_preserve_extracted_ini_policy() {
    for value in [None, Some(OsStr::new("")), Some(OsStr::new("0"))] {
        assert!(!required(value));
    }
    for value in ["1", "true", "required"] {
        assert!(required(Some(OsStr::new(value))));
    }
}
