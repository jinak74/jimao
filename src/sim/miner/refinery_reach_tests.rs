use super::miner_system::find_docking_bay;
use super::pad_nudge_tests::{scene, scene_with_size, spawn};
use super::{CargoBale, MinerState, ResourceType};
use crate::rules::tiberium_type::TiberiumTypeId;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::tiberium::test_support::{overlay_registry_with_land, place_tiberium_on_map};
use crate::sim::world::Simulation;
use crate::sim::world::path_grid_snapshot;

fn pick(water: impl IntoIterator<Item = (u16, u16)>) -> Option<(Option<u64>, u64, u64)> {
    let (mut sim, rules, _) = scene()?;
    let near = spawn(&mut sim, &rules, "NAREFN", "Russians", 22, 10);
    let far = spawn(&mut sim, &rules, "NAREFN", "Russians", 4, 24);
    let miner = spawn(&mut sim, &rules, "HARV", "Russians", 14, 12);
    crate::sim::arena_fixture::flood(&mut sim, &rules, 40, water);
    *sim.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(40, 40));
    for y in 11..=13 {
        for x in 13..=15 {
            place_tiberium_on_map(&mut sim, (x, y), ResourceType::Ore, 5);
        }
    }
    assert!(sim.rebuild_dynamic_navigation(&rules));
    let found = find_docking_bay(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &mut sim.substrate,
        &sim.interner,
        &sim.production,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &mut sim.lifecycle_test_events,
        &sim.houses,
        sim.zone_grid.as_ref(),
        sim.resolved_terrain.as_ref(),
        &sim.ares_tunnels,
        &rules,
        miner,
        &rules.object("HARV").unwrap().dock,
        false,
        false,
    );
    Some((found, near, far))
}

#[test]
fn a_miner_skips_a_refinery_across_water() {
    let Some((found, _, far)) = pick((0..40).flat_map(|y| (18..=20).map(move |x| (x, y)))) else {
        return;
    };
    assert_eq!(found, Some(far));
}

#[test]
fn the_zone_gate_reads_the_refinerys_centre_cell() {
    let Some((found, _, far)) = pick([(24, 11)]) else {
        return;
    };
    assert_eq!(found, Some(far));
}

#[test]
fn an_extended_map_picks_the_true_nearest_refinery() {
    let Some((mut sim, rules, _)) = scene_with_size(300) else {
        return;
    };

    sim.session.set_map_width_for_test(600);
    sim.session.set_map_height_for_test(600);

    sim.set_playfield_bounds_for_test(Some(crate::map::playfield::PlayfieldBounds {
        base: 0,
        off_fc: -1000,
        off_100: -1000,
        off_104: 2000,
        off_108: 2000,
    }));
    let near = spawn(&mut sim, &rules, "NAREFN", "Russians", 20, 20);
    let _far = spawn(&mut sim, &rules, "NAREFN", "Russians", 235, 235);
    let miner = spawn(&mut sim, &rules, "HARV", "Russians", 5, 5);
    assert!(sim.rebuild_dynamic_navigation(&rules));
    let found = find_docking_bay(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &mut sim.substrate,
        &sim.interner,
        &sim.production,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &mut sim.lifecycle_test_events,
        &sim.houses,
        sim.zone_grid.as_ref(),
        sim.resolved_terrain.as_ref(),
        &sim.ares_tunnels,
        &rules,
        miner,
        &rules.object("HARV").unwrap().dock,
        false,
        false,
    );
    assert_eq!(found, Some(near));
}

#[test]
fn a_native_readable_map_keeps_the_original_wrapped_distance() {
    let Some((mut sim, rules, _)) = scene_with_size(256) else {
        return;
    };

    sim.session.set_map_width_for_test(512);
    sim.session.set_map_height_for_test(512);
    sim.set_playfield_bounds_for_test(Some(crate::map::playfield::PlayfieldBounds {
        base: 0,
        off_fc: -1000,
        off_100: -1000,
        off_104: 2000,
        off_108: 2000,
    }));
    let _near = spawn(&mut sim, &rules, "NAREFN", "Russians", 20, 20);
    let far = spawn(&mut sim, &rules, "NAREFN", "Russians", 251, 251);
    let miner = spawn(&mut sim, &rules, "HARV", "Russians", 5, 5);
    assert!(sim.rebuild_dynamic_navigation(&rules));
    let found = find_docking_bay(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &mut sim.substrate,
        &sim.interner,
        &sim.production,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &mut sim.lifecycle_test_events,
        &sim.houses,
        sim.zone_grid.as_ref(),
        sim.resolved_terrain.as_ref(),
        &sim.ares_tunnels,
        &rules,
        miner,
        &rules.object("HARV").unwrap().dock,
        false,
        false,
    );
    assert_eq!(found, Some(far));
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_512_map_war_miner_returns_to_the_near_refinery_and_deposits() {
    let Some((mut sim, rules, grid)) = scene_with_size(300) else {
        return;
    };

    sim.session.set_map_width_for_test(1024);
    sim.session.set_map_height_for_test(1024);
    sim.set_playfield_bounds_for_test(Some(crate::map::playfield::PlayfieldBounds {
        base: 0,
        off_fc: -1000,
        off_100: -1000,
        off_104: 2000,
        off_108: 2000,
    }));
    *sim.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(300, 300));
    let near = spawn(&mut sim, &rules, "NAREFN", "Americans", 20, 20);
    let far = spawn(&mut sim, &rules, "NAREFN", "Americans", 196, 196);
    let pad = crate::sim::radio::receive::dock_pad_cell(20, 20);
    let miner = spawn(&mut sim, &rules, "HARV", "Americans", pad.0, pad.1);
    assert_eq!(
        find_docking_bay(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &sim.interner,
            &sim.production,
            &sim.terrain_objects,
            &sim.session,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &sim.houses,
            sim.zone_grid.as_ref(),
            sim.resolved_terrain.as_ref(),
            &sim.ares_tunnels,
            &rules,
            miner,
            &rules.object("HARV").unwrap().dock,
            false,
            false
        ),
        Some(near),
        "the return pass picks the refinery beside the miner, not the far one"
    );
    let _ =
        sim.substrate
            .mission_assign_exact(miner, MissionId::from_known(MissionType::Harvest), 100);
    arm_full_ore_return(&mut sim, miner, &rules);
    let credits_before = crate::sim::production::credits_for_owner(&sim, "Americans");

    let mut contacted_near = false;
    let mut deposited_at = None;
    for tick in 0..900u32 {
        let commands = sim.take_due_commands();
        sim.advance_tick(
            &commands,
            Some(&rules),
            Some(&grid),
            Some(overlay_registry_with_land()),
            33,
        );
        let entity = sim.substrate.entities.get(miner).expect("miner");
        contacted_near |= entity.seldom.radio_contacts.contains(near);
        assert!(
            !entity.seldom.radio_contacts.contains(far),
            "the miner contacted the far refinery at tick {tick}"
        );
        if entity.miner().expect("miner component").cargo.is_empty() {
            deposited_at = Some(tick);
            break;
        }
    }
    let deposited_at = deposited_at.expect("the miner docks with the near refinery and unloads");
    assert!(
        contacted_near,
        "the return pass never HELLOed the near refinery"
    );
    let paid = crate::sim::production::credits_for_owner(&sim, "Americans") - credits_before;
    let capacity = sim
        .substrate
        .entities
        .get(miner)
        .and_then(|entity| entity.miner())
        .expect("miner component")
        .capacity_bales;
    assert_eq!(
        paid,
        rules
            .tiberium_types
            .get(TiberiumTypeId(0))
            .expect("first Tiberium type")
            .value
            * i32::from(capacity),
        "the whole hold is paid at the near refinery (deposited on tick {deposited_at})"
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_512_map_chrono_miner_warps_to_the_near_refinery_and_deposits() {
    let Some((mut sim, rules, _)) = scene_with_size(300) else {
        return;
    };
    sim.session.set_map_width_for_test(1024);
    sim.session.set_map_height_for_test(1024);
    sim.set_playfield_bounds_for_test(Some(crate::map::playfield::PlayfieldBounds {
        base: 0,
        off_fc: -1000,
        off_100: -1000,
        off_104: 2000,
        off_108: 2000,
    }));
    *sim.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(300, 300));
    let near = spawn(&mut sim, &rules, "NAREFN", "Americans", 20, 20);
    let _far = spawn(&mut sim, &rules, "NAREFN", "Americans", 196, 196);
    let pad = crate::sim::radio::receive::dock_pad_cell(20, 20);
    let miner = spawn(&mut sim, &rules, "CMIN", "Americans", 43, 43);
    assert_eq!(
        find_docking_bay(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &sim.interner,
            &sim.production,
            &sim.terrain_objects,
            &sim.session,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &sim.houses,
            sim.zone_grid.as_ref(),
            sim.resolved_terrain.as_ref(),
            &sim.ares_tunnels,
            &rules,
            miner,
            &rules.object("CMIN").unwrap().dock,
            false,
            false
        ),
        Some(near),
        "the Chrono return pass picks the refinery beside it, not the far one"
    );
    let _ =
        sim.substrate
            .mission_assign_exact(miner, MissionId::from_known(MissionType::Harvest), 100);
    arm_full_ore_return(&mut sim, miner, &rules);
    assert!(sim.rebuild_dynamic_navigation(&rules));
    let grid = path_grid_snapshot(&sim.path_grid)
        .map(|grid| (*grid).clone())
        .expect("navigation grid");

    let credits_before = crate::sim::production::credits_for_owner(&sim, "Americans");
    let mut warped = false;
    let mut deposited = false;
    for _ in 0..1200u32 {
        let sounds_before = sim.sound_events.len();
        let commands = sim.take_due_commands();
        sim.advance_tick(
            &commands,
            Some(&rules),
            Some(&grid),
            Some(overlay_registry_with_land()),
            33,
        );
        for event in &sim.sound_events[sounds_before..] {
            if let crate::sim::world::SimSoundEvent::ChronoTeleport { world, .. } = event {
                let (rx, ry, ..) = world.to_cell_sub_z();
                warped |= (rx, ry) == pad;
            }
        }
        let entity = sim.substrate.entities.get(miner).expect("miner");
        if entity.miner().expect("miner component").cargo.is_empty() {
            deposited = true;
            break;
        }
    }
    assert!(
        warped,
        "the dock's MOVE_HERE warps the Chrono Miner onto the pad"
    );
    assert!(deposited, "the warped Chrono Miner unloads its hold");
    let paid = crate::sim::production::credits_for_owner(&sim, "Americans") - credits_before;
    let capacity = sim
        .substrate
        .entities
        .get(miner)
        .and_then(|entity| entity.miner())
        .expect("miner component")
        .capacity_bales;
    assert_eq!(
        paid,
        rules
            .tiberium_types
            .get(TiberiumTypeId(0))
            .expect("first Tiberium type")
            .value
            * i32::from(capacity),
        "the whole hold is paid at the near refinery"
    );
}

fn arm_full_ore_return(sim: &mut Simulation, miner: u64, rules: &crate::rules::ruleset::RuleSet) {
    let capacity = sim
        .substrate
        .entities
        .get(miner)
        .and_then(|entity| entity.miner())
        .expect("miner component")
        .capacity_bales;
    let bales = (0..capacity)
        .map(|_| {
            CargoBale::of_type(TiberiumTypeId(0), ResourceType::Ore, rules)
                .expect("rules list the first Tiberium type")
        })
        .collect();
    sim.substrate
        .update_miner(miner, |record| record.cargo = bales);
    let entity = sim.substrate.entities.get_mut(miner).expect("miner");
    entity
        .mission
        .set_handler_state(MinerState::ReturnToRefinery.cursor());
}
