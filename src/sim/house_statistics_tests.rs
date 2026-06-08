use super::*;
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::game_entity::GameEntity;
use crate::sim::rng::SimRng;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::world::Simulation;
use crate::sim::world::retain_process_state_for_load;
use crate::sim::world::rng_state;
use serde_json::Value;

fn capture_count(value: &Value) -> u32 {
    u32::try_from(value.as_u64().unwrap()).unwrap()
}

fn capture_totals(fields: &Value) -> (MatchStatistics, i32) {
    let building_kills = fields["building_kills"]
        .as_array()
        .unwrap()
        .iter()
        .fold(0_u32, |total, count| {
            total.wrapping_add(capture_count(count))
        });
    let stats = MatchStatistics::from_totals_for_test(
        0,
        building_kills,
        0,
        capture_count(&fields["building_losses"]),
        0,
    );
    (
        stats,
        i32::try_from(fields["score"].as_i64().unwrap()).unwrap(),
    )
}

fn house_totals(house: &HouseState) -> (MatchStatistics, i32) {
    (house.stats, house.economy.score())
}

#[test]
fn produced_history_distinguishes_equal_built_totals_and_last_types() {
    let fixture = || {
        let mut sim = Simulation::new();
        let owner = sim.interner.intern("Americans");
        sim.houses
            .register(HouseState::new(owner, 0, None, true, 0, 10));
        (sim, owner)
    };
    let (mut first, owner) = fixture();
    let (mut second, other_owner) = fixture();
    assert_eq!(owner, other_owner);
    for (sim, prior_index) in [(&mut first, 0), (&mut second, 1)] {
        let house = sim.houses.get_mut(&owner).unwrap();
        house.record_scored_production(ObjectCategory::Infantry, prior_index);
        house.record_scored_production(ObjectCategory::Infantry, 1);
        house.record_built_type(ObjectCategory::Infantry, 1);
        house.validate_production_history().unwrap();
    }
    assert_eq!(first.houses[&owner].stats, second.houses[&owner].stats);
    assert_eq!(
        first.houses[&owner].last_built_types,
        second.houses[&owner].last_built_types
    );
    assert_ne!(first.state_hash(), second.state_hash());
    let encoded = serde_json::to_vec(&first.houses[&owner]).unwrap();
    let restored: HouseState = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(restored.produced_count(ObjectCategory::Infantry, 0), 1);
    assert_eq!(restored.produced_count(ObjectCategory::Infantry, 1), 1);
    assert_eq!(restored.produced_count(ObjectCategory::Vehicle, 0), 0);
    assert_eq!(restored.produced_count(ObjectCategory::Infantry, 65), 0);
    restored.validate_production_history().unwrap();
}

#[test]
fn saved_produced_history_rejects_inconsistent_cache_or_sparse_items() {
    for corruption in 0..3 {
        let mut sim = Simulation::new();
        sim.session
            .set_map_name_for_test("PRODUCED-HISTORY.MAP".into());
        let owner = sim.interner.intern("Americans");
        let mut house = HouseState::new(owner, 0, None, true, 0, 10);
        house.record_scored_production(ObjectCategory::Infantry, 0);
        match corruption {
            0 => house.stats.built += 1,
            1 => {
                house.produced_type_counts[ObjectCategory::Infantry as usize].insert(-1, 1);
            }
            _ => {
                house.produced_type_counts[ObjectCategory::Infantry as usize].insert(2, 0);
            }
        }
        sim.houses.register(house);
        let bytes = GameSnapshot::save_validated(&sim, 1, 2, "invalid produced history", 0);
        let mut saved = GameSnapshot::load_validated(&bytes, 1, 2, "PRODUCED-HISTORY.MAP")
            .unwrap()
            .sim;
        assert!(matches!(
            saved.restore_after_snapshot_load(),
            Err(crate::sim::snapshot::SnapshotRestoreError::InvalidHouseProductionHistory {
                owner: actual,
                ..
            }) if actual == owner
        ));
    }
}

#[test]
fn house_current_viewer_discovery_is_retained_without_changing_peer_hash() {

    let mut sim = Simulation::new();
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, None, true, 0, 10));
    assert!(!sim.houses[&owner].discovered_by_current_house());
    let prior = sim.state_hash();
    sim.houses
        .get_mut(&owner)
        .unwrap()
        .notify_discovered_by_current_house();
    assert_eq!(sim.state_hash(), prior);
    let encoded = serde_json::to_vec(&sim.houses[&owner]).unwrap();
    let restored: HouseState = serde_json::from_slice(&encoded).unwrap();
    assert!(restored.discovered_by_current_house());
    sim.houses.replace_for_test(restored);
    assert_eq!(sim.state_hash(), prior);
}

fn native_totals(fields: &Value) -> (MatchStatistics, i32) {
    let count = |field: &Value| u32::try_from(field.as_i64().unwrap()).unwrap();
    let table_total = |name: &str| fields[name].as_array().unwrap().iter().map(count).sum();
    let stats = MatchStatistics {
        units_killed: table_total("units_killed"),
        buildings_killed: table_total("buildings_killed"),
        units_lost: count(&fields["units_lost"]),
        buildings_lost: count(&fields["buildings_lost"]),
        built: fields["built"]
            .as_array()
            .unwrap()
            .iter()
            .map(|counter| count(&counter["total"]))
            .sum(),
    };
    (
        stats,
        i32::try_from(fields["score"].as_i64().unwrap()).unwrap(),
    )
}

#[test]
fn saved_live_statistics_preserve_terminal_score_and_rng_continuation() {
    let mut sim = Simulation::new();
    sim.session.set_map_name_for_test("SCORE.MAP".to_owned());
    *sim.scenario_rng = SimRng::new(0);
    let owner = sim.interner.intern("Americans");
    let mut house = HouseState::new(owner, 0, None, false, 0, 10);
    house.stats = MatchStatistics {
        units_killed: 2,
        buildings_killed: 1,
        units_lost: 1,
        buildings_lost: 3,
        built: 0,
    };

    house.set_produced_count_for_test(ObjectCategory::Infantry, 0, 4);
    house.economy.set_score_for_test(700);
    sim.houses.register(house);
    let bytes = GameSnapshot::save_validated(&sim, 1, 2, "before score edge", 3);
    let mut restored = GameSnapshot::load_validated(&bytes, 1, 2, "SCORE.MAP")
        .unwrap()
        .sim;
    retain_process_state_for_load(
        &mut restored.substrate.raw_cell_occupation,
        &mut restored.session,
        &mut restored.main_rng,
        &mut restored.mapgen_rng,
        &mut restored.resolved_terrain,
        &mut restored.shared_cell_dummy,
        crate::sim::world::SnapshotProcessState::Live(&sim),
    );
    restored.restore_after_snapshot_load().unwrap();
    let before_rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    assert!(Simulation::finalize_terminal_score_snapshot(
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.terminal_score_snapshot,
        &sim.houses
    ));
    assert!(Simulation::finalize_terminal_score_snapshot(
        &restored.session,
        &mut restored.scenario_rng,
        &mut restored.terminal_score_snapshot,
        &restored.houses
    ));
    assert_ne!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        before_rng,
        "positive score consumes its existing bonus draw"
    );
    assert_eq!(
        restored.terminal_score_snapshot(),
        sim.terminal_score_snapshot()
    );
    assert_eq!(
        rng_state(
            &restored.scenario_rng,
            &restored.main_rng,
            &restored.mapgen_rng
        ),
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng)
    );
    assert_eq!(restored.state_hash(), sim.state_hash());
}
