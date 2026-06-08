use super::refinery_dock_oracle_tests::{Scene, cell, scene_with};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::sim::combat::TargetKind;
use crate::sim::components::NavTargetRef;
use crate::sim::miner::MinerState;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::rng::SimRng;
use crate::sim::tiberium::test_support;
use serde_json::Value;

const SKIPPED: &[&str] = &[

    "scan_unreachable_skipped",

    "tick_not_harvester",
];

fn rules_for(input: &Value) -> (RuleSet, IniFile) {
    rules_for_with(input, |_, _| {})
}

fn rules_for_with(
    input: &Value,
    edit: impl FnOnce(&mut String, &mut IniFile),
) -> (RuleSet, IniFile) {
    let percentage = input["spread_percentage"].as_f64().unwrap_or(0.1);
    let mut text = super::refinery_dock_oracle_tests::RULES
        .replace(
            "[Riparius]\nImage=1\nValue=25\n",
            &format!("[Riparius]\nImage=1\nValue=25\nSpreadPercentage={percentage}\n"),
        )
        .replace(
            "[Cruentus]\nImage=2\nValue=50\n",
            &format!("[Cruentus]\nImage=2\nValue=50\nSpreadPercentage={percentage}\n"),
        );
    if input["harvester"] == false {
        text = text.replacen("Harvester=yes", "Harvester=no", 1);
    }
    if input["cmin"] == true {

        text = text.replacen("1=MTNK\n", "1=MTNK\n2=CMIN\n3=CTNK\n", 1);
        text.push_str(super::cmin_dock_oracle_tests::CMIN);
    }
    let mut art = IniFile::from_str(
        "[GAREFN]\nFoundation=4x3\nQueueingCell=4,1\n[GAREFX]\nFoundation=4x3\nQueueingCell=4,1\n[GAOREP]\nFoundation=2x2\n",
    );
    edit(&mut text, &mut art);
    let overlays = test_support::tiberium_rules_text();
    let mut overlays = overlays[overlays.find("[OverlayTypes]").unwrap()..].to_owned();

    let mut extra_entries = String::new();
    let mut extra_tiberium = Vec::new();
    for raw_key in 125..=169 {
        let name = match raw_key {
            130..=149 => format!("TIB2_{:02}", raw_key - 129),
            150..=169 => format!("TIB3_{:02}", raw_key - 149),
            _ => format!("FILL{raw_key:03}"),
        };
        extra_entries.push_str(&format!("{raw_key}={name}\n"));
        if name.starts_with("TIB") {
            extra_tiberium.push(name);
        }
    }

    let list_end = overlays.find("\n[").unwrap();
    overlays.insert_str(list_end + 1, &extra_entries);
    text.push_str(&overlays);
    for name in extra_tiberium {
        text.push_str(&format!("[{name}]\nTiberium=yes\nLand=Tiberium\n"));
    }
    for land in LandType::ALL.iter().take(9) {
        text.push_str(&format!(
            "[{}]\nFoot=100%\nTrack=100%\nWheel=100%\nBuildable=yes\n",
            land.section_name()
        ));
    }
    let text = first_sections_only(&text);

    let key = ("harvest scene rules", text.clone(), art.content_hash());
    let (rules, ini) = crate::test_fixture::once_per_process(key, || {
        let ini = IniFile::from_str(&text);
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        Some((rules, ini))
    })
    .unwrap();
    let mut rules = rules.with_fresh_serial();
    rules.general.tiberium_short_scan = input["short_scan"].as_i64().unwrap_or(6 * 256) as i32;
    rules.general.tiberium_long_scan = input["long_scan"].as_i64().unwrap_or(48 * 256) as i32;
    rules.general.harvester_load_rate = input["load_rate"].as_i64().unwrap_or(2) as i32;
    (rules, ini)
}

pub(super) fn registry() -> &'static crate::rules::overlay_types::OverlayTypeRegistry {
    static REGISTRY: std::sync::OnceLock<crate::rules::overlay_types::OverlayTypeRegistry> =
        std::sync::OnceLock::new();
    REGISTRY.get_or_init(|| {
        crate::rules::overlay_types::OverlayTypeRegistry::from_ini(
            &rules_for(&serde_json::json!({})).1,
            None,
        )
    })
}

fn overlay_name(kind: u64, variant: u64) -> String {
    match kind {
        0 => format!("TIB{:02}", variant + 1),
        1 => format!("GEM{:02}", variant + 1),
        2 => format!("TIB2_{:02}", variant + 1),
        3 => format!("TIB3_{:02}", variant + 1),
        other => panic!("tiberium {other}"),
    }
}

pub(super) fn row_scene(input: &Value) -> Scene {
    row_scene_with(input, |_, _| {})
}

fn first_sections_only(text: &str) -> String {
    let mut seen = std::collections::HashSet::new();
    let mut keep = true;
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        if let Some(name) = line
            .trim()
            .strip_prefix('[')
            .and_then(|l| l.strip_suffix(']'))
        {
            keep = seen.insert(name.to_owned());
        }
        if keep {
            out.push_str(line);
        }
    }
    out
}

pub(super) fn row_scene_with(input: &Value, edit: impl FnOnce(&mut String, &mut IniFile)) -> Scene {
    let mut input = input.clone();
    if input.get("linked").is_none() {
        input["linked"] = false.into();
    }

    if input.get("unlimbo_at_cell").is_none() {
        input["unlimbo_at_cell"] = true.into();
    }
    let (rules, ini) = rules_for_with(&input, edit);
    let cmin = input["cmin"] == true;
    let mut s = if cmin {
        let mut s = scene_with(
            &super::cmin_dock_oracle_tests::cmin_base_input(&input),
            rules,
            &ini,
        );
        super::cmin_dock_oracle_tests::dress_cmin(&mut s, &input);
        s
    } else {
        scene_with(&input, rules, &ini)
    };

    for at in input["units"].as_array().into_iter().flatten() {
        let (x, y) = cell(at);
        s.sim
            .spawn_object("MTNK", "Americans", x, y, 0, &s.rules)
            .expect("standing unit");
    }
    for at in input["reserved"].as_array().into_iter().flatten() {
        let (x, y) = cell(at);
        s.sim.substrate.raw_cell_occupation.mark_ground(x, y, 0x20);
    }
    let registry = registry();
    for ore in input["ore"].as_array().unwrap() {
        let at = (
            ore[0].as_u64().unwrap() as u16,
            ore[1].as_u64().unwrap() as u16,
        );
        let id = registry
            .id_for_name(&overlay_name(
                ore[2].as_u64().unwrap(),
                ore[3].as_u64().unwrap(),
            ))
            .unwrap();
        let grid = s.sim.overlay_grid.as_mut().unwrap();
        grid.place_overlay(at.0, at.1, id, ore[4].as_u64().unwrap() as u8);
        grid.recalculate_runtime_cell(s.sim.resolved_terrain.as_mut().unwrap(), registry, at);
    }
    let frame = s.sim.session.binary_frame();
    *s.sim.ore_growth_state = OreGrowthState::new(33, 33);
    s.sim
        .ore_growth_state
        .reset_native_tiberium_classes_for_rect((16, 16), 4, frame);
    for queued in input["spread_queued"].as_array().into_iter().flatten() {
        s.sim
            .ore_growth_state
            .mark_native_spread_bitmap_for_tests(0, cell(queued));
    }
    s.sim
        .ore_growth_config
        .set_spreads_for_test(input["spreads"] != false);
    {
        let entity = s.sim.substrate.entities.get_mut(s.miner).unwrap();
        if let Some(archive) = input.get("archive").filter(|a| !a.is_null()) {
            let (x, y) = cell(archive);
            entity.set_archive_target(Some(TargetKind::Cell(x, y)));
        }
    }
    s.sim.substrate.update_miner(s.miner, |record| {
        record.set_harvesting_for_test(input["harvesting"] == true);
    });
    *s.sim.scenario_rng = SimRng::new(input["seed"].as_u64().unwrap_or(1));
    if let Some(owned) = input["owned_by_current_house"].as_bool() {
        s.sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_game_mode(
                input["game_mode"].as_i64().unwrap() as i32,
            ),
        );
        let current = s.sim.substrate.entities.get(s.miner).unwrap().owner();
        s.sim.session.set_current_house_for_test(Some(current));
        s.sim
            .substrate
            .entities
            .get_mut(s.miner)
            .unwrap()
            .seldom
            .discovery
            .set_owned_by_current_house_for_test(owned);
        *s.sim.fog = crate::sim::vision::FogState::new(33, 33);
        s.sim.fog.reveal_cells_for_owner(
            current,
            input["mapped"].as_array().into_iter().flatten().map(cell),
        );
        for level in input["levels"].as_array().into_iter().flatten() {
            let (x, y) = cell(level);
            s.sim
                .resolved_terrain
                .as_mut()
                .unwrap()
                .cell_mut_for_test(x, y)
                .unwrap()
                .level = level[2].as_u64().unwrap() as u8;
        }
    }
    s
}

fn cell_state(s: &Scene, at: (u16, u16)) -> Value {
    let overlay = s.sim.overlay_grid.as_ref().unwrap().cell(at.0, at.1);
    let land = s
        .sim
        .resolved_terrain
        .as_ref()
        .unwrap()
        .cell(at.0, at.1)
        .unwrap()
        .land_type;
    serde_json::json!([
        overlay.overlay_id.map_or(-1, i64::from),
        overlay.overlay_data,
        land
    ])
}

pub(super) fn compare_state(s: &Scene, row: &Value, context: &str) {
    let native = &row["state"];
    for ore in row["input"]["ore"].as_array().unwrap() {
        let at = (
            ore[0].as_u64().unwrap() as u16,
            ore[1].as_u64().unwrap() as u16,
        );
        let key = format!("{},{}", at.0, at.1);
        assert_eq!(
            cell_state(s, at),
            native["cells"][&key],
            "{context}: cell {key}"
        );
    }
    let classes = &s.sim.ore_growth_state.native_tiberium_state().classes;
    for (index, heap) in native["spread"].as_array().unwrap().iter().enumerate() {
        let mut expected: Vec<(u16, u16, u32)> = heap
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                (
                    entry[0][0].as_u64().unwrap() as u16,
                    entry[0][1].as_u64().unwrap() as u16,
                    (entry[1].as_f64().unwrap() as f32).to_bits(),
                )
            })
            .collect();
        let mut actual: Vec<(u16, u16, u32)> = classes[index]
            .spread
            .iter_heap()
            .map(|entry| (entry.rx, entry.ry, entry.priority_bits))
            .collect();
        expected.sort_unstable();
        actual.sort_unstable();
        assert_eq!(actual, expected, "{context}: spread queue {index}");
    }
    let view = s.sim.scenario_rng.logical_view();
    assert_eq!(
        serde_json::json!([view.index_a, view.index_b]),
        native["random_indices"],
        "{context}: Scenario RNG cursors"
    );
    let entity = s.sim.substrate.entities.get(s.miner).unwrap();
    let nav = match entity.navigation.nav_com() {
        Some(NavTargetRef::Cell { rx, ry }) => serde_json::json!([rx, ry]),
        None => Value::Null,
        Some(other) => panic!("{context}: NavCom {other:?}"),
    };
    assert_eq!(nav, native["miner_nav"], "{context}: NavCom");
    let archive = match entity.archive_target() {
        Some(TargetKind::Cell(x, y)) => serde_json::json!([x, y]),
        None => Value::Null,
        Some(other) => panic!("{context}: archive {other:?}"),
    };
    assert_eq!(archive, native["archive"], "{context}: ArchiveTarget");
    let stage = entity.native_stage();
    assert_eq!(
        serde_json::json!([
            stage.value(),
            stage.timer().start_frame(),
            stage.timer().duration(),
            stage.rate()
        ]),
        native["stage"],
        "{context}: StageClass"
    );
    assert_eq!(
        u64::from(entity.miner().is_some_and(|miner| miner.harvesting())),
        native["harvesting"].as_u64().unwrap(),
        "{context}: Unit+0x6D2"
    );
    let count = |slot| {
        entity
            .miner()
            .into_iter()
            .flat_map(|miner| miner.cargo())
            .filter(|bale| usize::from(bale.tiberium_type.0) == slot)
            .count() as f64
    };
    let storage = native["storage"].as_array().unwrap();
    for slot in 0..4 {
        assert_eq!(
            count(slot),
            storage[slot].as_f64().unwrap(),
            "{context}: native slot{slot}"
        );
    }
    let owner = s.sim.interner.get("Americans").unwrap();
    assert_eq!(
        u64::from(s.sim.houses[&owner].harvester_no_ore()),
        native["house_no_ore"].as_u64().unwrap(),
        "{context}: House+0x242"
    );
}

fn compare_reach(s: &Scene, row: &Value, context: &str) {
    let Some(native) = row["reach_args"].as_array().and_then(|args| args.first()) else {
        return;
    };
    let reach = crate::sim::miner::ore_scan::harvest_reach(
        &s.sim.substrate.entities,
        &s.sim.interner,
        s.sim.resolved_terrain.as_ref(),
        &s.rules,
        s.miner,
    )
    .expect("reach request");
    let rust = serde_json::json!([
        [reach.source.0, reach.source.1],
        reach.movement_zone.map_or(-1, |zone| zone as i32),
        u8::from(reach.source_on_bridge),
        0,
        0
    ]);
    assert_eq!(&rust, native, "{context}: Can_Reach_Zone arguments");
}

#[test]
fn campaign_player_scan_rejects_unexplored_ore() {
    let mut scene = row_scene(&serde_json::json!({
        "name": "campaign_hidden_ore",
        "game_mode": 0,
        "mission": "harvest",
        "miner_cell": [15, 15],
        "ore": [[16, 15, 0, 0, 5]],
    }));
    let owner = scene
        .sim
        .substrate
        .entities
        .get(scene.miner)
        .unwrap()
        .owner();
    scene.sim.session.set_current_house_for_test(Some(owner));

    scene
        .sim
        .substrate
        .entities
        .get_mut(scene.miner)
        .unwrap()
        .seldom
        .discovery
        .set_owned_by_current_house_for_test(true);
    *scene.sim.fog = crate::sim::vision::FogState::new(33, 33);
    assert!(crate::sim::vision::cell_is_shrouded(
        &scene.sim.fog,
        &crate::map::resolved_terrain::NativeCellQuery::canonical(
            scene.sim.resolved_terrain.as_ref().unwrap()
        ),
        owner,
        (16, 15),
    ));
    assert_eq!(
        crate::sim::miner::ore_scan::scan_for_tiberium(
            &mut scene.sim,
            &scene.rules,
            Some(registry()),
            scene.miner,
            6,
        )
        .unwrap(),
        None,
        "the native campaign scan rejects the only hidden candidate"
    );
}
