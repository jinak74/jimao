use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::bomb::bomb_detonate_action;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::pathfinding::PathGrid;
use crate::sim::world::Simulation;
use crate::sim::world::encode_detonate_record;
use crate::sim::world::intern_rule_type_ids;

pub(crate) struct BombScene {
    pub(crate) rules: RuleSet,
    pub(crate) sim: Simulation,
    pub(crate) grid: PathGrid,
    pub(crate) player: InternedId,
    pub(crate) tank: u64,
}

pub(crate) fn own_bombed_tank(patch: &str) -> Option<BombScene> {
    let patch = IniFile::from_str(patch);
    let rules = crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&patch)?
        .rules
        .with_fresh_serial();
    let mut sim = Simulation::with_seed(43);
    let grid = crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
    for (name, human) in [("Americans", true), ("Russians", false)] {
        let id = sim.interner.intern(name);
        let side = rules.country_side_index_raw(name).unwrap();
        sim.houses
            .register(HouseState::new(id, side, Some(id), human, 10_000, 10));
    }
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    sim.resolve_rule_animation_lists(&rules);
    let player = sim.interner.intern("Americans");
    sim.session.set_current_house_for_test(Some(player));
    let ivan = sim
        .spawn_object_at_height("IVAN", "Americans", 10, 10, 0, 0, &rules)
        .unwrap();
    let tank = sim
        .spawn_object_at_height("MTNK", "Americans", 12, 10, 0, 0, &rules)
        .unwrap();
    assert!(
        !bomb_detonate_action(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            tank,
            &rules
        ),
        "no bomb yet"
    );
    sim.queue_command(CommandEnvelope::new(
        player,
        sim.session.tick() + 1,
        Command::Attack {
            attacker_id: ivan,
            target_id: tank,
        },
    ));
    let mut scene = BombScene {
        rules,
        sim,
        grid,
        player,
        tank,
    };
    for _ in 0..150 {
        scene.step();
        if scene.armed() {
            return Some(scene);
        }
    }
    panic!("the Ivan never planted his bomb");
}

impl BombScene {
    pub(crate) fn step(&mut self) {
        let commands = self.sim.take_due_commands();
        self.sim
            .advance_tick(&commands, Some(&self.rules), Some(&self.grid), None, 33);
    }

    pub(crate) fn armed(&self) -> bool {
        self.sim
            .substrate
            .entities
            .get(self.tank)
            .is_some_and(|tank| tank.bomb().is_some())
    }

    pub(crate) fn click_detonate(&mut self) {
        let record = encode_detonate_record(
            &self.sim.substrate.entities,
            &self.sim.session,
            &self.sim.houses,
            self.tank,
        )
        .expect("a bombed carrier");
        self.sim.queue_command(CommandEnvelope::new(
            self.player,
            self.sim.session.tick() + 1,
            Command::SynchronizedRecord { record },
        ));
        self.step();
        self.step();
    }

    pub(crate) fn tank_alive(&self) -> bool {
        self.sim
            .substrate
            .entities
            .get(self.tank)
            .is_some_and(|tank| tank.lifecycle.object_alive() && tank.health.current() > 0)
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_player_detonates_a_timed_bomb_on_click() {
    let Some(mut scene) = own_bombed_tank("[CombatDamage]\nCanDetonateTimeBomb=yes\n") else {
        return;
    };
    assert!(bomb_detonate_action(
        &scene.sim.substrate.entities,
        &scene.sim.interner,
        &scene.sim.session,
        &scene.sim.houses,
        scene.tank,
        &scene.rules
    ));
    assert!(scene.tank_alive());
    scene.click_detonate();
    assert!(!scene.armed());
    assert!(!scene.tank_alive(), "the blast destroys the Grizzly");
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_rules_offer_no_detonate() {
    let Some(scene) = own_bombed_tank("") else {
        return;
    };
    assert!(!scene.rules.combat_damage.can_detonate_time_bomb);
    assert!(!bomb_detonate_action(
        &scene.sim.substrate.entities,
        &scene.sim.interner,
        &scene.sim.session,
        &scene.sim.houses,
        scene.tank,
        &scene.rules
    ));
}

#[test]
#[ignore = "slow; CI runs it"]
fn the_planting_weapons_key_offers_detonate() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some(mut scene) = own_bombed_tank("[IvanBomber]\nIvanBomb.CanDetonateTimeBomb=yes\n")
    else {
        return;
    };
    assert!(!scene.rules.combat_damage.can_detonate_time_bomb);
    assert!(bomb_detonate_action(
        &scene.sim.substrate.entities,
        &scene.sim.interner,
        &scene.sim.session,
        &scene.sim.houses,
        scene.tank,
        &scene.rules
    ));
    scene.click_detonate();
    assert!(!scene.tank_alive());
}

#[test]
fn online_only_the_bombs_house_detonates_it() {
    let Some(mut scene) = own_bombed_tank("") else {
        return;
    };
    scene
        .sim
        .session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Jol);
    let russians = scene.sim.interner.get("Russians").unwrap();
    scene.sim.change_owner(scene.tank, russians);
    let detonate = Command::SynchronizedRecord {
        record: encode_detonate_record(
            &scene.sim.substrate.entities,
            &scene.sim.session,
            &scene.sim.houses,
            scene.tank,
        )
        .unwrap(),
    };
    assert!(
        !scene
            .sim
            .apply_command("Russians", &detonate, Some(&scene.rules))
    );
    assert!(scene.armed());
    assert!(
        scene
            .sim
            .apply_command("Americans", &detonate, Some(&scene.rules))
    );
    assert!(!scene.armed());
}
