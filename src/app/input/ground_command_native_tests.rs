use super::{ordinary_cell_move_goal, roundtrip_ordinary_local_megamission};
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::intern::InternedId;
use crate::sim::world::{Simulation, factory_infantry_output_tests as native};

fn produce_move(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    id: u64,
    clicked: (u16, u16),
    shift: bool,
) -> CommandEnvelope {
    let resolved = ordinary_cell_move_goal(sim, rules, owner, id, clicked, shift)
        .expect("original input emits an ordinary Move");
    let issued = CommandEnvelope::new(
        owner,
        sim.session().tick(),
        Command::Move {
            entity_id: id,
            target_rx: resolved.0,
            target_ry: resolved.1,
        },
    );
    let decoded = roundtrip_ordinary_local_megamission(sim, issued.clone()).unwrap();
    assert_eq!(decoded, issued, "ordinary native record codec");
    decoded
}
