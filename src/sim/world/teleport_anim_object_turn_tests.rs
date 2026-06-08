use super::*;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::cell_neighbors::foot_neighbors_after_unlimbo;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_threat::spatial_threat_after_unlimbo;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::teleport_movement::{TeleportPhase, TeleportState};
use crate::sim::world::FrameEffects;
use crate::sim::world::common_raw_test_terrain_cell;
use crate::sim::world::lifecycle::lose_projectile_targets;
use crate::sim::world::sim_object_admission::admit_projectile;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::sim::world::sim_state_access::retain_process_state_for_load;
use crate::sim::world::sim_state_access::rng_state;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_state_access::set_next_stable_object_id_for_test;
use crate::util::save_codec;

fn rules(bind_warp_art: bool) -> RuleSet {
    rules_with(bind_warp_art, "")
}

fn rules_with(bind_warp_art: bool, extra: &str) -> RuleSet {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nWarpOut=WARPOUT\n\n[InfantryTypes]\n0=CLEG\n\n\
         [VehicleTypes]\n0=CMON\n\n\
         [CLEG]\nStrength=100\nSpeed=4\nSensorsSight=1\nSpeedType=Foot\nMovementZone=Infantry\n\n\
         [CMON]\nStrength=100\nSpeed=4\nSensorsSight=1\n\n[Clear]\nFoot=100%\n{extra}",
    )))
    .unwrap();
    let mut art = ArtRegistry::from_ini(&IniFile::from_str(
        "[WARPOUT]\nFlat=yes\nTranslucent=yes\nRate=120\n",
    ));
    if bind_warp_art {
        art.bind_anim_frame_count_for_test("WARPOUT", 13);
    }
    rules.replace_art_registry_for_test(art);
    rules
}

fn install_destination_cells(sim: &mut Simulation, rules: &RuleSet) {
    let speed_costs = rules
        .terrain_rules
        .semantics_for_land_type(crate::rules::terrain_rules::LandType::Clear.as_index())
        .unwrap()
        .speed_costs;
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.resolved_terrain,
        &mut sim.shared_cell_dummy,
        &mut sim.real_cell_bridge_flags_0x1180,
        &mut sim.dynamic_terrain_cells,
        &mut sim.ice_cracks,
        ResolvedTerrainGrid::from_cells(
            32,
            32,
            (0..32)
                .flat_map(|y| {
                    (0..32).map(move |x| crate::map::resolved_terrain::ResolvedTerrainCell {
                        speed_costs,
                        base_speed_costs: speed_costs,
                        ..common_raw_test_terrain_cell(x, y, 2, false)
                    })
                })
                .collect(),
        ),
    );
    *sim.playfield_bounds = Some(
        crate::map::playfield::PlayfieldBounds::from_normalized_local_size(32, -32, -32, 64, 64),
    );
    *sim.playfield_size_height = Some(32);

    spatial_threat_after_unlimbo(
        &mut sim.substrate.entities,
        &sim.interner,
        &sim.house_alliances,
        &mut sim.houses,
        sim.resolved_terrain.as_ref(),
        1,
        rules,
        None,
    );
    foot_neighbors_after_unlimbo(
        &mut sim.substrate,
        &sim.interner,
        &sim.resolved_terrain,
        &mut sim.overlay_grid,
        1,
        rules,
    );
}

fn relocating_legionnaire(target: (u16, u16)) -> Simulation {
    relocating_owner(EntityCategory::Infantry, "CLEG", target)
}

fn relocating_chrono_unit(target: (u16, u16)) -> Simulation {
    relocating_owner(EntityCategory::Unit, "CMON", target)
}

fn relocating_owner(category: EntityCategory, type_name: &str, target: (u16, u16)) -> Simulation {
    let mut sim = Simulation::with_seed(0);
    sim.fog.set_width_for_test(32);
    sim.fog.set_height_for_test(32);

    let mut entity = GameEntity::new_at_frame_zero_for_test(
        1,
        5,
        5,
        2,
        0,
        sim.intern("Americans"),
        crate::sim::combat::Health::new(100),
        sim.intern(type_name),
        category,
        0,
        5,
        category == EntityCategory::Unit,
    );

    if category == EntityCategory::Infantry {
        entity
            .position
            .set_sub_x_for_test(crate::util::lepton::CELL_CENTER_LEPTON);
        entity
            .position
            .set_sub_y_for_test(crate::util::lepton::CELL_CENTER_LEPTON);
        entity.set_sub_cell(Some(0));
    }
    entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Teleport));
    entity.install_teleport_state_for_test(Some(TeleportState::for_test(
        TeleportPhase::Relocate,
        target.0,
        target.1,
        0,
    )));
    sim.substrate.entities.insert(entity);
    set_next_stable_object_id_for_test(&mut sim.substrate.next_stable_object_id, 2);
    assert!(matches!(
        sim.reveal(1),
        super::super::RevealOutcome::Revealed { .. }
    ));
    sim
}

#[test]
fn relocation_constructs_departure_and_arrival_warp_anims_in_the_mover_turn() {
    let rules = rules(true);
    let mut sim = relocating_legionnaire((8, 9));
    let warp_out = sim.intern("WARPOUT");

    sim.advance_live_object_turn(1, &rules, &mut techno_ai::ObjectAiCtx::default())
        .unwrap();

    let anims: Vec<_> = sim
        .substrate
        .anims
        .iter()
        .map(|(_, anim)| anim)
        .filter(|anim| anim.type_id() == warp_out)
        .collect();
    assert_eq!(anims.len(), 2, "one at the origin, one at the destination");
    let mut cells: Vec<_> = anims
        .iter()
        .map(|anim| {
            let (rx, ry, _, _, z) = anim.world_coord().to_cell_sub_z();
            (rx, ry, z)
        })
        .collect();
    cells.sort_unstable();

    assert_eq!(cells, vec![(5, 5, 2), (8, 9, 0)]);
    for anim in &anims {
        assert_eq!(anim.draw_flags(), 0x600);
        assert_eq!(anim.z_adjust(), 0);
        assert_eq!(anim.runtime().delay_remaining, 0);
        assert_eq!(
            anim.runtime().rate_reload,
            crate::rules::art_data::art_rate_to_logic_frames(120),
            "the art section's own Rate=, through the one AnimType rule"
        );
    }
}

#[test]
fn teleport_without_relocation_keeps_incoming_bullet_target() {
    use crate::sim::projectile::ProjectileTarget;
    let rules = rules(false);
    for post_warp in [false, true] {
        let mut sim = relocating_legionnaire(if post_warp { (8, 9) } else { (5, 5) });
        install_destination_cells(&mut sim, &rules);
        let mut state = TeleportState::for_test(
            if post_warp {
                TeleportPhase::ChronoDelay
            } else {
                TeleportPhase::Relocate
            },
            8,
            9,
            10,
        );
        if !post_warp {

            state.set_destination_for_test(
                crate::sim::movement::ground_pose::position_world_coord(
                    &sim.substrate.entities.get(1).unwrap().position,
                ),
            );
        }
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .install_teleport_state_for_test(Some(state));
        let mut shot = super::super::lifecycle_tests::gsi_05_02_projectile(1, None);
        shot.target = ProjectileTarget::Entity(1);
        sim.projectiles.spawn(99, shot);
        let expected = sim.projectiles.get(99).unwrap().clone();

        sim.advance_live_object_turn(1, &rules, &mut techno_ai::ObjectAiCtx::default())
            .unwrap();

        assert_eq!(sim.projectiles.get(99), Some(&expected));
    }
}

#[test]
fn teleport_object_turn_moves_retained_foot_neighbor_counts() {
    use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_flat_cell};
    use crate::sim::overlay_grid::OverlayGrid;
    let rules = rules(false);
    let mut sim = relocating_legionnaire((8, 9));
    *sim.resolved_terrain = Some(ResolvedTerrainGrid::from_cells(
        32,
        32,
        (0..32)
            .flat_map(|y| (0..32).map(move |x| test_flat_cell(x, y)))
            .collect(),
    ));
    *sim.overlay_grid = Some(OverlayGrid::new(32, 32));

    spatial_threat_after_unlimbo(
        &mut sim.substrate.entities,
        &sim.interner,
        &sim.house_alliances,
        &mut sim.houses,
        sim.resolved_terrain.as_ref(),
        1,
        &rules,
        None,
    );
    assert!(
        sim.substrate
            .entities
            .get(1)
            .unwrap()
            .cached_spatial_threat()
            .is_some()
    );
    foot_neighbors_after_unlimbo(
        &mut sim.substrate,
        &sim.interner,
        &sim.resolved_terrain,
        &mut sim.overlay_grid,
        1,
        &rules,
    );
    sim.advance_live_object_turn(1, &rules, &mut techno_ai::ObjectAiCtx::default())
        .unwrap();
    let plane = sim
        .overlay_grid
        .as_ref()
        .unwrap()
        .retained_neighbor_counts();
    assert_eq!(plane.iter().map(|v| u32::from(*v)).sum::<u32>(), 8);
    assert_eq!(plane[4 * 32 + 4], 0, "released origin neighbors");
    assert_eq!(
        plane[8 * 32 + 7],
        1,
        "destination neighbors see the retained update"
    );
    sim.techno_limbo(1);
    assert!(
        sim.overlay_grid
            .as_ref()
            .unwrap()
            .retained_neighbor_counts()
            .iter()
            .all(|v| *v == 0),
        "Limbo removes the destination source saved by Teleport's callback"
    );
}

fn raw_bits(sim: &Simulation, cell: (u16, u16)) -> u8 {
    use crate::sim::movement::locomotor::MovementLayer;
    use crate::sim::occupancy::RawCellKey;
    sim.substrate
        .raw_cell_occupation
        .bits_at(RawCellKey::Real(cell.0, cell.1), MovementLayer::Ground)
}

#[test]
fn warp_moves_a_units_occupation_through_the_mark_pair() {
    let rules = rules(false);
    let mut sim = relocating_chrono_unit((8, 9));
    assert_ne!(raw_bits(&sim, (5, 5)) & 0x20, 0);

    sim.advance_live_object_turn(1, &rules, &mut techno_ai::ObjectAiCtx::default())
        .unwrap();

    assert_eq!(raw_bits(&sim, (5, 5)) & 0x20, 0);
    assert_ne!(raw_bits(&sim, (8, 9)) & 0x20, 0);
    assert!(!sim.substrate.occupancy.contains_entity(5, 5, 1));
    assert!(sim.substrate.occupancy.contains_entity(8, 9, 1));
}

#[test]
fn a_warp_arrival_skips_the_units_own_cell_arm() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=CMON\n[CMON]\nStrength=100\nSpeed=4\nSensorsSight=1\n\
         [Clear]\nFoot=100%\n[CombatDamage]\nC4Warhead=Super\n[Warheads]\n0=Super\n\
         [Super]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    let mut sim = relocating_chrono_unit((8, 9));
    install_destination_cells(&mut sim, &rules);
    let zero = Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO);
    let terrain = sim.resolved_terrain.as_mut().unwrap();
    terrain.cell_mut_for_test(8, 9).unwrap().speed_costs =
        crate::rules::terrain_rules::SpeedCostProfile {
            foot: zero,
            track: zero,
            wheel: zero,
            float: zero,
            amphibious: zero,
            float_beach: zero,
            hover: zero,
            winged: zero,
        };

    sim.advance_live_object_turn(1, &rules, &mut techno_ai::ObjectAiCtx::default())
        .unwrap();

    let unit = sim.substrate.entities.get(1).unwrap();
    assert_eq!((unit.position.rx(), unit.position.ry()), (8, 9));
    assert_eq!(unit.health.current(), 100);
    assert!(sim.combat_light_requests.as_slice().is_empty());
    assert_eq!(
        crate::sim::movement::motion_query::is_moving(unit),
        Some(false)
    );
}

#[test]
fn warp_moves_an_infantrymans_list_entry_and_leaves_his_raw_bit() {
    let rules = rules(false);
    let mut sim = relocating_legionnaire((8, 9));
    let origin_bits = raw_bits(&sim, (5, 5));
    assert_ne!(origin_bits, 0);
    assert_eq!(raw_bits(&sim, (8, 9)), 0);

    sim.advance_live_object_turn(1, &rules, &mut techno_ai::ObjectAiCtx::default())
        .unwrap();

    assert_eq!(raw_bits(&sim, (5, 5)), origin_bits, "the origin keeps it");
    assert_eq!(raw_bits(&sim, (8, 9)), 0, "the destination gets none");
    assert!(!sim.substrate.occupancy.contains_entity(5, 5, 1));
    assert!(sim.substrate.occupancy.contains_entity(8, 9, 1));
}

#[test]
fn the_warp_restores_its_attackers_suspended_missions() {
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};

    let rules = rules(false);
    let mut sim = relocating_legionnaire((8, 9));
    let mut attacker = GameEntity::test_default(2, "CMON", "Russians", 4, 5);
    attacker
        .attack_target
        .set_for_test(Some(crate::sim::combat::TargetKind::Entity(1)));
    attacker
        .passive_scan
        .set_passively_acquired_target_for_test(true);
    attacker.mission.apply_test_fixture(MissionTestFixture {
        current: MissionId::from_known(MissionType::Attack),
        suspended: MissionId::from_known(MissionType::Guard),
        queued: MissionId::NONE,
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: 0,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::at_frame(0),
    });
    sim.substrate.entities.insert(attacker);

    sim.advance_live_object_turn(1, &rules, &mut techno_ai::ObjectAiCtx::default())
        .unwrap();

    let attacker = sim.substrate.entities.get(2).unwrap();
    assert!(attacker.attack_target.target().is_none());
    assert!(!attacker.passive_scan.acquired());
    assert_eq!(
        attacker.mission.current(),
        MissionId::from_known(MissionType::Guard)
    );
    assert_eq!(attacker.mission.suspended(), MissionId::NONE);
}

#[test]
fn a_restored_destination_warps_at_the_teleport_process_entry() {
    use crate::sim::components::NavTargetRef;
    use crate::sim::mission::concrete_effects::represented_assign_destination;
    let rules = rules(false);
    let mut sim = relocating_legionnaire((8, 9));
    install_destination_cells(&mut sim, &rules);
    let mover = sim.substrate.entities.get_mut(1).unwrap();
    mover.install_teleport_state_for_test(None);
    represented_assign_destination(mover, Some(NavTargetRef::cell(8, 9)));
    mover
        .navigation
        .set_pending_destination_setter_for_test(true);

    sim.advance_live_object_turn(1, &rules, &mut techno_ai::ObjectAiCtx::default())
        .unwrap();

    let mover = sim.substrate.entities.get(1).unwrap();
    assert_eq!((mover.position.rx(), mover.position.ry()), (8, 9));
    assert!(!mover.navigation.pending_destination_setter());
    assert!(crate::sim::movement::motion_query::is_moving(&mover) != Some(true));
}

#[test]
fn restoration_callbacks_forward_overlay_inputs_before_any_destination_write() {
    use crate::sim::components::NavTargetRef;
    use crate::sim::mission::authority::MissionAuthorityError;
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};

    let rules = rules(false);
    let overlay_rules = rules_with(
        false,
        "[OverlayTypes]\n0=RESTORE_OVERLAY\n[RESTORE_OVERLAY]\nLand=Clear\n",
    );
    let overlay = overlay_rules
        .overlay_registry()
        .id_for_name("RESTORE_OVERLAY")
        .unwrap();
    let destination = NavTargetRef::cell(12, 7);

    let mut sim = relocating_legionnaire((8, 9));
    install_destination_cells(&mut sim, &rules);
    let mover = sim.substrate.entities.get_mut(1).unwrap();
    mover.install_teleport_state_for_test(None);
    mover.mission.apply_test_fixture(MissionTestFixture {
        current: MissionId::from_known(MissionType::Attack),
        suspended: MissionId::from_known(MissionType::Move),
        queued: MissionId::NONE,
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: 0,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::at_frame(0),
    });
    mover
        .navigation
        .set_nav_com_for_test(Some(NavTargetRef::cell(8, 9)));
    mover
        .navigation
        .set_suspended_nav_com_for_test(Some(destination));

    let mut overlays = crate::sim::overlay_grid::OverlayGrid::new(32, 32);
    overlays.place_overlay(12, 7, overlay, 0);
    *sim.overlay_grid = Some(overlays);
    let before = (
        save_codec::serialize(sim.substrate.entities.get(1).unwrap()).unwrap(),
        save_codec::serialize(&sim.substrate.raw_cell_occupation).unwrap(),
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
    );

    let result =
        sim.mission_restore_represented(1, &rules, &mut crate::sim::world::FrameEffects::default());
    assert!(matches!(
        result,
        Err(MissionAuthorityError::AuthorityUnavailable(_))
    ));
    assert_eq!(
        (
            save_codec::serialize(sim.substrate.entities.get(1).unwrap()).unwrap(),
            save_codec::serialize(&sim.substrate.raw_cell_occupation).unwrap(),
            rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        ),
        before,
        "unavailable inputs refuse before the Restore transaction"
    );

    let result = sim.mission_restore_represented(
        1,
        &overlay_rules,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(result.unwrap());
    let mover = sim.substrate.entities.get(1).unwrap();
    assert_eq!(mover.mission.current().known(), Some(MissionType::Move));
    assert_eq!(mover.mission.suspended(), MissionId::NONE);
    assert_eq!(mover.navigation.nav_com(), Some(destination));
    assert_eq!(
        crate::sim::movement::motion_query::is_moving(mover),
        Some(true)
    );
    assert_eq!(mover.teleport_state().unwrap().target_cell(), Some((12, 7)));
    assert_eq!((mover.position.rx(), mover.position.ry()), (5, 5));
    assert_ne!(raw_bits(&sim, (12, 7)), 0, "the restored Cell is reserved");
}

#[test]
fn an_armed_warp_waits_while_a_drive_piggyback_is_active() {
    let rules = rules(false);
    let mut sim = relocating_chrono_unit((8, 9));
    let locomotor = sim
        .substrate
        .entities
        .get_mut(1)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap();
    assert!(locomotor.begin_piggyback(LocomotorKind::Drive, 0));

    sim.advance_live_object_turn(1, &rules, &mut techno_ai::ObjectAiCtx::default())
        .unwrap();
    let mover = sim.substrate.entities.get_mut(1).unwrap();
    assert_eq!((mover.position.rx(), mover.position.ry()), (5, 5));
    assert_eq!(
        mover.teleport_state().map(|state| state.phase()),
        Some(TeleportPhase::Relocate)
    );

    let locomotor = mover.locomotor.as_mut().unwrap();
    if locomotor.active_kind() == LocomotorKind::Drive {
        assert!(locomotor.end_piggyback().is_some());
    }
    sim.advance_live_object_turn(1, &rules, &mut techno_ai::ObjectAiCtx::default())
        .unwrap();
    let mover = sim.substrate.entities.get(1).unwrap();
    assert_eq!((mover.position.rx(), mover.position.ry()), (8, 9));
}
