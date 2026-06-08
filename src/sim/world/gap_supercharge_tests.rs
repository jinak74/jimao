use super::*;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::house_state::HouseState;
use crate::sim::pathfinding::PathGrid;
use crate::sim::world::command_schedule::take_due_commands;
use crate::sim::world::gap_generator::gap_generator_self_action;
use crate::sim::world::gap_generator::toggle_gap_supercharge;
use crate::sim::world::shroud_refresh::reset_shroud_for_owner;
use crate::sim::world::shroud_refresh::reveal_map_for_owner;
use crate::sim::world::sim_construction::resolve_type_handles;

fn arena(rules: &RuleSet) -> (Simulation, PathGrid, InternedId) {
    let mut sim = Simulation::with_seed(0x44E2BE);

    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    for (name, human) in [("Russians", false), ("Americans", true)] {
        let id = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(id, 0, None, human, 0, 10));
    }
    let grid = crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    intern_rule_type_ids(&mut sim.interner, rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, rules);
    let owner = sim.interner.get("Americans").unwrap();

    sim.session.set_current_house_for_test(Some(owner));
    *sim.fog = vision::FogState::new(32, 32);
    (sim, grid, owner)
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, rx: u16, ry: u16) -> u64 {
    sim.spawn_object_at_height(kind, "Americans", rx, ry, 0, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

fn run(sim: &mut Simulation, rules: &RuleSet, grid: &PathGrid, commands: &[CommandEnvelope]) {
    sim.advance_tick(commands, Some(rules), Some(grid), None, 33);
}

fn totals(sim: &Simulation, owner: InternedId) -> (i32, i32) {
    let state = &sim.power_states[&owner];
    (state.total_output(), state.total_drain())
}

fn click(sim: &mut Simulation, rules: &RuleSet, grid: &PathGrid, owner: InternedId, gap: u64) {
    let order = CommandEnvelope::new(
        owner,
        sim.session.tick(),
        Command::UnloadPassengers { transport_id: gap },
    );
    let result = sim.advance_tick(&[order], Some(rules), Some(grid), None, 33);
    assert_eq!(
        result.executed_commands, 1,
        "the gap generator's Unload is admitted"
    );
}

fn run_until_charged(
    sim: &mut Simulation,
    rules: &RuleSet,
    grid: &PathGrid,
    gap: u64,
    charged: bool,
) {
    for _ in 0..60 {
        if sim.substrate.entities.get(gap).unwrap().gap_supercharged() == charged {
            return;
        }
        let commands = take_due_commands(&sim.session, &mut sim.pending_commands);
        run(sim, rules, grid, &commands);
    }
    panic!("the super-charge never became {charged}");
}

#[test]
fn a_retail_gap_generator_supercharges_and_discharges_through_its_unload() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let gagap = rules.object("GAGAP").unwrap();
    assert_eq!(
        (
            gagap.extra_power.output(),
            gagap.extra_power.drain(),
            gagap.gap_radius_in_cells,
            gagap.super_gap_radius_in_cells
        ),
        (0, 9000, 10, 10)
    );
    let (mut sim, grid, owner) = arena(rules);
    let gap = spawn(&mut sim, rules, "GAGAP", 16, 26);
    for x in [1, 6, 11, 16] {
        spawn(&mut sim, rules, "NANRCT", x, 2);
    }
    for _ in 0..4 {
        run(&mut sim, rules, &grid, &[]);
    }
    assert_eq!(totals(&sim, owner), (8000, 100));
    assert_eq!(
        gap_generator_self_action(
            &sim.substrate.entities,
            &sim.interner,
            &sim.power_states,
            gap,
            rules
        ),
        Some(false)
    );

    spawn(&mut sim, rules, "NANRCT", 21, 2);
    for _ in 0..4 {
        run(&mut sim, rules, &grid, &[]);
    }
    assert_eq!(totals(&sim, owner), (10000, 100));
    assert_eq!(
        gap_generator_self_action(
            &sim.substrate.entities,
            &sim.interner,
            &sim.power_states,
            gap,
            rules
        ),
        Some(true)
    );
    assert!(
        sim.substrate
            .entities
            .get(gap)
            .unwrap()
            .building
            .gap_generator
            .viewers()[&owner]
            .active(),
        "the operational generator holds its gap"
    );

    click(&mut sim, rules, &grid, owner, gap);
    run_until_charged(&mut sim, rules, &grid, gap, true);
    run(&mut sim, rules, &grid, &[]);
    assert_eq!(totals(&sim, owner), (10000, 9100));
    let deposit = sim
        .substrate
        .entities
        .get(gap)
        .unwrap()
        .building
        .gap_generator
        .viewers()[&owner];
    assert!(deposit.active());
    assert_eq!(deposit.radius(), 10, "SuperGapRadiusInCells");

    assert_eq!(
        gap_generator_self_action(
            &sim.substrate.entities,
            &sim.interner,
            &sim.power_states,
            gap,
            rules
        ),
        Some(true)
    );

    click(&mut sim, rules, &grid, owner, gap);
    run_until_charged(&mut sim, rules, &grid, gap, false);
    run(&mut sim, rules, &grid, &[]);
    assert_eq!(totals(&sim, owner), (10000, 100));
    assert!(
        sim.substrate
            .entities
            .get(gap)
            .unwrap()
            .building
            .gap_generator
            .viewers()[&owner]
            .active()
    );
}

fn charged_arena(rules: &RuleSet) -> (Simulation, PathGrid, InternedId, u64) {
    let (mut sim, grid, owner) = arena(rules);
    let gap = spawn(&mut sim, rules, "GAGAP", 16, 26);
    for x in [1, 6, 11, 16, 21] {
        spawn(&mut sim, rules, "NANRCT", x, 2);
    }
    for _ in 0..4 {
        run(&mut sim, rules, &grid, &[]);
    }
    click(&mut sim, rules, &grid, owner, gap);
    run_until_charged(&mut sim, rules, &grid, gap, true);
    run(&mut sim, rules, &grid, &[]);
    assert_eq!(totals(&sim, owner), (10000, 9100));
    (sim, grid, owner, gap)
}

#[test]
fn low_power_discharges_a_supercharged_gap_generator() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, grid, owner, gap) = charged_arena(rules);
    for x in 0..10 {
        spawn(&mut sim, rules, "GAGAP", 2 + 2 * x, 20);
    }
    run_until_charged(&mut sim, rules, &grid, gap, false);
    for _ in 0..4 {
        run(&mut sim, rules, &grid, &[]);
    }
    assert_eq!(totals(&sim, owner), (10000, 1100));
    let deposit = sim
        .substrate
        .entities
        .get(gap)
        .unwrap()
        .building
        .gap_generator
        .viewers()[&owner];
    assert!(deposit.active());
    assert_eq!(deposit.radius(), 10, "GapRadiusInCells");
}

#[test]
fn powering_off_keeps_the_supercharge_without_its_drain() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, grid, owner, gap) = charged_arena(rules);
    assert!(sim.go_building_offline(gap, rules, &mut FrameEffects::default()));
    for _ in 0..4 {
        run(&mut sim, rules, &grid, &[]);
    }
    let entity = sim.substrate.entities.get(gap).unwrap();
    assert!(!entity.building.gap_generator.viewers()[&owner].active());
    assert!(entity.gap_supercharged());
    assert_eq!(totals(&sim, owner), (10000, 0));

    let on = CommandEnvelope::new(
        owner,
        sim.session.tick(),
        Command::SetBuildingOnLine {
            entity_id: gap,
            on: true,
        },
    );
    run(&mut sim, rules, &grid, &[on]);
    for _ in 0..4 {
        run(&mut sim, rules, &grid, &[]);
    }
    let entity = sim.substrate.entities.get(gap).unwrap();
    assert!(entity.building_online());
    assert!(entity.gap_supercharged());
    assert!(entity.building.gap_generator.viewers()[&owner].active());
    assert_eq!(totals(&sim, owner), (10000, 9100));
}

#[test]
#[ignore = "slow; CI runs it"]
fn an_unpowered_gap_generator_unload_keeps_the_normal_radius_and_no_charge() {
    let patch = crate::rules::ini_parser::IniFile::from_str("[GAGAP]\nSuperGapRadiusInCells=15\n");
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&patch)
    else {
        return;
    };
    let rules = &retail.rules;
    let (mut sim, grid, owner) = arena(rules);
    let gap = spawn(&mut sim, rules, "GAGAP", 16, 26);
    for _ in 0..4 {
        run(&mut sim, rules, &grid, &[]);
    }
    assert_eq!(
        building_operational_state(
            &sim.substrate.entities,
            &sim.interner,
            &sim.power_states,
            sim.session.binary_frame(),
            gap,
            rules
        ),
        Some(false)
    );
    assert!(!sim.power_states[&owner].power_recheck_for_test());

    toggle_gap_supercharge(
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &sim.houses,
        &sim.reveal_viewers,
        &sim.resolved_terrain,
        &mut sim.power_states,
        gap,
        rules,
    );
    let entity = sim.substrate.entities.get(gap).unwrap();
    let deposit = entity.building.gap_generator.viewers()[&owner];
    assert_eq!((deposit.active(), deposit.radius()), (false, 10));
    assert!(!entity.gap_supercharged());
    assert!(!sim.power_states[&owner].power_recheck_for_test());

    for x in [1, 6, 11, 16, 21] {
        spawn(&mut sim, rules, "NANRCT", x, 2);
    }
    for _ in 0..4 {
        run(&mut sim, rules, &grid, &[]);
    }
    assert_eq!(
        building_operational_state(
            &sim.substrate.entities,
            &sim.interner,
            &sim.power_states,
            sim.session.binary_frame(),
            gap,
            rules
        ),
        Some(true)
    );
    toggle_gap_supercharge(
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &sim.houses,
        &sim.reveal_viewers,
        &sim.resolved_terrain,
        &mut sim.power_states,
        gap,
        rules,
    );
    let entity = sim.substrate.entities.get(gap).unwrap();
    let deposit = entity.building.gap_generator.viewers()[&owner];
    assert_eq!((deposit.active(), deposit.radius()), (true, 15));
    assert!(entity.gap_supercharged());
    assert!(sim.power_states[&owner].power_recheck_for_test());
}

#[test]
fn an_allied_current_house_without_the_gap_keeps_the_charge_through_the_outage() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    assert!(rules.general.ally_reveal, "retail AllyReveal=yes");
    let mut sim = Simulation::with_seed(0x454B9B);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    for (name, human) in [("Russians", false), ("Americans", true), ("British", false)] {
        let id = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(id, 0, None, human, 0, 10));
    }
    let owner = sim.interner.get("Russians").unwrap();
    let player = sim.interner.get("Americans").unwrap();
    sim.session.set_current_house_for_test(Some(player));
    let grid = crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    intern_rule_type_ids(&mut sim.interner, rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, rules);
    let spawn = |sim: &mut Simulation, kind: &str, rx: u16, ry: u16| {
        sim.spawn_object_at_height(kind, "Russians", rx, ry, 0, 0, rules)
            .unwrap_or_else(|| panic!("{kind} spawns"))
    };
    let gap = spawn(&mut sim, "GAGAP", 16, 26);
    for x in [1, 6, 11, 16, 21] {
        spawn(&mut sim, "NANRCT", x, 2);
    }
    for _ in 0..4 {
        run(&mut sim, rules, &grid, &[]);
    }

    assert!(
        (sim.apply_command_with_overlays(
            crate::sim::command::CommandSender::Player(None),
            "Russians",
            &Command::UnloadPassengers { transport_id: gap },
            rules,
            None,
            &mut FrameEffects::default(),
        ))
        .is_ok()
    );
    run_until_charged(&mut sim, rules, &grid, gap, true);
    run(&mut sim, rules, &grid, &[]);
    assert_eq!(totals(&sim, owner), (10000, 9100));
    let viewers = |sim: &Simulation| {
        sim.substrate
            .entities
            .get(gap)
            .unwrap()
            .building
            .gap_generator
            .viewers()
            .clone()
    };
    assert!(viewers(&sim)[&player].active(), "the human's copy starts 1");

    sim.make_ally(
        owner,
        player,
        rules,
        None,
        &mut FrameEffects::default(),
        false,
    );
    let deposits = viewers(&sim);
    assert!(!deposits.contains_key(&owner), "the AI owner has no copy");
    assert!(!deposits[&player].active(), "the new ally's copy stays 0");

    reset_shroud_for_owner(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.path_grid,
        &sim.resolved_terrain,
        &mut sim.native_allocated_cell_cursor,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        player,
        rules,
    );
    reveal_map_for_owner(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &mut sim.fog,
        &sim.house_alliances,
        &mut sim.houses,
        &sim.reveal_viewers,
        &sim.path_grid,
        &sim.resolved_terrain,
        &mut sim.native_allocated_cell_cursor,
        &mut sim.dirty_cells,
        &mut sim.power_states,
        &sim.trigger_runtime,
        player,
        rules,
    );
    assert!(!viewers(&sim)[&player].active());
    assert!(!sim.fog.is_cell_gap_fog(player, 16, 26));

    for x in 0..10 {
        spawn(&mut sim, "GAGAP", 2 + 2 * x, 20);
    }
    for _ in 0..8 {
        run(&mut sim, rules, &grid, &[]);
    }
    let entity = sim.substrate.entities.get(gap).unwrap();
    assert!(
        entity.gap_supercharged(),
        "native skirmish keeps the charge"
    );

    assert!(
        !entity.building.building_last_operational.is_operational(),
        "the outage ran the off edge"
    );
    assert_eq!(totals(&sim, owner), (10000, 10100));
}
