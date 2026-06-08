use std::sync::Arc;

use serde_json::{Value, json};

use super::*;
use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_flat_cell};
use crate::rules::ini_parser::IniFile;
use crate::rules::process_owner::NativeRulesProcessOwner;
use crate::rules::sound_ini::SoundRegistry;
use crate::sim::components::DriveCoord;
use crate::sim::rng::SimRng;
use crate::sim::stage::StageClass;
use crate::sim::timer::CdTimer;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::rng_state;
use crate::sim::world::rng_views;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::set_logic_order_for_test;

fn signed(value: &Value) -> i32 {
    value.as_i64().expect("native signed dword") as i32
}

fn sections_text(sections: &Value) -> String {
    let mut text = String::new();
    for (section, fields) in sections.as_object().unwrap() {
        text.push_str(&format!("[{section}]\n"));
        for (key, value) in fields.as_object().unwrap() {
            text.push_str(&format!("{key}={}\n", value.as_str().unwrap()));
        }
    }
    text
}

fn sections_ini(sections: &Value) -> IniFile {
    IniFile::from_str(&sections_text(sections))
}

fn supplied_rules(input: &Value) -> RuleSet {
    let records: String = crate::rules::infantry_sequence::NATIVE_SEQUENCE_NAMES
        .iter()
        .enumerate()
        .map(|(action, name)| {
            let count = if input["absent"].as_u64() == Some(action as u64) {
                0
            } else {
                6
            };
            format!("{name}=0,{count},0\n")
        })
        .collect();
    let zone = if input["zone"].as_i64() == Some(0) {
        "Normal"
    } else {
        "AmphibiousDestroyer"
    };
    let root = IniFile::from_str(&format!(
        "[InfantryTypes]\n0=WATER\n[WATER]\nStrength=100\nMovementZone={zone}\n\
         Locomotor={{4A582744-9839-11d1-B709-00A024DDAFD1}}\n\
         EnterWaterSound=WaterEnter\nLeaveWaterSound=WaterLeave\n"
    ));
    let art = IniFile::from_str(&format!(
        "[WATER]\nSequence=WaterFixture\nCrawls={}\n[WaterFixture]\n{records}",
        if input["extended"].as_bool().unwrap_or(false) && input["crawls"].as_bool().unwrap_or(true)
        {
            "yes"
        } else {
            "no"
        }
    ));
    let sounds = Arc::new(SoundRegistry::from_ini(&IniFile::from_str(
        "[SoundList]\n0=WaterEnter\n1=WaterLeave\n",
    )));
    let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
        root,
        None,
        art,
        sounds,
        Default::default(),
    )
    .unwrap();
    let (mut rules, _, fixed_art, _) = owner
        .load_scenario(
            crate::rules::process_owner::NativeScenarioRulesPrefix::NonCampaign(None),
            &IniFile::from_str(""),
        )
        .unwrap()
        .into_parts();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&fixed_art));
    rules
}

fn fixture(row: &Value, rules: &RuleSet, type_name: &str) -> (Simulation, u64) {
    let input = &row["input"];
    let physical = row["kind"] == "retail_action";
    let mut sim = Simulation::with_seed(0);
    sim.session.set_binary_frame_for_test(100);
    sim.session.game_options_mut_for_test().game_speed =
        row["game_speed_index"].as_i64().unwrap_or(0) as i32;
    let house = sim.interner.intern("Americans");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            house, 0, None, true, 0, 10,
        ));
    let xyz = if physical {
        row["physical_xyz"]
            .as_array()
            .unwrap()
            .iter()
            .map(signed)
            .collect::<Vec<_>>()
    } else {
        vec![2688, 2688, 0]
    };
    let cell = ((xyz[0] / 256) as u16, (xyz[1] / 256) as u16);
    let width = cell.0 + 1;
    let height = cell.1 + 1;
    let mut cells = (0..height)
        .flat_map(|y| (0..width).map(move |x| test_flat_cell(x, y)))
        .collect::<Vec<_>>();
    let terrain_cell = &mut cells[usize::from(cell.1) * usize::from(width) + usize::from(cell.0)];
    terrain_cell.land_type = input["land"].as_u64().unwrap_or(2) as u8;
    terrain_cell.base_land_type = terrain_cell.land_type;
    sim.install_resolved_terrain_for_new_map(ResolvedTerrainGrid::from_cells(width, height, cells));
    let id = sim
        .construct_object_limbo_at_height(
            type_name,
            "Americans",
            cell.0,
            cell.1,
            0,
            0,
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("water action constructor");
    let actor = sim.substrate.entities.get_mut(id).unwrap();
    assert_eq!(actor.mission_leaf.as_infantry().unwrap().water_state(), 2);

    actor.lifecycle.set_cell_marked_for_test(false);

    actor.position.put_location(DriveCoord {
        x: xyz[0],
        y: xyz[1],
        z: xyz[2],
    });
    actor.set_on_bridge(input["bridge"].as_bool().unwrap_or(false));
    actor.health.set_for_test(
        row["before"]["health"]
            .as_i64()
            .or_else(|| input["health"].as_i64())
            .unwrap_or(100) as i32,
    );
    actor
        .mission_leaf
        .set_infantry_doing_verified(input["current"].as_i64().unwrap_or(-1) as i32)
        .unwrap();
    actor
        .mission_leaf
        .install_infantry_water_state_fixture(input["old_water_state"].as_i64().unwrap_or(1) as i32);
    let infantry = actor.infantry.as_mut().unwrap();
    infantry.set_fear_level_for_test(input["fear"].as_u64().unwrap_or(0) as u16);
    infantry.set_is_prone_for_test(false);
    actor.install_native_stage_fixture(StageClass::from_native_fixture(
        7,
        0,
        CdTimer::from_raw(17, 91),
        92,
        1,
    ));
    sim.sound_events.clear_for_test();
    if row["rng_before"].is_object() {
        *sim.main_rng =
            serde_json::from_value::<SimRng>(row["rng_before"]["main"].clone()).unwrap();
        *sim.scenario_rng =
            serde_json::from_value::<SimRng>(row["rng_before"]["scenario"].clone()).unwrap();
        *sim.mapgen_rng =
            serde_json::from_value::<SimRng>(row["rng_before"]["mapgen"].clone()).unwrap();
    }
    (sim, id)
}

fn full_rng(sim: &Simulation) -> Value {
    let views = rng_views(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    let stream = |rng: crate::sim::rng::SimRngLogicalView<'_>| {
        json!({"disabled": rng.disabled, "index_a": rng.index_a,
            "index_b": rng.index_b, "state": rng.words})
    };
    let main = crate::sim::rng::SimRngLogicalView {
        disabled: views.main.disabled,
        index_a: views.main.index_a,
        index_b: views.main.index_b,
        words: &views.main.words,
    };
    json!({"main":stream(main), "scenario":stream(views.scenario),
        "mapgen":stream(views.mapgen)})
}

fn compare(row: &Value, rules: &RuleSet, type_name: &str) -> (Simulation, u64) {
    let (mut sim, id) = fixture(row, rules, type_name);
    let rng_before = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    let input = &row["input"];
    let accepted = sim
        .infantry_do_action(
            id,
            signed(&input["request"]),
            input["force"].as_bool().unwrap_or(false),
            rules,
        )
        .unwrap();
    assert_eq!(accepted, row["accepted"] == 1, "{type_name}: {input}");
    let out = if row["kind"] == "retail_action" {
        &row["after"]
    } else {
        row
    };
    let actor = sim.substrate.entities.get(id).unwrap();
    let leaf = actor.mission_leaf.as_infantry().unwrap();
    assert_eq!(leaf.doing(), signed(&out["doing"]), "{input}: Doing");
    assert_eq!(
        leaf.water_state(),
        signed(&out["water_state"]),
        "{input}: +6E8"
    );
    if let Some(prone) = out["prone"].as_u64() {
        assert_eq!(
            actor.infantry.as_ref().unwrap().is_prone(),
            prone != 0,
            "{input}: remapped action retains the actual prone byte"
        );
    }
    let stage = actor.native_stage();
    assert_eq!(
        stage.value(),
        signed(&out["frame"]),
        "{input}: signed Stage"
    );
    assert_eq!(
        [
            stage.timer().start_frame(),
            stage.timer().duration(),
            stage.rate()
        ],
        [
            signed(&out["timer_start"]),
            signed(&out["timer_duration"]),
            signed(&out["timer_repeat"])
        ],
        "{input}: Stage timer/rate; copied stack +104 excluded"
    );
    let sounds = row["sounds"].as_array().unwrap();
    assert_eq!(
        sim.sound_events.len(),
        sounds.len(),
        "{input}: sound requests"
    );
    for (actual, expected) in sim.sound_events.iter().zip(sounds) {
        let name = if let Some(name) = expected["name"].as_str() {
            name
        } else if expected["index"] == 101 {
            "WaterEnter"
        } else {
            assert_eq!(expected["index"], 102);
            "WaterLeave"
        };
        let SimSoundEvent::VocAt {
            sound_id,
            audible_to,
            rx,
            ry,
            sub_x,
            sub_y,
            world_z_leptons,
        } = actual
        else {
            panic!("{input}: expected the positional native Voc request");
        };
        assert_eq!(sound_id.name_in(&rules), name, "{input}: sound identity");
        assert!(audible_to.is_none(), "{input}: native context0");
        assert_eq!(
            [
                i32::from(*rx) * 256 + sub_x.to_num::<i32>(),
                i32::from(*ry) * 256 + sub_y.to_num::<i32>(),
                *world_z_leptons
            ],
            [
                signed(&expected["xyz"][0]),
                signed(&expected["xyz"][1]),
                signed(&expected["xyz"][2])
            ],
            "{input}: sound uses physical Location"
        );
    }
    assert_eq!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        rng_before,
        "{input}: all three RNG objects"
    );
    if row["rng_after"].is_object() {
        assert_eq!(full_rng(&sim), row["rng_after"], "{input}: full native RNG");
    }
    (sim, id)
}
