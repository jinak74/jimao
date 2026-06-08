use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::components::{FootPathQueue, NavTargetRef};
use crate::sim::movement::path_batch::batch_path_searches;
use crate::sim::movement::path_batch::path_batch_stats;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::path_grid_snapshot;

const OWNER: &str = "Americans";
const START: (u16, u16) = (4, 32);
const DESTINATION: (u16, u16) = (58, 32);
const WINDOW_WORDS: usize = 24;

fn stock_long_move(rules: &RuleSet, type_id: &str, batched: bool) {
    let context = format!("{type_id}, batched={batched}");
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 0x4D3E82, 64);
    sim.set_input_delay_ticks(0);
    *sim.overlay_grid = Some(OverlayGrid::new(64, 64));
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    if batched {
        batch_path_searches(&mut sim.path_batch);
    }
    let grid = path_grid_snapshot(&sim.path_grid).expect("arena navigation");
    let mover = sim
        .spawn_object(type_id, OWNER, START.0, START.1, 64, rules)
        .unwrap_or_else(|| panic!("{context}: stock mover spawns"));
    let destination = Some(NavTargetRef::cell(DESTINATION.0, DESTINATION.1));
    let owner = sim.interner.intern(OWNER);
    let order = CommandEnvelope::new(
        owner,
        sim.session.tick(),
        Command::Move {
            entity_id: mover,
            target_rx: DESTINATION.0,
            target_ry: DESTINATION.1,
        },
    );
    let result = sim.advance_tick(&[order], Some(rules), Some(&grid), None, 33);
    assert_eq!(result.executed_commands, 1, "{context}: Move admitted");

    let mut saw_first_window = false;
    let mut saw_replacement = false;
    let mut previous_cursor = 0;
    let mut saw_batch_search = false;
    let mut arrived = false;
    for _ in 0..2400 {
        let actor = sim
            .substrate
            .entities
            .get(mover)
            .unwrap_or_else(|| panic!("{context}: mover stays alive"));
        let queue = actor.navigation.path_replay();
        let position = (actor.position.rx(), actor.position.ry());
        if !saw_first_window && !queue.remaining_directions().is_empty() {

            assert_eq!(
                queue.directions().len(),
                WINDOW_WORDS,
                "{context}: the first long route is a bounded window"
            );
            assert_eq!(actor.navigation.nav_com(), destination, "{context}");
            assert_ne!(position, DESTINATION, "{context}");
            saw_first_window = true;
        }
        assert!(
            queue.remaining_directions().len() <= WINDOW_WORDS,
            "{context}: the live Foot queue exceeded its native capacity"
        );
        if saw_first_window && !saw_replacement && queue.cursor() < previous_cursor {

            assert!(
                previous_cursor >= 20,
                "{context}: the first window was nearly spent"
            );
            assert_eq!(queue.directions().len(), WINDOW_WORDS, "{context}");
            assert!(queue.remaining_directions().len() >= 22, "{context}");
            assert_eq!(actor.navigation.nav_com(), destination, "{context}");
            assert_ne!(position, START, "{context}");
            assert_ne!(position, DESTINATION, "{context}");
            saw_replacement = true;
        }
        previous_cursor = queue.cursor();
        saw_batch_search |=
            path_batch_stats(sim.path_batch.as_ref()).is_some_and(|stats| stats.searched > 0);
        if position == DESTINATION && actor.navigation.nav_com().is_none() {
            arrived = true;
            break;
        }
        sim.advance_tick(&[], Some(rules), Some(&grid), None, 33);
    }
    let actor = sim
        .substrate
        .entities
        .get(mover)
        .unwrap_or_else(|| panic!("{context}: mover stays alive"));
    assert!(saw_first_window, "{context}: the Move must find a path");
    assert!(
        saw_replacement,
        "{context}: the distant destination must require another window"
    );
    assert!(
        arrived,
        "{context}: mover stopped at {:?}, NavCom {:?}, queue {:?}",
        (actor.position.rx(), actor.position.ry()),
        actor.navigation.nav_com(),
        actor.navigation.path_replay()
    );
    assert_eq!(
        saw_batch_search, batched,
        "{context}: the requested search mode ran"
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_tank_and_infantry_replace_path_windows_and_reach_their_move_destination() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;

    for type_id in ["MTNK", "E1"] {
        assert!(
            !rules.object(type_id).expect("stock mover rules").is_train,
            "{type_id}: ordinary zero-prefix Find_Path caller"
        );
        for batched in [false, true] {
            stock_long_move(rules, type_id, batched);
        }
    }
}
