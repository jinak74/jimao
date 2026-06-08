use super::*;
use crate::sim::world::FrameEffects;
use crate::sim::world::gap_generator::building_operational_state;

fn world() -> Option<(RuleSet, Simulation)> {
    let rules = crate::rules::retail_ini_fixture::retail_battle_rules()?.rules;
    let (rules, mut sim, _) = super::reveal_to_all_tests::world_on(rules);
    sim.spawn_object("MTNK", "Americans", 50, 50, 0, &rules)
        .unwrap();
    sim.spawn_object("NAPOWR", "Russians", 45, 45, 0, &rules)
        .unwrap();
    Some((rules, sim))
}

fn walks(setup: impl Fn(&RuleSet, &mut Simulation)) -> Option<(usize, usize)> {
    let run = |every| {
        let (rules, mut sim) = world()?;
        setup(&rules, &mut sim);
        WALK_EVERY_MAP.set(every);
        let ((), calls) = trace_reveal_calls(|| {
            sim.computer_paranoid(&rules, None, &mut FrameEffects::default())
        });
        WALK_EVERY_MAP.set(false);
        assert_eq!(
            sim.house_alliances().as_map().len(),
            2,
            "each computer allied the other"
        );
        Some((
            sim.state_hash(),
            calls.walks.len() + calls.border_scans.len(),
        ))
    };
    let (every, every_walks) = run(true)?;
    let (hash, walks) = run(false)?;
    assert_eq!(hash, every);
    Some((walks, every_walks))
}

#[test]
fn paranoid_skips_settled_maps_around_a_gap_generator() {
    let Some((walks, every)) = walks(|rules, sim| {
        let gap = sim
            .spawn_object("GAGAP", "Russians", 48, 45, 0, rules)
            .unwrap();
        crate::sim::power_system::tick_power_states(
            &mut sim.power_states,
            &mut sim.substrate.entities,
            rules,
            &sim.interner,
            sim.session.binary_frame(),
        );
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
    }) else {
        return;
    };
    assert!(walks < every, "{walks} of {every} walks");
}

#[test]
fn paranoid_counts_reveal_to_all_sight_in_every_bracket() {
    let Some((walks, every)) = walks(|rules, sim| {
        sim.spawn_object("NAIRON", "Russians", 48, 45, 0, rules)
            .unwrap();
    }) else {
        return;
    };
    assert_eq!(walks, every);
}

#[test]
fn paranoid_leaves_a_held_dummy_cell_where_native_does() {
    walks(|rules, sim| {

        let terrain = sim.resolved_terrain.as_mut().unwrap();
        let diamond: Vec<_> = terrain
            .native_cell_iterator(64)
            .map(|cell| (cell.rx, cell.ry))
            .collect();
        terrain.test_set_native_allocated_cells(&diamond);

        let tank = sim.with_object_placement_scope(|sim| {
            sim.spawn_object("NAPOWR", "Russians", 40, 98, 0, rules)
                .unwrap();
            sim.spawn_object("MTNK", "Americans", 98, 40, 0, rules)
                .unwrap()
        });
        let target = Some(crate::sim::combat::TargetKind::Cell(200, 200));
        let entity = sim.substrate.entities.get_mut(tank).unwrap();
        entity.attack_target.set_for_test(target);
    });
}

#[test]
fn paranoid_under_fog_of_war_matches_every_map() {
    walks(|_, sim| sim.session.game_options_mut_for_test().fog_of_war = true);
}
