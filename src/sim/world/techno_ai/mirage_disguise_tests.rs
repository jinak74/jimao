use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::cloak_disguise::update_unit_disguise;
use crate::sim::components::DriveCoord;
use crate::sim::game_entity::GameEntity;
use crate::sim::movement::locomotor::LocomotorState;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_object_admission::set_logic_order_for_test;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;

fn mirage(destination: Option<DriveCoord>) -> (Simulation, RuleSet) {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=MGTK\n[MGTK]\nStrength=400\nSpeed=6\nCanDisguise=yes\nDisguiseWhenStill=yes\n",
    ))
    .expect("rules");
    rules.general.default_mirage_disguises = vec!["TREE01".to_string()];
    let mut sim = Simulation::new();
    *sim.resolved_terrain = Some(crate::map::resolved_terrain::test_flat_ground_grid(16));
    let mut entity = GameEntity::test_default(1, "MGTK", "Americans", 5, 5);
    entity.set_category_for_test(EntityCategory::Unit);
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Drive));
    assert!(
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .install_drive_state_for_test(Some(
                crate::sim::movement::DriveLocomotionRuntime::default()
                    .with_destination_for_test(destination)
            ))
    );
    sim.substrate.entities.insert(entity);
    *sim.interner = crate::sim::intern::test_interner();
    (sim, rules)
}

fn disguised(sim: &Simulation) -> bool {
    sim.substrate
        .entities
        .get(1)
        .and_then(|entity| entity.seldom.disguise.as_ref())
        .is_some_and(|disguise| disguise.is_disguised())
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn an_idle_retail_mirage_retains_its_disguise_without_another_scenario_draw() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    assert!(retail.rules.general.default_mirage_disguises.len() > 1);
    let (mut sim, _) = mirage(None);
    sim.session.set_binary_frame_for_test(100);
    update_unit_disguise(
        &mut sim.substrate,
        &mut sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &sim.house_alliances,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        1,
        &retail.rules,
    )
    .unwrap();
    assert!(disguised(&sim));
    let initial = sim
        .substrate
        .entities
        .get(1)
        .unwrap()
        .seldom
        .disguise
        .clone();
    let scenario = sim.scenario_rng.logical_state();
    sim.session.set_binary_frame_for_test(101);
    update_unit_disguise(
        &mut sim.substrate,
        &mut sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &sim.house_alliances,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        1,
        &retail.rules,
    )
    .unwrap();
    assert_eq!(
        sim.scenario_rng.logical_state(),
        scenario,
        "an already-disguised idle visit must not choose another tree"
    );
    assert_eq!(
        sim.substrate.entities.get(1).unwrap().seldom.disguise,
        initial
    );
}

#[test]
fn an_idle_retail_mirage_hides_from_an_ordinary_enemy_observer() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let (mut sim, _) = mirage(None);
    let enemy = sim.interner.intern("Russians");
    update_unit_disguise(
        &mut sim.substrate,
        &mut sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &sim.house_alliances,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        1,
        &retail.rules,
    )
    .unwrap();
    let entity = sim.substrate.entities.get(1).unwrap();
    assert!(entity.is_disguised_to(enemy, None, None, &sim.interner,));
}

#[test]
fn a_disguised_mirage_whose_drive_has_a_destination_drops_its_disguise() {
    let (mut sim, rules) = mirage(Some(DriveCoord::cell(9, 5, 0)));
    let tree = sim.interner.intern("TREE01");
    let entity = sim.substrate.entities.get_mut(1).expect("mirage");
    entity
        .seldom
        .disguise
        .get_or_insert_with(Default::default)
        .acquire(0, Some(tree), None);
    assert!(disguised(&sim));
    update_unit_disguise(
        &mut sim.substrate,
        &mut sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &sim.house_alliances,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        1,
        &rules,
    )
    .unwrap();
    assert!(!disguised(&sim));
}

fn native_rng_values(bytes: &serde_json::Value) -> serde_json::Value {
    let mut value = serde_json::json!({});
    for stream in ["scenario", "main", "mapgen"] {
        value[stream] =
            serde_json::to_value(crate::sim::rng::SimRng::from_native_state_hex_for_test(
                bytes[stream].as_str().unwrap(),
            ))
            .unwrap();
    }
    value
}


fn assert_whole_unit_state(
    fixture: &super::mission_handlers::foot_mission_oracle_tests::SuppliedFootFixture,
    row: &serde_json::Value,
    boundary: &str,
) {
    use super::mission_handlers::foot_mission_oracle_tests::{assert_foot_projection, signed};
    use serde_json::json;
    let name = row["name"].as_str().unwrap();
    let foot = &row[format!("foot_{boundary}")];
    assert_foot_projection(
        fixture,
        &json!({
            "input": {"name": name},
            "after": foot,
            "rng_after": native_rng_values(&row[format!("rng_{boundary}")]),
        }),
    );
    crate::sim::cloak_disguise::mirage_tests::assert_entity_state(
        &fixture.sim,
        fixture.actor,
        &row[boundary],
        name,
    );
    let actor = fixture.sim.substrate.entities.get(fixture.actor).unwrap();
    assert_eq!(
        json!(actor.health.current()),
        row[boundary]["health"],
        "{name}: HP"
    );
    assert_eq!(
        actor.lifecycle.object_alive(),
        row[boundary]["alive"] != 0,
        "{name}: alive"
    );
    assert_eq!(
        actor.lifecycle.in_limbo(),
        row[boundary]["limbo"] != 0,
        "{name}: Limbo"
    );
    assert_eq!(
        crate::sim::movement::motion_query::is_moving(actor),
        Some(foot["locomotor"]["is_moving_al"] != 0),
        "{name}: Drive IsMoving"
    );
    let loco = actor.locomotor.as_ref().unwrap();
    for (actual, field) in [
        (
            loco.track_destination(crate::sim::movement::track_process::TrackFamily::Drive),
            "destination",
        ),
        (
            loco.track_head(crate::sim::movement::track_process::TrackFamily::Drive),
            "head",
        ),
    ] {
        assert_eq!(
            json!(actual.map_or([0, 0, 0], |coord| [coord.x, coord.y, coord.z])),
            foot["locomotor"][field],
            "{name}: retained Drive {field}"
        );
    }
    assert_eq!(
        actor.body_facing_current(fixture.sim.session.binary_frame()),
        signed(&foot["body_facing_words"][0]) as u16,
        "{name}: standing facing"
    );
    assert_eq!(
        json!([
            actor.body_facing.destination(),
            actor.body_facing.start_word(),
            actor.body_facing.timer_duration(),
            actor.body_facing.rot_per_frame(),
        ]),
        json!([
            foot["body_facing_words"][0],
            foot["body_facing_words"][1],
            foot["body_facing_words"][4],
            foot["body_facing_words"][5],
        ]),
        "{name}: represented FacingClass words"
    );
}
