use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::production::{FactoryHolder, ProductionCategory};
use crate::sim::runtime::{SimResources, SimRuntime};
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::{FrameEffects, Simulation, TickLane};

fn frame(runtime: &mut SimRuntime, owner: InternedId, commands: &[Command]) {
    let sim = &mut runtime.simulation;
    let next = sim.session.tick() + 1;
    sim.queue_commands(
        commands
            .iter()
            .cloned()
            .map(|command| CommandEnvelope::new(owner, next, command)),
    );
    let due = sim.take_due_commands();
    runtime
        .advance_frame(&due, 67, TickLane::Ordinary, &mut FrameEffects::default())
        .unwrap();
}

fn fixture(rules: &RuleSet, producer: &str, backup: bool) -> (SimRuntime, InternedId, u64, u64) {
    let mut sim = Simulation::with_seed(0x4FA4_3800);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(false));
    sim.set_input_delay_ticks(0);
    let owner = sim.interner.intern("Americans");
    let enemy = sim.interner.intern("Russians");
    for (id, human, cash) in [(owner, true, 10_000), (enemy, true, 0)] {
        let mut house = HouseState::new(id, 0, Some(id), human, cash, 10);
        house.project_country_mults(rules, &sim.interner);
        sim.houses.register(house);
    }
    sim.session.set_current_house_for_test(Some(owner));
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    if rules.object(producer).unwrap().naval {
        crate::sim::arena_fixture::flood(
            &mut sim,
            rules,
            32,
            (12..28).flat_map(|y| (16..30).map(move |x| (x, y))),
        );
    }
    for (name, x, y) in [
        ("GACNST", 5, 5),
        ("GAPOWR", 12, 5),
        ("GAPOWR", 12, 8),
        ("GATECH", 5, 12),
        ("GAPILE", 12, 12),
        ("GAAIRC", 5, 22),
    ] {
        if name != producer {
            sim.spawn_object(name, "Americans", x, y, 0, rules).unwrap();
        }
    }
    let factory = sim
        .spawn_object(producer, "Americans", 20, 14, 0, rules)
        .unwrap();
    if backup {
        sim.spawn_object(producer, "Americans", 20, 22, 0, rules)
            .unwrap();
    }
    let attacker = sim
        .spawn_object("CLEG", "Russians", 14, 20, 0, rules)
        .unwrap();
    (
        SimRuntime {
            simulation: sim,
            resources: std::sync::Arc::new(SimResources::new(rules.clone())),
        },
        owner,
        factory,
        attacker,
    )
}
