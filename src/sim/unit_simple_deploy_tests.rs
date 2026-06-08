use super::*;
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::sim::anim_class::anim_absolute_coord;
use crate::sim::command::Command;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::stage::StageClass;
use crate::sim::timer::CdTimer;
use crate::sim::world::rng_state;
use serde_json::{Value, json};
use std::sync::OnceLock;

const ART: &str = "[SCHPDEPL]\nShadow=yes\nRate=100\n";

fn native_stage(state: &Value) -> StageClass {
    StageClass::from_native_fixture(
        state["stage"].as_i64().unwrap() as i32,
        state["changed"].as_u64().unwrap() as u8,
        CdTimer::from_raw(
            state["timer_start"].as_i64().unwrap() as i32,
            state["duration"].as_i64().unwrap() as i32,
        ),
        state["rate"].as_i64().unwrap() as i32,
        state["increment"].as_i64().unwrap() as i32,
    )
}

fn assert_native_state(sim: &Simulation, id: u64, expected: &Value, context: &str) {
    let entity = sim.substrate.entities.get(id).unwrap();
    let leaf = entity.mission_leaf.as_unit().unwrap();
    assert_eq!(
        json!([
            leaf.deployed(),
            leaf.deploy_begin_active(),
            leaf.deploy_reverse_active()
        ]),
        expected["flags"],
        "{context}: Unit flags",
    );
    assert_eq!(
        u8::from(entity.landing_for_deploy()),
        expected["landing"].as_u64().unwrap() as u8,
        "{context}: landing byte"
    );
    assert_eq!(
        entity.deploy_anim().is_some(),
        expected["anim_present"].as_bool().unwrap(),
        "{context}: retained Anim"
    );
    assert_eq!(
        *entity.native_stage(),
        native_stage(expected),
        "{context}: shared StageClass"
    );
    assert_eq!(
        entity.mission.current().raw(),
        expected["mission"].as_i64().unwrap() as i32,
        "{context}: current mission"
    );
    assert_eq!(
        entity.mission.queued().raw(),
        expected["queued"].as_i64().unwrap() as i32,
        "{context}: queued mission"
    );
}

fn allocated(events: &Value) -> bool {
    events
        .as_array()
        .unwrap()
        .iter()
        .any(|event| event[0] == "allocate")
}

fn ares_deploys_in_the_air(rules: &RuleSet, row: &Value) -> bool {
    rules.ares() && row["input"]["name"] == "air_without_deploy_to_land"
}

fn tick(sim: &mut Simulation, rules: &RuleSet) {
    let grid = sim.path_grid.clone();
    sim.advance_tick(&[], Some(rules), grid.as_deref(), None, 22);
}

fn advance_until(
    sim: &mut Simulation,
    rules: &RuleSet,
    budget: usize,
    description: &str,
    condition: impl Fn(&Simulation) -> bool,
) {
    for _ in 0..budget {
        tick(sim, rules);
        if condition(sim) {
            return;
        }
    }
    panic!("did not reach {description} within {budget} ordinary frames");
}

fn altitude(sim: &Simulation, id: u64) -> i32 {
    crate::sim::movement::air_movement::current_fly_height(
        sim.substrate.entities.get(id).unwrap(),
        sim.resolved_terrain.as_ref(),
    )
}

fn compare_snapshot_continuation(mut sim: Simulation, rules: &RuleSet, id: u64, description: &str) {
    let attachment = sim.substrate.entities.get(id).unwrap().deploy_anim();
    assert!(rules.object("SCHP").unwrap().move_sound.is_empty());
    let sound = sim.substrate.entities.get(id).unwrap().move_sound;
    assert!(!sound.is_active());
    assert_eq!(sound.countdown(), 3);
    let bytes = GameSnapshot::save_validated(&sim, 1, 2, description, 0);
    let mut loaded = GameSnapshot::load(&bytes).unwrap().sim;
    loaded.restore_after_snapshot_load().unwrap();

    crate::sim::arena_fixture::flat_ground(&mut loaded, rules);
    *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let loaded_sound = loaded.substrate.entities.get(id).unwrap().move_sound;
    assert!(!loaded_sound.is_active());
    assert_eq!(loaded_sound.countdown(), 0);
    sim.substrate.restore_move_sound_state_after_load(id);
    assert_eq!(
        loaded.substrate.entities.get(id).unwrap().deploy_anim(),
        attachment
    );
    if let Some(anim) = attachment {
        assert_eq!(loaded.anim(anim).unwrap().owner_entity(), Some(id));
    }
    assert_eq!(
        sim.state_hash(),
        loaded.state_hash(),
        "{description}: restored state"
    );
    for frame in 0..220 {
        tick(&mut sim, rules);
        tick(&mut loaded, rules);
        assert_eq!(
            sim.state_hash(),
            loaded.state_hash(),
            "{description}: continuation frame {frame}"
        );
    }
    assert!(
        loaded
            .substrate
            .entities
            .get(id)
            .unwrap()
            .is_fully_deployed()
    );
    assert!(
        !loaded
            .substrate
            .entities
            .get(id)
            .unwrap()
            .landing_for_deploy()
    );
    assert!(
        loaded
            .substrate
            .entities
            .get(id)
            .unwrap()
            .deploy_anim()
            .is_none()
    );
}

#[test]
fn ares_simple_deployer_converts_to_its_convert_deploy_type() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let ini = IniFile::from_str(
        "[InfantryTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [VehicleTypes]\n0=SDEP\n1=SDEP2\n\
         [SDEP]\nStrength=300\nSpeed=6\nIsSimpleDeployer=yes\nConvert.Deploy=SDEP2\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
         [SDEP2]\nStrength=300\nSpeed=6\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
         [Unload]\nRate=0.016\n[Guard]\nRate=0.1\n[Clear]\nBuildable=yes\n",
    );
    let rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &IniFile::from_str("")).unwrap();
    let mut sim = Simulation::with_seed(0);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let id = sim
        .spawn_object("SDEP", "Russians", 10, 10, 64, &rules)
        .unwrap();
    assert_eq!(
        sim.unit_simple_mission_unload(id, &rules, &mut FrameEffects::default()),
        Ok(450)
    );
    let entity = sim.substrate.entities.get(id).unwrap();
    assert_eq!(sim.interner.resolve(entity.type_ref()), "SDEP2");
    assert_eq!(entity.mission_leaf.as_unit().unwrap().deployed(), 0);
}
