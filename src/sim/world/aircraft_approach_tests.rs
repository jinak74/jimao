use super::tests::{assert_reengagement, reengagement_fixture_with_art};
use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::combat::{build_attacker_snapshot, fire_coord};
use crate::sim::movement::FacingClass;
use crate::sim::snapshot::GameSnapshot;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_state_access::set_next_stable_object_id_for_test;
use crate::util::native_x87::NativeF64Bits;
use serde_json::{Value, json};

fn fixture(input: &Value) -> (Simulation, RuleSet) {
    let flh = input.get("flh").cloned().unwrap_or(json!([0, 0, 0]));
    let elite = input.get("elite_flh").unwrap_or(&flh);
    let art = IniFile::from_str(&format!(
        "[TEST]\nPrimaryFireFLH={},{},{}\nElitePrimaryFireFLH={},{},{}\nTurretOffset={}\n",
        flh[0],
        flh[1],
        flh[2],
        elite[0],
        elite[1],
        elite[2],
        input["turret_offset"].as_i64().unwrap_or(0),
    ));
    let (mut sim, rules) = reengagement_fixture_with_art(input, &art);

    let manager_rules = RuleSet::from_ini(&IniFile::from_str(
        "[AircraftTypes]\n0=TEST\n[TEST]\nAirstrikeTeam=1\n",
    ))
    .unwrap();
    let aircraft = sim.substrate.entities.get(1).unwrap();
    let manager = crate::sim::game_entity::GameEntity::new_at_frame_zero_for_test(
        999,
        0,
        0,
        0,
        0,
        aircraft.owner(),
        crate::sim::combat::Health::new(100),
        aircraft.type_ref(),
        EntityCategory::Aircraft,
        0,
        5,
        true,
    );
    sim.substrate.entities.insert(manager);
    set_next_stable_object_id_for_test(&mut sim.substrate.next_stable_object_id, 1000);
    Simulation::initialize_airstrike(&sim.interner, &mut sim.substrate, 999, &manager_rules);

    let marked = input["target_marked"].as_bool().unwrap_or(true);
    let target = sim.substrate.entities.get_mut(2).unwrap();
    target.lifecycle.set_cell_marked_for_test(marked);
    let entity = sim.substrate.entities.get_mut(1).unwrap();
    let state = input["state"].as_u64().unwrap_or(3) as u8;
    entity.mission.set_handler_state(u32::from(state));
    entity.mission_leaf = crate::sim::mission::MissionLeafState::aircraft_raw_for_test(1, state);
    entity.seldom.airstrike.set_test_link(Some(999));
    entity
        .navigation
        .set_nav_com_for_test(input["nav"].as_array().map(|xy| {
            NavTargetRef::cell(
                xy[0].as_u64().unwrap() as u16,
                xy[1].as_u64().unwrap() as u16,
            )
        }));
    let loco = entity.locomotor.as_mut().unwrap();
    loco.fly_runtime_mut()
        .unwrap()
        .set_current_speed_bits_for_test(NativeF64Bits::from_bits(
            input["speed"].as_f64().unwrap_or(1.0).to_bits(),
        ));
    let mut fly = serde_json::to_value(loco.fly_runtime().unwrap()).unwrap();
    fly["moving"] = json!(input["moving"].as_bool().unwrap_or(true));
    *loco.fly_runtime_mut().unwrap() = serde_json::from_value(fly).unwrap();
    entity.seldom.weapon_burst = serde_json::from_value(json!({
        "index": input["burst_index"].as_i64().unwrap_or(0),
    }))
    .unwrap();
    let facing = |key: &str| {
        let mut facing = FacingClass::new(0, 5);
        facing.snap(input[key].as_u64().unwrap_or(0) as u16, 100);
        facing
    };
    entity.body_facing = facing("primary");
    entity.barrel_facing = Some(facing("secondary"));
    (sim, rules)
}

fn assert_flh(sim: &Simulation, rules: &RuleSet, row: &Value) {
    if row["flh"].is_null() {
        return;
    }
    let entity = sim.substrate.entities.get(1).unwrap();
    let snapshot = build_attacker_snapshot(entity, entity.attack_target.target().unwrap(), None);
    let point = fire_coord::fire_coordinate(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        rules,
        &fire_coord::FireSource::from(&snapshot),
        rules.object("TEST").unwrap(),
        0,
        entity.seldom.weapon_burst.index() as u8,
        Default::default(),
    )
    .coord;

    for (axis, actual) in [point.x, point.y, point.z].into_iter().enumerate() {
        assert_eq!(
            i64::from(actual),
            row["flh"][axis].as_i64().unwrap(),
            "{} FLH axis{axis}",
            row["input"]
        );
    }
}

fn assert_facings(sim: &Simulation, row: &Value) {
    let entity = sim.substrate.entities.get(1).unwrap();
    for (index, facing) in [entity.body_facing, entity.barrel_facing.unwrap()]
        .into_iter()
        .enumerate()
    {
        let value = serde_json::to_value(facing).unwrap();
        assert_eq!(
            json!({
                "destination": value["current"], "previous": value["prev"],
                "start": value["start_frame"], "duration": value["duration_frames"],
                "rate": value["rot_per_frame"],
            }),
            row["facings"][index],
            "{} facing {index}",
            row["input"]
        );
    }
}
