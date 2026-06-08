#[cfg(all(test, tests_sim_movement))]
mod tests {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::world::{FrameEffects, Simulation};

    fn int(row: &serde_json::Value, key: &str, default: i32) -> i32 {
        row.get(key)
            .and_then(serde_json::Value::as_i64)
            .map_or(default, |value| value as i32)
    }

    #[test]
    fn retained_fall_rate_and_bomb_state_survive_snapshot_and_affect_hash() {
        use crate::sim::house_state::HouseState;
        use crate::sim::rng::SimRng;
        use crate::sim::snapshot::GameSnapshot;

        let mut sim = Simulation::new();
        *sim.interner = crate::sim::intern::test_interner();
        *sim.scenario_rng = SimRng::new(0);
        let house = sim.interner.intern("Americans");
        sim.houses
            .register(HouseState::new(house, 0, None, true, 0, 10));
        let id = sim.substrate.allocate_stable_id();
        sim.substrate
            .entities
            .insert(GameEntity::test_default(id, "E1", "Americans", 10, 10));
        let plain = sim.state_hash();
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .set_fall_rate_for_test(-17);
        let rate_only = sim.state_hash();
        assert_ne!(plain, rate_only, "retained inactive rate affects the hash");
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity.begin_bomb_fall();
        entity.finish_fall();
        assert_ne!(
            rate_only,
            sim.state_hash(),
            "inactive bomb provenance affects the hash"
        );

        let bytes = GameSnapshot::save(&sim, 0, 0, "retained object fall", 0);
        let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
        restored.restore_after_snapshot_load().unwrap();
        let entity = restored.substrate.entities.get(id).unwrap();
        assert!(!entity.is_falling_down());
        assert!(!entity.is_parachuted());
        assert!(entity.was_dropped_as_bomb());
        assert_eq!(entity.fall_rate(), -17);
        assert_eq!(restored.state_hash(), sim.state_hash());

        restored
            .substrate
            .entities
            .get_mut(id)
            .unwrap()
            .begin_bomb_fall();
        assert_eq!(
            restored.substrate.entities.get(id).unwrap().fall_rate(),
            -17,
            "a later DropAsBomb resumes the saved rate"
        );
    }
}
