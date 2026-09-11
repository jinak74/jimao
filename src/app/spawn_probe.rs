use std::path::Path;

use anyhow::{Context, Result};
use serde::Serialize;

use crate::app::frontend::cncnet_spawn::{max_spawn_color_index, max_spawn_country_index};
use crate::app::process_assets::ProcessAssets;
use crate::app::rules_parts::RulesParts;
use crate::app::shell_network_setup::agreement;
use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};
use crate::assets::csf_file::CsfFile;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ProbeGameMode {
    pub id: i32,
    pub rules_digest: String,

    pub rules_parts: RulesParts,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ProbeReport {

    pub version: String,
    pub build_identity: BuildIdentity,

    pub rules_digest: String,

    pub rules_parts: RulesParts,

    pub game_modes: Vec<ProbeGameMode>,
    pub map: Option<ProbeMap>,

    pub countries: Vec<ProbeCountry>,

    pub colors: Vec<IndexedName>,

    pub max_start_waypoints: Option<i32>,

    pub campaigns: Vec<ProbeCampaign>,

    pub generate_map: bool,

    pub max_offline_houses: u8,

    pub shared_starts: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ProbeCampaign {
    pub id: String,

    pub scenario: String,

    pub name: String,

    pub description: String,

    pub debug_only: bool,

    pub missions: Vec<ProbeMission>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ProbeMission {
    pub scenario: String,

    pub name: String,
}

const MAX_CAMPAIGN_MISSIONS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct BuildIdentity {
    pub package_version: String,

    pub network_build: String,

    pub phobos: bool,
    pub npatch: bool,
    pub jimx: bool,

    pub target: &'static str,

    pub commit: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct VersionReport {
    pub version: String,
    pub build_identity: BuildIdentity,
}

pub(crate) fn version_report() -> VersionReport {
    VersionReport {
        version: agreement::version(),
        build_identity: build_identity(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ProbeMap {

    pub file: String,
    pub byte_length: usize,

    pub source_sha256: String,

    pub effective_digest: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct IndexedName {
    pub index: u32,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct ProbeCountry {

    pub index: u32,

    pub name: String,

    pub label: String,

    pub side: Option<u8>,

    pub selectable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SpawnMapIdentity {
    pub map: ProbeMap,
    pub start_waypoints: i32,
}

pub(crate) fn spawn_map_identity(
    root: &Path,
    path: &str,
    assets: &AssetManager,
) -> Result<SpawnMapIdentity> {
    let loaded = crate::map::source::load_network_map_ini(root, path, assets)
        .with_context(|| format!("cannot load map {path}"))?;
    let (byte_length, source_sha256) = loaded
        .source
        .physical_identity()
        .context("map has no physical source")?;
    let file = Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .context("map has no file name")?
        .to_owned();
    Ok(SpawnMapIdentity {
        map: ProbeMap {
            file,
            byte_length,
            source_sha256: source_sha256.to_owned(),
            effective_digest: crate::map::source::effective_network_map_digest(
                &loaded.ini,
                false,
                false,
            ),
        },
        start_waypoints: crate::map::waypoints::skirmish_player_capacity(&loaded.ini),
    })
}

pub(crate) fn build_identity() -> BuildIdentity {
    BuildIdentity {
        package_version: env!("CARGO_PKG_VERSION").to_owned(),
        network_build: env!("JIMAO_NETWORK_BUILD").to_owned(),
        phobos: crate::rules::PHOBOS_ENABLED,

        npatch: true,
        jimx: crate::rules::JIMX_ENABLED,
        target: if cfg!(all(target_arch = "wasm32", target_os = "unknown")) {
            "wasm32"
        } else {
            std::env::consts::OS
        },
        commit: Some(env!("JIMAO_BUILD_COMMIT"))
            .filter(|commit| !commit.is_empty())
            .map(str::to_owned),
    }
}

pub(crate) fn load_process_sources(
    config: &crate::util::config::GameConfig,
    personal_rules: crate::rules::personal_rules::PersonalRules,
    media_archive_mode: MediaArchiveMode,
    active_mod: Option<crate::app::mods::ActiveMod>,
    ares_setting: crate::util::ares_launch::AresSetting,
    kratos_setting: crate::util::kratos_launch::KratosSetting,
    load_audio_index: bool,
) -> Result<(
    ProcessAssets,
    Option<crate::rules::ruleset::RuleSet>,
    Option<crate::rules::ini_parser::IniFile>,
)> {
    let (resources, ares_setting, kratos_setting) = crate::app::mods::resources_for(
        active_mod.as_ref(),
        &config.ini,
        media_archive_mode,
        ares_setting,
        kratos_setting,
    )
    .map_err(anyhow::Error::msg)?;

    let npatch_setting = existing_profile(config.paths.settings_dir()).npatch;
    let mut assets = AssetManager::with_mod_and_ares(
        &config.paths.ra2_dir,
        resources.mod_folder.as_deref(),
        media_archive_mode,
        ares_setting,
        &resources.archives,
    )
    .and_then(|assets| assets.with_resource_config(&resources))
    .context("could not load the game archives")?;
    assets.set_kratos_setting(kratos_setting);
    assets.set_npatch_setting(npatch_setting);
    let mut process = ProcessAssets::new(media_archive_mode, load_audio_index)
        .with_resources(resources)
        .with_mod_name(active_mod.map(|active| active.folder))
        .with_personal_rules(personal_rules)
        .with_ares_setting(ares_setting)
        .with_kratos_setting(kratos_setting)
        .with_npatch_setting(npatch_setting);

    let (startup_rules, projection) = {
        let _ares_way = crate::rules::ares_switch::read_ares_way(assets.ships_ares());
        process.initialize_sources_if_needed(&assets)
    }
    .map_err(anyhow::Error::msg)
    .context("could not load the retail rules")?;

    let _ = assets.register_neutral_archives();
    process.return_from_loading(assets);
    Ok((process, startup_rules, projection))
}

pub(crate) fn probe(
    config: &crate::util::config::GameConfig,
    personal_rules: crate::rules::personal_rules::PersonalRules,
    media_archive_mode: MediaArchiveMode,
    map: Option<&str>,
    active_mod: Option<crate::app::mods::ActiveMod>,
    ares_setting: crate::util::ares_launch::AresSetting,
    kratos_setting: crate::util::kratos_launch::KratosSetting,
) -> Result<ProbeReport> {
    let root = &config.paths.ra2_dir;
    let (mut process, mut startup_rules, projection) = load_process_sources(
        config,
        personal_rules,
        media_archive_mode,
        active_mod,
        ares_setting,
        kratos_setting,
        true,
    )?;
    let assets = process.manager().context("retail sources missing")?;
    assets.open_for_play();
    let modes = match crate::skirmish_modes::skirmish_modes_from_assets(assets) {
        Ok(modes) => modes,
        Err(error) if assets.client_install().is_some() => {
            log::warn!("No Skirmish modes for this campaign probe: {error}");
            Vec::new()
        }
        Err(error) => return Err(error.into()),
    };
    let default_mode = match crate::skirmish_modes::default_skirmish_mode(&modes) {
        Some(mode) => mode.override_file.as_str(),
        None if assets.client_install().is_some() => "",
        None => anyhow::bail!("the selected mode catalog has no Skirmish game mode"),
    };

    let files: Vec<&str> = std::iter::once(default_mode)
        .chain(modes.iter().map(|mode| mode.override_file.as_str()))
        .collect();
    let digests = files
        .iter()
        .map(|file| process.multiplayer_rules_digest(file))
        .collect::<Result<Vec<_>, _>>()
        .and_then(|digests| Ok((digests, process.multiplayer_rules_parts(&files)?)))
        .map_err(anyhow::Error::msg)
        .context("could not digest the multiplayer rules")?;
    let mut digests = digests.0.into_iter().zip(digests.1);
    let (rules_digest, rules_parts) = digests.next().context("no default mode")?;
    let game_modes = modes
        .iter()
        .zip(digests)
        .map(|(mode, (rules_digest, rules_parts))| ProbeGameMode {
            id: mode.id,
            rules_digest,
            rules_parts,
        })
        .collect();

    process.read_multiplayer_country(&crate::rules::ini_parser::IniFile::empty(), -1);
    process.refresh_multiplayer_country_bodies();

    if let Some(rules) = startup_rules.as_mut() {
        process.project_multiplayer_countries(rules);
    }
    let csf =
        crate::app::loading::init::load_csf(process.manager().context("retail sources missing")?)?;
    let countries = country_catalog(
        process.multiplayer_countries().map(|(id, _)| id),
        startup_rules.as_ref(),
        &csf,
        process.reads_ares_way(),
    );
    let schemes = probe_color_schemes(startup_rules.as_ref(), projection.as_ref());
    let color_mode = startup_rules
        .as_ref()
        .map(crate::rules::ruleset::RuleSet::skirmish_colors)
        .unwrap_or_default();
    let colors = color_names(&schemes, color_mode);
    let map = map
        .map(|path| {
            spawn_map_identity(
                root,
                path,
                process.manager().context("retail sources missing")?,
            )
        })
        .transpose()?;
    process.refresh_campaigns_if_available();

    let sides: Vec<String> = startup_rules
        .as_ref()
        .map(|rules| {
            (0..=u8::MAX)
                .map_while(|index| rules.side_name(crate::rules::ruleset::SideIdx(index)))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let campaigns = campaign_catalog(root, &process, &sides, &csf)?;
    Ok(ProbeReport {
        version: agreement::version(),
        build_identity: build_identity(),
        rules_digest,
        rules_parts,
        game_modes,
        max_start_waypoints: map.as_ref().map(|map| map.start_waypoints),
        map: map.map(|map| map.map),
        countries,
        colors,
        campaigns,
        generate_map: true,
        max_offline_houses: crate::skirmish_launch::SKIRMISH_MAX_SLOT_COUNT as u8,
        shared_starts: true,
    })
}

fn country_catalog<'a>(
    countries: impl Iterator<Item = &'a str>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    csf: &CsfFile,
    ares: bool,
) -> Vec<ProbeCountry> {
    use crate::ui::skirmish_shell::{SkirmishComboItem, SkirmishCountryChoice};
    let offered: Vec<u16> = rules
        .map(crate::ui::skirmish_shell::country_choices)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|item| match item {
            SkirmishComboItem::Country(SkirmishCountryChoice::Country(country)) => {
                Some(country.raw_index())
            }
            _ => None,
        })
        .collect();
    let max_country = max_spawn_country_index(ares);
    countries
        .enumerate()
        .take_while(|(index, _)| *index <= max_country as usize)
        .map(|(index, id)| ProbeCountry {
            index: index as u32,
            name: id.to_owned(),
            label: rules
                .and_then(|rules| rules.country_display_name_sources(id).0)
                .and_then(|key| csf.get(key))
                .unwrap_or_default()
                .to_owned(),
            side: rules
                .and_then(|rules| rules.country_side_index(id))
                .map(|side| side.0),
            selectable: offered.contains(&(index as u16)),
        })
        .collect()
}

fn campaign_catalog(
    root: &Path,
    process: &ProcessAssets,
    sides: &[String],
    csf: &CsfFile,
) -> Result<Vec<ProbeCampaign>> {

    if let Some(rows) = process.client_campaigns() {
        return Ok(rows
            .iter()
            .filter(|row| row.enabled)
            .map(|row| {
                let title = csf
                    .get(&row.description)
                    .unwrap_or(&row.description)
                    .to_owned();
                ProbeCampaign {
                    id: row.id.clone(),
                    scenario: row.scenario.clone(),
                    description: title.clone(),
                    name: title.clone(),
                    debug_only: false,
                    missions: vec![ProbeMission {
                        scenario: row.scenario.clone(),
                        name: title,
                    }],
                }
            })
            .collect());
    }
    let Some(registry) = process.campaigns() else {
        return Ok(Vec::new());
    };
    let assets = process.manager().context("retail sources missing")?;
    let select = |name| crate::rules::retail_sources::select_ini(assets, name).ok();
    let roots = assets.ini_roots();
    let battles = select(roots.battle());
    let missions = select(roots.mission());
    let mapsel = select(roots.mapsel());
    Ok(registry
        .iter()
        .map(|campaign| {
            let section = battles.as_ref().and_then(|b| b.ini.section(campaign.id()));
            let description = section
                .map(|s| s.read_string("Description", "", 128))
                .unwrap_or_default();
            let mission_name = |scenario: &str| {
                missions.as_ref().map_or_else(String::new, |missions| {
                    let mut names =
                        crate::rules::campaign_loading::CampaignScenarioNames::default();
                    names.apply_ini(&missions.ini, scenario, csf);
                    String::from_utf16_lossy(names.name_units())
                })
            };
            let chain = mission_chain(
                root,
                assets,
                mapsel.as_ref().map(|m| &m.ini),
                sides,
                campaign.scenario(),
            )
            .into_iter()
            .map(|scenario| ProbeMission {
                name: mission_name(&scenario),
                scenario,
            })
            .collect();
            ProbeCampaign {
                id: campaign.id().to_owned(),
                scenario: campaign.scenario().to_owned(),
                name: mission_name(campaign.scenario()),
                missions: chain,
                description: csf
                    .get(&description)
                    .map_or(description.clone(), str::to_owned),
                debug_only: section.is_some_and(|s| s.read_bool("DebugOnly", false)),
            }
        })
        .collect())
}

fn mission_chain(
    root: &Path,
    assets: &AssetManager,
    mapsel: Option<&crate::rules::ini_parser::IniFile>,
    sides: &[String],
    first: &str,
) -> Vec<String> {
    use crate::app::campaign_victory::{MapSelectPick, map_select, map_select_stage_of};
    let side = mapsel.and_then(|mapsel| {
        sides
            .iter()
            .find(|side| map_select_stage_of(mapsel, side, first).is_some())
    });
    let mut stage = side
        .and_then(|side| mapsel.and_then(|mapsel| map_select_stage_of(mapsel, side, first)))
        .unwrap_or(0);
    // Campaign chains stop at MAX_CAMPAIGN_MISSIONS; reserve that ceiling once.
    let mut chain = Vec::with_capacity(MAX_CAMPAIGN_MISSIONS);
    let mut current = first.to_ascii_uppercase();

    while chain.len() < MAX_CAMPAIGN_MISSIONS
        && !chain.contains(&current)
        && crate::map::source::is_logical_name(&current)
    {
        chain.push(current.clone());
        let Ok(map) =
            crate::map::source::load_map_ini_by_name_or_path_with_assets(root, &current, assets)
        else {
            break;
        };
        let basic = crate::map::basic::parse_basic_section(&map.ini);
        if basic.one_time_only.unwrap_or(false) || basic.end_of_game.unwrap_or(false) {
            break;
        }
        let skip = basic.skip_map_select.unwrap_or(false);
        let next = basic.next_scenario.unwrap_or_default();
        match map_select(
            mapsel,
            side.map(String::as_str),
            &current,
            skip.then_some((stage, next.as_str())),
        ) {
            MapSelectPick::Next {
                scenario,
                stage: picked,
            } if !scenario.is_empty() => {
                stage = picked;
                current = scenario.to_ascii_uppercase();
            }
            _ => break,
        }
    }
    chain
}

fn probe_color_schemes(
    rules: Option<&crate::rules::ruleset::RuleSet>,
    projection: Option<&crate::rules::ini_parser::IniFile>,
) -> Vec<crate::rules::color_scheme::ColorSchemeEntry> {
    match rules {
        Some(rules) => rules.color_schemes.clone(),
        None => projection
            .map(crate::rules::color_scheme::parse_color_schemes)
            .unwrap_or_default(),
    }
}

fn color_names(
    schemes: &[crate::rules::color_scheme::ColorSchemeEntry],
    mode: crate::rules::skirmish_colors::SkirmishColorMode,
) -> Vec<IndexedName> {
    let priorities: Vec<i32> = if mode.unlimited() {
        (0..=(schemes.len() as i32 - 1).min(max_spawn_color_index())).collect()
    } else {
        mode.lobby_priorities().map(i32::from).collect()
    };
    priorities
        .into_iter()
        .filter_map(|priority| {
            let entry = mode.entry_for_priority(priority);
            schemes.get(entry).map(|scheme| IndexedName {
                index: priority as u32,
                name: scheme.name.clone(),
            })
        })
        .collect()
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub(crate) fn run_desktop(
    ra2_dir: Option<&Path>,
    map: Option<&Path>,
    mod_switch: Option<&crate::app::mods::ModSwitch>,
    ares: Option<crate::util::ares_launch::AresSetting>,
) -> Result<ProbeReport> {
    let config = crate::util::config::GameConfig::load()?;
    let mut config = match ra2_dir {
        Some(directory) => config.with_retail_directory(
            directory
                .canonicalize()
                .with_context(|| format!("retail directory {}", directory.display()))?,
        )?,
        None => config,
    };

    let profile = existing_profile(config.paths.settings_dir());
    config.use_ra2_mode(profile.ra2_mode);
    let personal_rules = existing_personal_rules(&profile);
    let ares = ares.unwrap_or(profile.ares);
    let map = map
        .map(|path| {
            ensure_file(path)?;
            std::path::absolute(path)?
                .to_str()
                .map(str::to_owned)
                .context("map path is not UTF-8")
        })
        .transpose()?;
    probe(
        &config,
        personal_rules,
        crate::app::frontend::startup_options::RetailStartupOptions::default().media_archive_mode,
        map.as_deref(),
        crate::app::mods::launch_mod(&config.paths, mod_switch).map_err(anyhow::Error::msg)?,
        ares,
        profile.kratos,
    )
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn ensure_file(path: &Path) -> Result<()> {
    anyhow::ensure!(
        crate::util::file_system::is_file(path),
        "map not found: {}",
        path.display()
    );
    Ok(())
}

pub(crate) fn existing_profile(
    settings_dir: &Path,
) -> crate::app::persistence::options_profile::RetailOptionsProfile {
    crate::app::persistence::options_profile::RetailOptionsLoad::from_settings(
        settings_dir,
        &Default::default(),
    )
    .retained_profile
}

pub(crate) fn existing_personal_rules(
    profile: &crate::app::persistence::options_profile::RetailOptionsProfile,
) -> crate::rules::personal_rules::PersonalRules {
    let mut rules = crate::rules::personal_rules::PersonalRules::default();
    rules.set_terrain_deformation(profile.terrain_deformation);
    rules.set_superweapon_limit(i32::from(profile.superweapon_limit));

    rules
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use crate::rules::color_scheme::ColorSchemeEntry;
    use crate::rules::skirmish_colors::SkirmishColorMode;

    fn schemes(count: usize) -> Vec<ColorSchemeEntry> {
        (0..count)
            .map(|index| ColorSchemeEntry {
                name: format!("C{index}"),
                hsv: [0; 3],
            })
            .collect()
    }

    fn agreed_ini_of(directory: &Path) -> crate::app::rules_parts::AgreedIni {
        let profile = existing_profile(directory);
        crate::app::rules_parts::agreed_ini(
            profile.ares,
            profile.kratos,
            profile.npatch,
            profile.ra2_mode,
            &existing_personal_rules(&profile),
        )
    }

    #[test]
    fn agreed_ini_values_read_back_as_the_settings_they_name() {
        use crate::map::source::test_support::TestDirectory;

        let host = TestDirectory::new("agreed-ini-host");
        let guest = TestDirectory::new("agreed-ini-guest");
        host.write(
            "JIM.INI",
            b"[JIM]\nAres=yes\nKratos=on\nNPatch=On\nTerrainDeformation=true\nSuperweaponLimit=7\n",
        );
        let ini = agreed_ini_of(host.path());
        assert_eq!(
            serde_json::to_string(&ini).unwrap(),
            r#"{"JIM":{"Ares":"On","Kratos":"On","NPatch":"On","RA2Mode":"no","SuperweaponLimit":"7","TerrainDeformation":"yes"}}"#
        );
        let written: String = ini["JIM"]
            .iter()
            .map(|(key, value)| format!("{key}={value}\n"))
            .collect();
        guest.write(
            "JIM.INI",
            format!("[JIM]\nFullScreen=yes\n{written}").as_bytes(),
        );
        assert_eq!(agreed_ini_of(guest.path()), ini);
    }

    #[test]
    fn a_campaign_name_that_is_no_map_name_is_no_mission() {
        let root = crate::map::source::test_support::TestDirectory::new("probe-mission-name");
        let assets = AssetManager::from_loose_root_for_test(root.path());
        for name in [r"\\host\share\A.MAP", "../A.MAP"] {
            let chain = mission_chain(root.path(), &assets, None, &[], name);
            assert!(chain.is_empty(), "{name}");
        }
    }

    #[test]
    fn vanilla_colors_are_the_eight_priorities_through_the_linked_color_table() {
        let colors = color_names(&schemes(20), SkirmishColorMode::VANILLA);
        let names: Vec<_> = colors.iter().map(|c| (c.index, c.name.as_str())).collect();

        assert_eq!(
            names,
            [
                (0, "C1"),
                (1, "C5"),
                (2, "C10"),
                (3, "C14"),
                (4, "C6"),
                (5, "C12"),
                (6, "C8"),
                (7, "C7")
            ]
        );
    }

    #[test]
    fn vanilla_colors_go_on_with_the_extra_lobby_colours_past_the_observers() {
        let colors = color_names(
            &schemes(40),
            SkirmishColorMode::with_extra_entries(&[30, 31]),
        );
        let extras: Vec<_> = colors
            .iter()
            .skip(8)
            .map(|c| (c.index, c.name.as_str()))
            .collect();
        assert_eq!(extras, [(9, "C30"), (10, "C31")]);
    }

    #[test]
    fn retail_probe_names_the_thirty_lobby_colours() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
            return;
        };
        let colors = color_names(
            &probe_color_schemes(Some(&rules), None),
            rules.skirmish_colors(),
        );
        let listed: Vec<u32> = colors.iter().map(|c| c.index).collect();
        assert_eq!(listed, (0..8).chain(9..=30).collect::<Vec<u32>>());
        assert_eq!(colors[8].name, "JimBurgundy");
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn retail_probe_offers_the_stock_countries_on_their_sides() {
        let Some((root, _)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let report = run_desktop(Some(&root), None, None, None).unwrap();

        assert!(report.generate_map);
        let stock = &report.countries[..10];
        assert!(
            stock
                .iter()
                .all(|country| country.selectable && !country.label.is_empty())
        );
        assert_eq!(
            stock.iter().map(|country| country.side).collect::<Vec<_>>(),
            [0, 0, 0, 0, 0, 1, 1, 1, 1, 2].map(Some)
        );
        assert_eq!(stock[9].name, "YuriCountry");
    }

    #[test]
    fn country_catalog_reads_label_side_and_menu_eligibility_from_the_rules() {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[Countries]\n0=Americans\n1=China\n2=Hidden\n\
                 [Sides]\nGDI=Americans,Hidden\nNod=China\n\
                 [Americans]\nMultiplay=yes\nUIName=Name:Americans\n\
                 [China]\nMultiplay=yes\nUIName=Name:China\n\
                 [Hidden]\nMultiplay=no\nUIName=Name:Hidden\n",
            ))
            .unwrap();
        let csf = crate::assets::csf_file::test_csf(&[("Name:China", "중국")]);
        let ids: Vec<&str> = (0..3)
            .map(|index| {
                rules
                    .country_name(crate::rules::ruleset::CountryIdx(index))
                    .unwrap()
            })
            .collect();
        let rows: Vec<_> = country_catalog(ids.into_iter(), Some(&rules), &csf, false)
            .into_iter()
            .map(|row| (row.index, row.name, row.label, row.side, row.selectable))
            .collect();
        assert_eq!(
            rows,
            [
                (0, "Americans".into(), String::new(), Some(0), true),
                (1, "China".into(), "중국".into(), Some(1), true),
                (2, "Hidden".into(), String::new(), Some(0), false),
            ]
        );
    }

    #[test]
    fn report_serializes_the_documented_shape() {
        let report = ProbeReport {
            version: "v".into(),
            build_identity: build_identity(),
            rules_digest: "r".into(),
            rules_parts: RulesParts::for_test(),
            game_modes: vec![ProbeGameMode {
                id: 1,
                rules_digest: "r".into(),
                rules_parts: RulesParts::for_test(),
            }],
            map: Some(ProbeMap {
                file: "spawnmap.ini".into(),
                byte_length: 3,
                source_sha256: "s".into(),
                effective_digest: "e".into(),
            }),
            countries: vec![ProbeCountry {
                index: 0,
                name: "Americans".into(),
                label: "America".into(),
                side: Some(0),
                selectable: true,
            }],
            colors: Vec::new(),
            max_start_waypoints: Some(4),
            campaigns: vec![ProbeCampaign {
                id: "ALL1".into(),
                scenario: "ALL01UMD.MAP".into(),
                name: "Allied 01".into(),
                description: "Allied campaign".into(),
                debug_only: false,
                missions: vec![ProbeMission {
                    scenario: "ALL01UMD.MAP".into(),
                    name: "Allied 01".into(),
                }],
            }],
            generate_map: true,
            max_offline_houses: 120,
            shared_starts: true,
        };
        let value = serde_json::to_value(&report).unwrap();
        let mut keys: Vec<_> = value.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(
            keys,
            [
                "build_identity",
                "campaigns",
                "colors",
                "countries",
                "game_modes",
                "generate_map",
                "map",
                "max_offline_houses",
                "max_start_waypoints",
                "rules_digest",
                "rules_parts",
                "shared_starts",
                "version"
            ]
        );
        assert_eq!(value["rules_parts"]["v"], 1);
        assert_eq!(value["game_modes"][0]["rules_parts"], value["rules_parts"]);
        let map: Vec<_> = value["map"].as_object().unwrap().keys().cloned().collect();
        assert_eq!(
            map,
            ["byte_length", "effective_digest", "file", "source_sha256"]
        );
        assert_eq!(
            value["countries"][0],
            serde_json::json!({"index":0,"name":"Americans","label":"America","side":0,
                "selectable":true})
        );
        assert_eq!(
            value["campaigns"][0],
            serde_json::json!({"id":"ALL1","scenario":"ALL01UMD.MAP","name":"Allied 01",
                "description":"Allied campaign","debug_only":false,
                "missions":[{"scenario":"ALL01UMD.MAP","name":"Allied 01"}]})
        );
        assert_eq!(
            value["build_identity"]["package_version"],
            env!("CARGO_PKG_VERSION")
        );
        assert!(value["version"].is_string());
        assert_eq!(value["generate_map"], true);
        assert_eq!(value["shared_starts"], true);
        let none = ProbeReport {
            map: None,
            max_start_waypoints: None,
            ..report
        };
        let value = serde_json::to_value(&none).unwrap();
        assert!(value["map"].is_null() && value["max_start_waypoints"].is_null());
    }

    #[test]
    fn version_report_is_the_probe_version_and_build_identity() {
        let value = serde_json::to_value(version_report()).unwrap();
        let mut keys: Vec<_> = value.as_object().unwrap().keys().cloned().collect();
        keys.sort();
        assert_eq!(keys, ["build_identity", "version"]);
        assert_eq!(value["version"], agreement::version());
        assert_eq!(
            value["build_identity"],
            serde_json::to_value(build_identity()).unwrap()
        );
        let mut identity: Vec<_> = value["build_identity"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        identity.sort();
        assert_eq!(
            identity,
            [
                "commit",
                "network_build",
                "npatch",
                "package_version",
                "phobos",
                "target",
                "jimx"
            ]
        );
    }

    #[test]
    fn version_is_the_package_version_and_network_build() {
        let identity = build_identity();
        assert_eq!(
            agreement::version(),
            format!("{}:{}", identity.package_version, identity.network_build)
        );
    }

    #[test]
    fn map_identity_is_the_physical_bytes_and_start_waypoints() {
        use crate::map::source::test_support::TestDirectory;
        let dir = TestDirectory::new("probe-map");
        let bytes = b"[Map]\nTheater=TEMPERATE\nSize=0,0,2,1\nLocalSize=0,0,2,1\n[Waypoints]\n0=1001\n1=1002\n2=1003\n[IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n";
        dir.write("spawnmap.ini", bytes);
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        let path = dir.path().join("spawnmap.ini");
        let identity = spawn_map_identity(dir.path(), path.to_str().unwrap(), &assets).unwrap();
        assert_eq!(identity.map.file, "spawnmap.ini");
        assert_eq!(identity.map.byte_length, bytes.len());
        assert_eq!(
            identity.map.source_sha256,
            crate::util::sha256::sha256_hex(bytes)
        );
        assert_eq!(identity.map.effective_digest.len(), 64);
        assert_eq!(identity.start_waypoints, 3);
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn campaign_probe_lists_the_authored_missions_without_a_multiplayer_catalog() {
        let Some((retail, _)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let root = crate::map::source::test_support::TestDirectory::new("probe-campaign-client");
        let folder = root.path().join("Mods/Story");
        std::fs::create_dir_all(folder.join("Resources")).unwrap();
        std::fs::create_dir_all(folder.join("INI")).unwrap();
        std::fs::write(
            folder.join("Resources/ClientDefinitions.ini"),
            "[Settings]\nMPMapsPath=INI/missing.ini\nBattleFSFileName=stories.ini\n",
        )
        .unwrap();
        std::fs::write(folder.join("INI/stories.ini"),
            "[Battles]\n1=NIGHT\n2=LOCKED\n[NIGHT]\nDescription=Night watch\nScenario=NIGHT.MAP\n[LOCKED]\nScenario=LATER.MAP\nEnabled=no\n").unwrap();
        root.write(
            "config.toml",
            format!(
                "[paths]\nra2_dir='{}'\nsettings_dir='{}'\nmod='Story'\n",
                retail.display(),
                root.path().display()
            )
            .as_bytes(),
        );
        let config =
            crate::util::config::GameConfig::load_from(root.path(), &root.path().join("jimao"))
                .unwrap();
        let report = probe(
            &config,
            Default::default(),
            MediaArchiveMode::STOCK_DIGITAL,
            None,
            crate::app::mods::launch_mod(&config.paths, None).unwrap(),
            crate::util::ares_launch::AresSetting::Auto,
            crate::util::kratos_launch::KratosSetting::Auto,
        )
        .unwrap();
        assert!(report.game_modes.is_empty());
        let [mission] = report.campaigns.as_slice() else {
            panic!("expected one enabled mission")
        };
        assert_eq!(
            (&*mission.id, &*mission.scenario, &*mission.description),
            ("NIGHT", "NIGHT.MAP", "Night watch")
        );
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn selected_catalog_probe_reports_custom_mode_and_its_actual_rules() {
        let Some((retail, _)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let root = crate::map::source::test_support::TestDirectory::new("probe-selected-mode");
        let mod_dir = root.path().join("Mods").join("Catalog");
        std::fs::create_dir_all(&mod_dir).unwrap();
        std::fs::write(mod_dir.join("mod.ini"), "[Files]\nModes=custom-modes.ini\n").unwrap();
        std::fs::write(
            mod_dir.join("custom-modes.ini"),
            "[Battle]\n12=GUI:Custom,STT:Custom,selected-mode.ini,standard,true\n",
        )
        .unwrap();
        std::fs::write(mod_dir.join("selected-mode.ini"), "[General]\nGravity=17\n").unwrap();
        root.write(
            "config.toml",
            format!(
                "[paths]\nra2_dir='{}'\nsettings_dir='{}'\nmod='Catalog'\n",
                retail.display(),
                root.path().display()
            )
            .as_bytes(),
        );
        let config =
            crate::util::config::GameConfig::load_from(root.path(), &root.path().join("jimao"))
                .unwrap();
        let selected = || crate::app::mods::launch_mod(&config.paths, None).unwrap();
        let report = probe(
            &config,
            Default::default(),
            MediaArchiveMode::STOCK_DIGITAL,
            None,
            selected(),
            crate::util::ares_launch::AresSetting::Auto,
            crate::util::kratos_launch::KratosSetting::Auto,
        )
        .unwrap();
        let (process, _, _) = load_process_sources(
            &config,
            Default::default(),
            MediaArchiveMode::STOCK_DIGITAL,
            selected(),
            crate::util::ares_launch::AresSetting::Auto,
            crate::util::kratos_launch::KratosSetting::Auto,
            false,
        )
        .unwrap();
        let expected = process
            .multiplayer_rules_digest("selected-mode.ini")
            .unwrap();
        assert_eq!(
            report
                .game_modes
                .iter()
                .map(|mode| mode.id)
                .collect::<Vec<_>>(),
            [12]
        );
        assert_eq!(report.game_modes[0].rules_digest, expected);
        assert_eq!(report.rules_digest, expected);

        let parts = serde_json::to_value(&report.rules_parts).unwrap();
        assert_eq!(
            parts["settings"]["resources"]["roots"][3],
            "custom-modes.ini"
        );
        assert_eq!(parts["settings"]["mod"]["title"], "Catalog");
        assert_ne!(
            report.rules_digest,
            process.multiplayer_rules_digest("MPBattleMD.ini").unwrap()
        );
    }
}
