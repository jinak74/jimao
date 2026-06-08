use super::refinery_dock_oracle_tests::scene;
use super::slave_manager_oracle_tests::{SlaveScene, row_scene_edited};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::NavTargetRef;
use crate::sim::crew_survival::building_survivor_count;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
use crate::sim::passenger::{PassengerCargo, PassengerRole};
use crate::sim::production;
use crate::sim::rng::SimRng;
use crate::sim::trigger_runtime::attach_object_trigger_tag;
use crate::sim::trigger_runtime::initialize_trigger_definitions;
use crate::sim::trigger_runtime::object_has_trigger_tag;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::sim_navigation_rebuild::path_grid_snapshot;
use serde_json::{Value, json};

const SKIPPED: &[&str] = &[

    "c_no_survivor",
    "c_absorbed_no_survivor",

    "c_sideless_country",
];

const SOUNDS: [(i64, &str); 2] = [(41, "OracleSellSound"), (9, "OraclePackupSound")];

const WALK: &str = "{4A582744-9839-11D1-B709-00A024DDAFD1}";

fn skipped(row: &Value) -> bool {
    SKIPPED.contains(&row["input"]["name"].as_str().unwrap())
}

fn edit_rules(input: &Value, text: &mut String, art: &mut IniFile) {
    *text = text.replacen(
        "0=SLAV\n",
        "0=SLAV\n1=E1\n2=E2\n3=INIT\n4=CTECH\n5=ENGINEER\n",
        1,
    );
    *text = text.replacen(
        "[General]\n",
        "[General]\nAlliedCrew=E1\nSovietCrew=E2\nThirdCrew=INIT\nTechnician=CTECH\n\
         Engineer=ENGINEER\nAlliedSurvivorDivisor=500\nSovietSurvivorDivisor=250\n\
         ThirdSurvivorDivisor=750\nRefundPercent=50%\n",
        1,
    );
    *text = text.replacen("UndeploysInto=SMIN\n", "", 1);
    let mut keys = format!(
        "Cost={}\nCrewed={}\n",
        input["cost"],
        if input["crewed"] == false {
            "no"
        } else {
            "yes"
        }
    );
    if input["yard"] == true {
        keys.push_str("Factory=BuildingType\n");
    }
    if input["packup_sound"].is_number() {
        keys.push_str(&format!("PackupSound={}\n", SOUNDS[1].1));
    }
    if input["passengers"].is_array() {
        keys.push_str("InfantryAbsorb=yes\n");
    }
    if input["foundation"] == 9 {
        art.merge(&IniFile::from_str("[YAREFN]\nFoundation=3x3Refinery\n"));
    }
    if input["armed"] == true {
        keys.push_str("Primary=OracleGun\n");
    }
    *text = text.replacen("[YAREFN]\n", &format!("[YAREFN]\n{keys}"), 1);
    for name in ["E1", "E2", "INIT", "CTECH", "ENGINEER"] {
        text.push_str(&format!(
            "[{name}]\nStrength=125\nSpeed=4\nMovementZone=Infantry\nLocomotor={WALK}\n{}",
            if name == "ENGINEER" {
                "Engineer=yes\n"
            } else {
                ""
            }
        ));
    }
    *text = text.replacen(
        "[AudioVisual]\n",
        &format!("[AudioVisual]\nSellSound={}\n", SOUNDS[0].1),
        1,
    );
    text.push_str("[OracleGun]\nDamage=10\nROF=10\nRange=5\nWarhead=KILLWH\n");
}

fn crew_scene(input: &Value) -> (SlaveScene, Vec<u64>) {
    let seed = input["seed"].as_u64().unwrap_or(1);
    let scene_input = json!({
        "name": input["name"],
        "manager_state": 0,
        "nodes": [],
        "ore": [],
        "seed": seed,
        "human": input["human"].as_bool().unwrap_or(true),
    });
    let mut s = row_scene_edited(&scene_input, |text, art| edit_rules(input, text, art));
    let refinery = s.refinery;
    let rules = &s.scene.rules;
    let sim = &mut s.scene.sim;
    let owner = sim.substrate.entities.get(refinery).unwrap().owner();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .set_side_index_for_test(input["side"].as_i64().unwrap() as i32);
    let building = sim.substrate.entities.get_mut(refinery).unwrap();
    building
        .building
        .has_been_captured
        .set_for_test(input["captured"] == true);
    building
        .seldom
        .selection
        .set_selected_for_test(input["selected"] == true);
    let mut passengers = Vec::new();
    if let Some(names) = input["passengers"].as_array() {
        building.set_passenger_role_for_test(PassengerRole::transport(PassengerCargo::new(5, 0.0)));
        for name in names {
            let id = sim
                .construct_object_limbo_at_height(
                    name.as_str().unwrap(),
                    "Americans",
                    10,
                    10,
                    0,
                    0,
                    rules,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .expect("absorbed infantry");
            sim.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .set_passenger_role_for_test(PassengerRole::inside_for_test(refinery, false));
            passengers.push(id);
        }

        for &id in passengers.iter().rev() {
            sim.substrate
                .entities
                .get_mut(refinery)
                .unwrap()
                .passenger_role_mut_for_test()
                .cargo_mut()
                .unwrap()
                .board_forced_chain(&[(id, 1.0)]);
        }
    }
    production::begin_selling(
        &mut sim.substrate,
        &sim.interner,
        &mut sim.sound_events,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        rules,
        refinery,
        crate::sim::building_construction::BuildingDown::commenced(0, false),
    );
    let building = sim.substrate.entities.get_mut(refinery).unwrap();
    assert!(building.building_down(), "the sale commenced");
    building.mission.set_handler_state(1);
    *sim.scenario_rng = SimRng::new(seed);
    sim.sound_events.clear_for_test();
    (s, passengers)
}

fn compare_infantry(s: &SlaveScene, id: u64, expected: &Value, context: &str) {
    let sim = &s.scene.sim;
    let entity = sim.substrate.entities.get(id).unwrap();
    assert_eq!(
        sim.interner.resolve(entity.type_ref()),
        expected["type"].as_str().unwrap(),
        "{context}: type"
    );
    assert_eq!(
        sim.interner.resolve(entity.owner()) == "Americans",
        expected["owner"].as_bool().unwrap(),
        "{context}: owner"
    );
    assert_eq!(
        u64::from(entity.lifecycle.in_limbo()),
        expected["limbo"].as_u64().unwrap(),
        "{context}: limbo"
    );
    let coord = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    assert_eq!(
        json!([coord.x, coord.y, coord.z]),
        expected["coord"],
        "{context}: coordinate"
    );
    let nav = match entity.navigation.nav_com() {
        Some(NavTargetRef::Cell { rx, ry }) => json!([rx, ry]),
        None => Value::Null,
        Some(other) => panic!("{context}: NavCom {other:?}"),
    };
    assert_eq!(nav, expected["nav"], "{context}: NavCom");
    assert_eq!(
        entity.mission.queued().raw() as i64,
        expected["queued"].as_i64().unwrap(),
        "{context}: queued"
    );
}

fn replay_crew_row(row: &Value) {
    let input = &row["input"];
    let context = input["name"].as_str().unwrap();
    let (mut s, passengers) = crew_scene(input);
    let refinery = s.refinery;
    let rules = &s.scene.rules;
    let sim = &mut s.scene.sim;
    assert_eq!(
        i64::from(building_survivor_count(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            rules,
            refinery
        )),
        row["survivors"].as_i64().unwrap(),
        "{context}: How_Many_Survivors"
    );
    let before = sim.substrate.entities.keys_sorted();
    production::sell_stage_one(
        sim,
        rules,
        Some(super::harvest_field_oracle_tests::registry()),
        refinery,
        &mut crate::sim::world::FrameEffects::default(),
    );

    let crew: Vec<u64> = sim
        .substrate
        .entities
        .keys_sorted()
        .into_iter()
        .filter(|id| !before.contains(id))
        .collect();
    let expected = &row["infantry"];
    let placed: Vec<&str> = expected
        .as_object()
        .unwrap()
        .iter()
        .filter(|(name, state)| name.starts_with("crew") && state["limbo"] == 0)
        .map(|(name, _)| name.as_str())
        .collect();
    assert_eq!(crew.len(), placed.len(), "{context}: crew on the map");
    for (id, name) in crew.iter().zip(&placed) {
        compare_infantry(&s, *id, &expected[*name], &format!("{context} {name}"));
    }
    for (index, id) in passengers.iter().enumerate() {
        let name = format!("passenger{index}");
        compare_infantry(&s, *id, &expected[&name], &format!("{context} {name}"));
    }

    let sim = &s.scene.sim;
    let owner = sim.interner.get("Americans").unwrap();
    let played: Vec<Value> = sim
        .sound_events
        .iter()
        .filter_map(|event| match event {
            SimSoundEvent::VocAt {
                sound_id,
                audible_to,
                rx,
                ry,
                sub_x,
                sub_y,
                world_z_leptons,
            } => {
                let index = SOUNDS
                    .iter()
                    .find(|(_, name)| *name == sound_id.name_in(&rules))
                    .map(|(index, _)| *index)?;
                assert_eq!(*audible_to, Some([owner, owner]), "{context}: the owner's");
                Some(json!([
                    index,
                    [
                        i32::from(*rx) * 256 + sub_x.to_num::<i32>(),
                        i32::from(*ry) * 256 + sub_y.to_num::<i32>(),
                        world_z_leptons
                    ]
                ]))
            }
            _ => None,
        })
        .collect();

    if input["player"] != false {
        let native: Vec<Value> = row["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| event[0] == "play_at")
            .map(|event| json!([event[1], event[2]]))
            .collect();
        assert_eq!(played, native, "{context}: sounds");
    }

    let building = sim.substrate.entities.get(refinery).unwrap();
    assert_eq!(
        i64::from(building.mission.handler_state()),
        row["building"]["status"].as_i64().unwrap(),
        "{context}: Sell's stage"
    );
    assert_eq!(
        u64::from(building.building_ready_latch()),
        row["building"]["done"].as_u64().unwrap(),
        "{context}: +0x6DD"
    );
    assert_eq!(
        building
            .passenger_role()
            .cargo()
            .map_or(0, |cargo| i64::from(cargo.count())),
        row["building"]["passengers"].as_i64().unwrap(),
        "{context}: passengers left"
    );
    let view = sim.scenario_rng.logical_view();
    assert_eq!(
        json!([view.index_a, view.index_b]),
        row["random_indices"]["after"],
        "{context}: Scenario RNG cursors"
    );
}
