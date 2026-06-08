use crate::rules::retail_ini_fixture::retail_unlayered_rules;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::intern::InternedId;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::path_grid_snapshot;
use crate::sim::world::sight_height_grid;
use crate::sim::world::sight_reveal_config;
use crate::sim::world::{Simulation, UninitContext};

fn reveal_between_frames(
    sim: &mut Simulation,
    rules: &RuleSet,
    frame: u32,
    viewer: InternedId,
    firer_owner: InternedId,
) {
    let config = sight_reveal_config(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.houses,
        rules,
    );
    let heights = sight_height_grid(
        &sim.fog,
        &sim.path_grid,
        sim.resolved_terrain.as_ref(),
        &config,
    );
    if frame % 25 == 0
        && let Some(coord) = sim
            .substrate
            .entities
            .values()
            .find(|entity| entity.owner() == firer_owner)
            .map(|entity| crate::sim::movement::ground_pose::position_world_coord(&entity.position))
    {
        super::reveal_shroud_on_fire(
            &mut sim.fog,
            viewer,
            coord,
            &config,
            heights.cell_levels(sim.resolved_terrain.as_ref()),
        );
    }
    if frame % 60 == 0 {
        for final_pass in [false, true] {
            let _ = sim.reveal_area(
                &[viewer],
                (28, 28),
                0,
                4,
                None,
                final_pass,
                &config,
                UninitContext::default(),
                crate::sim::vision::MapRevealProjection::Transient,
                sim.session.current_house(),
            );
        }
    }
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn tracked_fog_passes_match_visiting_every_cell() {
    let Some(rules) = retail_unlayered_rules() else {
        return;
    };
    let run = |every_cell: bool| {
        super::VISIT_EVERY_CELL.set(every_cell);
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x70AF50);
        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        sim.set_input_delay_ticks(0);
        let grid = path_grid_snapshot(&sim.path_grid)
            .map(|grid| (*grid).clone())
            .expect("arena grid");
        let tick = sim.session.tick() + 1;
        let mut orders = Vec::new();
        for (row, type_name) in ["MTNK", "E1", "HTNK", "E1", "MTNK", "E2"]
            .into_iter()
            .enumerate()
        {
            let y = 6 + 3 * row as u16;
            for (house, from, to) in [("Americans", 4, 27), ("Russians", 27, 4)] {
                let id = sim
                    .spawn_object_at_height(type_name, house, from, y, 0, 0, &rules)
                    .expect("spawns");
                orders.push(CommandEnvelope::new(
                    sim.interner.intern(house),
                    tick,
                    Command::AttackMove {
                        entity_id: id,
                        target: None,
                        destination: Some(TargetKind::Cell(to, y)),
                    },
                ));
            }
        }
        let (americans, russians) = (
            sim.interner.intern("Americans"),
            sim.interner.intern("Russians"),
        );
        let start = sim.substrate.entities.len();

        let hashes: Vec<u64> = (0..600)
            .map(|frame| {
                let commands = if frame == 0 { &orders[..] } else { &[] };
                sim.advance_tick(commands, Some(&rules), Some(&grid), None, 67);
                reveal_between_frames(&mut sim, &rules, frame, americans, russians);
                sim.state_hash()
            })
            .collect();
        super::VISIT_EVERY_CELL.set(false);
        (hashes, start - sim.substrate.entities.len())
    };
    let (tracked, deaths) = run(false);
    assert!(deaths > 0, "the armies fight");
    assert_eq!(tracked, run(true).0);
}
