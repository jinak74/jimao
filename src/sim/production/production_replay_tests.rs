use super::ProductionCategory;
use super::tests::{build_catalog_rules, spawn_structure};
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::replay::{ReplayHeader, ReplayLog, ReplayRunner};
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;

const TICK_MS: u32 = 67;
const START_CREDITS: i32 = 50_000;

fn scenario() -> (Simulation, RuleSet) {
    let mut sim = Simulation::new();
    let rules = build_catalog_rules();
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);

    let owners = [("Americans", 0u8, 10u16, 10u16), ("Alliance", 1u8, 10, 20)];
    for (i, (owner, side, base_x, base_y)) in owners.iter().enumerate() {
        let oid = sim.interner.intern(owner);
        sim.houses
            .register(HouseState::new(oid, *side, None, true, START_CREDITS, 10));
        let sid = (i as u64) * 10 + 1;
        spawn_structure(&mut sim, &rules, sid, owner, "GACNST", *base_x, *base_y);
        spawn_structure(
            &mut sim,
            &rules,
            sid + 1,
            owner,
            "GAPILE",
            *base_x + 2,
            *base_y,
        );
        spawn_structure(
            &mut sim,
            &rules,
            sid + 2,
            owner,
            "GAWEAP",
            *base_x + 4,
            *base_y,
        );
        spawn_structure(
            &mut sim,
            &rules,
            sid + 3,
            owner,
            "GAAIRC",
            *base_x + 6,
            *base_y,
        );
    }
    (sim, rules)
}

fn env(owner: InternedId, tick: u64, payload: Command) -> CommandEnvelope {
    CommandEnvelope::new(owner, tick, payload)
}

fn queue(owner: InternedId, type_id: InternedId, tick: u64) -> CommandEnvelope {
    env(owner, tick, Command::QueueProduction { type_id })
}

fn ids(sim: &Simulation) -> (InternedId, InternedId, InternedId, InternedId) {
    (
        sim.interner.get("Americans").expect("Americans interned"),
        sim.interner.get("Alliance").expect("Alliance interned"),
        sim.interner.get("E1").expect("E1 interned"),
        sim.interner.get("MTNK").expect("MTNK interned"),
    )
}

fn rich_command_stream(sim: &Simulation) -> Vec<CommandEnvelope> {
    let (am, al, e1, mtnk) = ids(sim);
    vec![

        queue(am, e1, 1),
        queue(al, e1, 1),
        queue(am, mtnk, 1),

        queue(am, e1, 2),

        env(
            am,
            8,
            Command::SuspendProduction {
                category: ProductionCategory::Vehicle,
            },
        ),
        queue(am, mtnk, 25),

        env(
            al,
            12,
            Command::CancelProductionByType {
                type_id: e1,
                all: false,
            },
        ),
    ]
}

fn record(
    sim: &mut Simulation,
    rules: &RuleSet,
    pending: Vec<CommandEnvelope>,
    ticks: u64,
) -> (Vec<Option<u64>>, ReplayLog) {
    let mut log = ReplayLog::new(ReplayHeader {
        pixel_conversion_bounds: Default::default(),
        version: 1,
        tick_hz: 15,

        seed: sim.session.seed(),
        map_name: "p5c_factory_replay".to_string(),
        rules_hash: 0,
    });
    let mut hashes = Vec::with_capacity(ticks as usize);
    sim.hash_state_every(std::num::NonZeroU64::MIN);
    sim.queue_commands(pending);
    for _ in 0..ticks {
        let due = sim.take_due_commands();
        let mut output = sim
            .advance_app_frame(
                &due,
                rules,
                TICK_MS,
                crate::sim::world::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        hashes.push(output.tick.state_hash);
        log.record_tick(
            output.tick.tick,
            output.take_admitted_commands(),
            output.tick.state_hash,
        );
    }
    (hashes, log)
}

#[test]
fn factory_flip_replay_is_bit_identical_across_runs_and_playback() {
    const TICKS: u64 = 120;

    let (mut s1, rules) = scenario();
    let cmds = rich_command_stream(&s1);
    let (timeline_live, log) = record(&mut s1, &rules, cmds.clone(), TICKS);

    let (mut s2, rules2) = scenario();
    let (timeline_live2, _) = record(&mut s2, &rules2, cmds, TICKS);
    assert_eq!(
        timeline_live, timeline_live2,
        "two live runs of the same command stream must produce an identical per-tick hash timeline"
    );

    let (mut s3, rules3) = scenario();
    let timeline_playback = ReplayRunner::run_fixture(&mut s3, &log, Some(&rules3), None, TICK_MS);
    assert_eq!(
        timeline_live, timeline_playback,
        "replay playback must reproduce the live hash timeline bit-for-bit"
    );

    let distinct: std::collections::BTreeSet<Option<u64>> = timeline_live.iter().copied().collect();
    assert!(
        distinct.len() > 1,
        "the command stream must actually move state_hash over the run (it did not)"
    );
}
