use std::path::{Path, PathBuf};

use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};
use crate::util::archive_names::ArchiveNames;
use crate::util::ares_launch::AresSetting;
use crate::util::config::GameConfig;
use crate::util::ini_roots::IniRootConfig;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootSource {
    Flag,
    Env,
    Config,
}

pub fn resolve_ra2_dir(explicit: Option<&Path>) -> Result<(PathBuf, RootSource), String> {
    if let Some(dir) = explicit {
        return check(dir.to_path_buf(), RootSource::Flag);
    }
    if let Ok(env_dir) = std::env::var("RA2_DIR")
        && !env_dir.trim().is_empty()
    {
        return check(PathBuf::from(env_dir), RootSource::Env);
    }
    match GameConfig::load() {
        Ok(config) => check(config.paths.ra2_dir, RootSource::Config),
        Err(err) => Err(format!(
            "no retail directory: --ra2-dir not given, RA2_DIR unset, and config.toml \
             could not be read ({err})"
        )),
    }
}

fn check(dir: PathBuf, source: RootSource) -> Result<(PathBuf, RootSource), String> {
    if !dir.is_dir() {
        return Err(format!(
            "retail directory does not exist: {} (from {source:?})",
            dir.display()
        ));
    }
    Ok((dir, source))
}

pub fn open_manager(
    ra2_dir: &Path,
    all_mixes: bool,
    ares: AresSetting,
    archives: &ArchiveNames,
) -> Result<AssetManager, String> {
    let mut manager = AssetManager::with_mod_and_ares(
        ra2_dir,
        None,
        MediaArchiveMode::STOCK_DIGITAL,
        ares,
        archives,
    )
    .map_err(|err| {
        format!(
            "could not mount archives under {}: {err}",
            ra2_dir.display()
        )
    })?;

    if all_mixes {
        manager
            .load_all_disk_mixes()
            .map_err(|err| format!("--all-mixes failed: {err}"))?;
    }

    Ok(manager)
}

fn resolve_ini_config(
    explicit: Option<&IniRootConfig>,
    load: impl FnOnce() -> anyhow::Result<GameConfig>,
) -> Result<IniRootConfig, String> {
    let config = match explicit {
        Some(config) => config.clone(),
        None => {
            load()
                .map_err(|error| format!("INI configuration: {error:#}"))?
                .ini
        }
    };
    config.validate()?;
    Ok(config)
}

pub fn open_ini_manager(
    root: &Path,
    all_mixes: bool,
    explicit: Option<&IniRootConfig>,
    ares: AresSetting,
) -> Result<AssetManager, String> {
    let config = resolve_ini_config(explicit, GameConfig::load)?;
    open_manager(root, all_mixes, ares, &ArchiveNames::default())?
        .with_ini_roots(&config)
        .map_err(|error| error.to_string())
}

pub fn open_mod_manager(
    root: &Path,
    mod_dir: &Path,
    all_mixes: bool,
    explicit: Option<&IniRootConfig>,
    ares: AresSetting,
) -> Result<AssetManager, String> {
    open_mod_manager_with_config_loader(root, mod_dir, all_mixes, explicit, ares, GameConfig::load)
}

fn open_mod_manager_with_config_loader(
    root: &Path,
    mod_dir: &Path,
    all_mixes: bool,
    explicit: Option<&IniRootConfig>,
    ares: AresSetting,
    load: impl FnOnce() -> anyhow::Result<GameConfig>,
) -> Result<AssetManager, String> {
    let base = resolve_ini_config(explicit, load)?;
    let folder = crate::util::mod_package::ModFolder::open(mod_dir, None)
        .map_err(|error| format!("could not load mod {}: {error}", mod_dir.display()))?;
    let definition = crate::util::mod_definition::ModDefinition::read(&folder)?;
    let resources = crate::assets::asset_manager::mod_resources(&folder, &definition, &base)?;
    let mut manager = AssetManager::with_mod_and_ares(
        root,
        Some(&folder),
        MediaArchiveMode::STOCK_DIGITAL,
        resources.effective_ares(ares)?,
        &resources.archives,
    )
    .and_then(|assets| assets.with_resource_config(&resources))
    .map_err(|error| format!("could not load mod {}: {error}", mod_dir.display()))?;
    if all_mixes {
        manager
            .load_all_disk_mixes()
            .map_err(|error| error.to_string())?;
    }
    Ok(manager)
}

pub fn open_ini_probe_manager(ra2_dir: &Path, all_mixes: bool) -> Result<AssetManager, String> {
    let mut manager = AssetManager::from_ini_probe_root(ra2_dir).map_err(|err| err.to_string())?;
    if all_mixes {
        manager
            .load_all_disk_mixes()
            .map_err(|err| err.to_string())?;
    }
    Ok(manager)
}

#[cfg(all(test, tests_asset_tools))]
mod tests {
    use super::*;
    use crate::asset_tools::verb_ini::{IniOptions, IniQuery};
    use crate::assets::asset_manager::test_support::audio_test_install;
    use crate::map::source::test_support::TestDirectory;

    #[test]
    fn an_extracted_client_folder_supplies_skirmish_maps_and_mode_code() {
        let install = audio_test_install("asset-client-catalog");
        let mod_dir = TestDirectory::new("extracted-client");
        for dir in ["Resources", "INI/Map Code", "Maps/Standard"] {
            std::fs::create_dir_all(mod_dir.path().join(dir)).unwrap();
        }
        for (file, data) in [
            (
                "Resources/ClientDefinitions.ini",
                "[Settings]\nMPMapsPath=INI\\maps.ini\n",
            ),
            (
                "INI/maps.ini",
                "[GameModes]\n0=Standard\n1=ClientOnly\n[Standard]\nCustomIniPath=INI\\Standard.ini\n\
                 [MultiMaps]\n0=Maps\\Standard\\other\n1=Maps\\Standard\\delta\n\
                 [Maps\\Standard\\other]\nGameModes=ClientOnly\n\
                 [Maps\\Standard\\delta]\nDescription=(2) River Delta\nGameModes=Standard\nMaxPlayers=2\n",
            ),
            ("INI/Map Code/Standard.ini", "[General]\nTeamRetaliate=no\n"),
            (
                "Maps/Standard/delta.map",
                "[Map]\nSize=0,0,25,25\nLocalSize=1,4,23,18\nTheater=TEMPERATE\n\
                 [Waypoints]\n0=10005\n1=20015\n2=15007\n",
            ),
            ("Maps/Standard/other.map", "[Waypoints]\n0=10005\n1=20015\n"),
            (
                "MPModesMD.ini",
                "[Battle]\n1=GUI:Battle,STT:ModeBattle,MPBattleMD.ini,standard,true\n\
                 [FreeForAll]\n2=GUI:FreeForAll,STT:ModeFreeForAll,MPFreeForAllMD.ini,freeforall,true\n",
            ),
            ("Ares.dll", ""),
            ("Ares.dll.inj", ""),
        ] {
            mod_dir.write(file, data.as_bytes());
        }
        let mut assets = open_mod_manager(
            install.path(),
            mod_dir.path(),
            false,
            Some(&IniRootConfig::default()),
            AresSetting::Auto,
        )
        .unwrap();
        let modes = crate::skirmish_modes::skirmish_modes_from_assets(&assets).unwrap();
        let records = crate::map::scenario_sources::list_skirmish_scenario_records_with_assets(
            install.path(),
            &mut assets,
            None,
        )
        .unwrap();

        assert_eq!(assets.ares_setting(), AresSetting::On);
        assert_eq!(modes.len(), 1);
        let [map] = records.as_slice() else {
            panic!("expected the single catalog map, got {}", records.len());
        };
        assert_eq!(map.file_name, "Maps/Standard/delta.map");
        assert_eq!(map.display_name, "(2) River Delta");
        assert_eq!(map.player_capacity, 2);
        assert!(crate::map::skirmish_scenarios::record_matches_mode(
            map, &modes[0]
        ));
        let mut mode = crate::skirmish_launch::SkirmishLaunchMode::from_game_mode(&modes[0]);
        mode.map_filter.clear();
        let code =
            crate::app::mod_additions::MapAdditions::client_mode(&assets, &map.file_name, &mode)
                .unwrap()
                .unwrap();
        assert!(
            !code.files()[0]
                .section_or_empty("General")
                .read_bool("TeamRetaliate", true)
        );
        mode.map_filter = "clientonly".to_string();
        assert!(
            crate::app::mod_additions::MapAdditions::client_mode(&assets, &map.file_name, &mode)
                .is_err()
        );
    }

    #[test]
    fn metadata_only_mod_keeps_the_host_ini_configuration() {
        let install = audio_test_install("asset-mod-host-roots");
        let files: [(&str, &[u8]); 4] = [
            ("rules-alt.ini", b"[General]\nBuildSpeed=.7\n"),
            ("art-alt.ini", b"[TEST]\nVoxel=yes\n"),
            ("ai-alt.ini", b"[Marker]\nValue=custom\n"),
            ("artmd.ini", b"[TEST]\nVoxel=no\n"),
        ];
        for (name, body) in files {
            std::fs::write(install.path().join(name), body).unwrap();
        }
        let mod_dir = TestDirectory::new("asset-metadata-only-mod");
        mod_dir.write("mod.ini", b"[Mod]\nName=Metadata only\n");
        let host = TestDirectory::new("asset-host-config");
        host.write(
            "config.toml",
            format!(
                "[paths]\nra2_dir='{}'\nsettings_dir='{}'\n[ini]\n\
                 profile='custom'\nrules='rules-alt.ini'\nart='art-alt.ini'\nai='ai-alt.ini'\n",
                install.path().display(),
                host.path().join("settings").display()
            )
            .as_bytes(),
        );
        let mut manager = open_mod_manager_with_config_loader(
            install.path(),
            mod_dir.path(),
            false,
            None,
            AresSetting::Auto,
            || GameConfig::load_from(host.path(), &host.path().join("asset")),
        )
        .unwrap();
        let report = crate::asset_tools::verb_ini::run(
            &mut manager,
            install.path(),
            IniQuery::Accessor {
                section: "TEST",
                key: "Voxel",
            },
            &IniOptions {
                domain: Some("art".into()),
                reader: Some("bool".into()),
                default: Some("false".into()),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(report["ini_roots"]["art"], "art-alt.ini");
        assert_eq!(report["accessor_result"], true);
    }
}
