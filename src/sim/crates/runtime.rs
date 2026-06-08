use crate::rules::crate_rules::CrateRules;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::rule_policy::AuthoredCratePolicy;
use crate::rules::ruleset::RuleSet;
use crate::sim::overlay_mark_host::RuntimeOverlayError;
use crate::sim::world::Simulation;

use super::state::CRATE_SLOT_CAPACITY;
use super::{
    CrateMarkCellRef, ForcedPostPrecheckFailure, OneCrateResult, place_one_random_crate,
    resolve_crate_mark_cell,
};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::crates::CrateAuthority;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::crate_slot_updates;
use crate::sim::world::map_cell_in_bounds;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct CrateRegeneration {

    pub expired: u32,

    pub accepted: u32,

    pub visible: u32,
}

fn remove_crate_overlay_from_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    rules: &RuleSet,
    registry: &OverlayTypeRegistry,
    cell: (i16, i16),
) -> bool {
    if !map_cell_in_bounds(playfield_bounds, playfield_size_height, cell) {
        return false;
    }
    let cell_ref = resolve_crate_mark_cell(
        playfield_bounds,
        playfield_size_height,
        terrain,
        shared_cell_dummy,
        overlay_grid.as_ref(),
        cell,
    );
    let overlay_id = match &cell_ref {
        CrateMarkCellRef::Real(rx, ry) => overlay_grid
            .as_ref()
            .and_then(|grid| grid.cell(*rx, *ry).overlay_id),
        CrateMarkCellRef::Dummy(dummy) => dummy.overlay_fields().0,
    };
    let Some(overlay_id) = overlay_id else {
        return false;
    };
    if !is_live_crate_image(&rules.crate_rules, registry, overlay_id) {
        return false;
    }
    clear_crate_overlay_fields(overlay_grid, cell_ref)
}

fn clear_crate_overlay_fields(
    overlay_grid: &mut Option<OverlayGrid>,
    cell_ref: CrateMarkCellRef,
) -> bool {
    match cell_ref {
        CrateMarkCellRef::Real(rx, ry) => overlay_grid
            .as_mut()
            .is_some_and(|grid| grid.clear_crate_mark_fields(rx, ry)),
        CrateMarkCellRef::Dummy(dummy) => {
            dummy.set_overlay_fields(None, 0);
            true
        }
    }
}

pub(super) fn remove_pickup_crate(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    session: &ScenarioSession,
    rng: &mut SimRng,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    crate_authority: &mut CrateAuthority,
    rules: &RuleSet,
    registry: &OverlayTypeRegistry,
    cell: (i16, i16),
) -> bool {
    let policy = session.rule_policy();
    if policy.uses_match_crates() {
        if let Some(index) = crate_authority
            .slots()
            .iter()
            .position(|slot| !slot.is_empty() && (slot.cell_x, slot.cell_y) == cell)
        {
            return clear_crate_slot(
                playfield_bounds,
                playfield_size_height,
                rng,
                terrain,
                shared_cell_dummy,
                overlay_grid,
                crate_authority,
                rules,
                registry,
                index,
                session.binary_frame() as i32,
            );
        }
        if policy.crates() == AuthoredCratePolicy::Skip {
            return false;
        }
    }
    let cell_ref = resolve_crate_mark_cell(
        playfield_bounds,
        playfield_size_height,
        terrain,
        shared_cell_dummy,
        overlay_grid.as_ref(),
        cell,
    );
    let overlay_id = match &cell_ref {
        CrateMarkCellRef::Real(rx, ry) => overlay_grid
            .as_ref()
            .and_then(|grid| grid.cell(*rx, *ry).overlay_id),
        CrateMarkCellRef::Dummy(dummy) => dummy.overlay_fields().0,
    };
    if !overlay_id
        .and_then(|id| registry.flags(id))
        .is_some_and(|flags| flags.crate_type)
    {
        return false;
    }
    clear_crate_overlay_fields(&mut *overlay_grid, cell_ref)
}

fn is_live_crate_image(rules: &CrateRules, registry: &OverlayTypeRegistry, overlay_id: u8) -> bool {
    [
        rules.wood_crate_img.as_deref(),
        rules.crate_img.as_deref(),
        rules.water_crate_img.as_deref(),
    ]
    .into_iter()
    .flatten()
    .filter_map(|name| registry.id_for_name(name))
    .any(|id| id == overlay_id)
}

fn clear_crate_slot(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    rng: &mut SimRng,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    crate_authority: &mut CrateAuthority,
    rules: &RuleSet,
    registry: &OverlayTypeRegistry,
    slot_index: usize,
    current_frame: i32,
) -> bool {
    let slot = crate_authority.slots()[slot_index];
    if slot.is_empty() {
        return false;
    }
    let _ = remove_crate_overlay_from_cell(
        playfield_bounds,
        playfield_size_height,
        terrain,
        shared_cell_dummy,
        &mut *overlay_grid,
        rules,
        registry,
        (slot.cell_x, slot.cell_y),
    );
    crate_slot_updates(&mut *rng, &mut *crate_authority)
        .clear_and_preserve_timer(slot_index, current_frame);
    true
}

pub(crate) fn tick_crate_regeneration(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: &OverlayTypeRegistry,
) -> Result<CrateRegeneration, RuntimeOverlayError> {
    let mut result = CrateRegeneration::default();
    if !sim.session.rule_policy().uses_match_crates() || !sim.session.game_options().crates {
        return Ok(result);
    }
    let current_frame = sim.session.binary_frame() as i32;
    for index in 0..CRATE_SLOT_CAPACITY {

        let slot = sim.crate_authority().slots()[index];

        if slot.is_empty() || !slot.timer().expired(current_frame) {
            continue;
        }
        result.expired = result.expired.wrapping_add(1);
        clear_crate_slot(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.scenario_rng,
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.crate_authority,
            rules,
            overlay_registry,
            index,
            current_frame,
        );
        match place_one_random_crate(
            sim,
            rules,
            overlay_registry,
            ForcedPostPrecheckFailure::None,
        )? {
            OneCrateResult::HardRejected => {}
            OneCrateResult::AcceptedGhost => result.accepted = result.accepted.wrapping_add(1),
            OneCrateResult::AcceptedVisible => {
                result.accepted = result.accepted.wrapping_add(1);
                result.visible = result.visible.wrapping_add(1);
            }
        }
    }
    Ok(result)
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;

    use crate::sim::crates::state::CrateSlot;

    use super::super::tests::{crate_cells, crate_ruleset, sim_with_grid};

    #[test]
    fn saved_game_crate_reset_retains_removed_land_without_resetting_snapshots() {
        use crate::map::resolved_terrain::{SavedTerrainError, SavedTerrainTemplate};
        use crate::rules::ini_parser::IniFile;
        use crate::rules::terrain_rules::LandType;
        use crate::sim::snapshot::GameSnapshot;
        use crate::util::save_codec;

        let ini = IniFile::from_str(
            "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
             [CrateRules]\nCrateImg=WCRATE\nWoodCrateImg=WCRATE\nWaterCrateImg=WCRATE\n\
             [OverlayTypes]\n0=WCRATE\n[WCRATE]\nCrate=yes\nLand=Water\n\
             [Water]\nFoot=0%\nTrack=0%\nWheel=0%\nFloat=100%\n\
             [Rough]\nFoot=100%\nTrack=80%\nWheel=50%\nFloat=0%\n",
        );
        let rules = RuleSet::from_ini(&ini).unwrap();
        let registry = OverlayTypeRegistry::from_ini(&ini, None);
        let mut sim = sim_with_grid(17);
        let mut baseline = sim.resolved_terrain.take().unwrap();
        baseline.set_land_speed_rules_for_test(&rules.terrain_rules);
        let cell = baseline.cell_mut_for_test(15, 15).unwrap();
        cell.land_type = 7;
        cell.base_land_type = 7;
        cell.speed_costs = rules.terrain_rules.row(LandType::Rough).speed_costs;
        cell.base_speed_costs = cell.speed_costs;
        sim.install_resolved_terrain_for_new_map(baseline.clone());

        sim.dynamic_terrain_cells
            .record(sim.resolved_terrain.as_ref().unwrap().cell(15, 15).unwrap());
        sim.overlay_grid
            .as_mut()
            .unwrap()
            .place_overlay(15, 15, 0, 10);
        crate::sim::overlay_grid::recalc_overlay_passability(
            sim.overlay_grid.as_mut().unwrap(),
            sim.resolved_terrain.as_mut().unwrap(),
            &registry,
            15,
            15,
        );
        let water = baseline
            .capture_user_saved_template(sim.resolved_terrain().unwrap())
            .unwrap()
            .user_load_land_values()
            .unwrap();
        let mut restored_water = baseline.clone();
        restored_water.cell_mut_for_test(0, 0).unwrap().outside_playfield = true;
        restored_water.restore_user_loaded_land(&water, true).unwrap();
        assert_eq!(
            restored_water.cell(0, 0).unwrap().zone_type,
            crate::map::resolved_terrain::zone_class::OUTSIDE
        );
        let restored_cell = restored_water.cell(15, 15).unwrap();
        assert_eq!(restored_cell.land_type, LandType::Water.as_index());
        assert_eq!(
            restored_cell.zone_type,
            crate::map::resolved_terrain::zone_class::WATER
        );

        let slot = CrateSlot {
            start_frame: 30,
            aux: 0x1234,
            duration: 80,
            cell_x: 15,
            cell_y: 15,
        };
        *sim.crate_authority_mut_for_test().slot_mut_for_test(0) = slot;
        assert!(sim.rebuild_dynamic_navigation(&rules));

        let bytes = GameSnapshot::save(&sim, 0, 0, "internal", 0);
        let mut internal = GameSnapshot::load(&bytes).unwrap().sim;
        internal.restore_after_snapshot_load().unwrap();
        internal.rebuild_caches_after_load(baseline.clone(), Default::default(), &rules);
        internal
            .restore_map_authority_after_snapshot_load(&rules, &registry, None)
            .unwrap();
        assert_eq!(
            internal.overlay_grid().unwrap().cell(15, 15).overlay_id,
            Some(0)
        );
        assert_eq!(internal.crate_authority().slots()[0], slot);
        assert!(matches!(
            baseline
                .capture_saved_template()
                .unwrap()
                .user_load_land_values(),
            Err(SavedTerrainError::BaselineOnlyLand)
        ));

        assert!(remove_crate_overlay_from_cell(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &rules,
            &registry,
            (15, 15)
        ));
        assert_eq!(
            sim.resolved_terrain()
                .unwrap()
                .cell(15, 15)
                .unwrap()
                .land_type,
            2
        );

        sim.resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(15, 15)
            .unwrap()
            .speed_costs = rules.terrain_rules.row(LandType::Rough).speed_costs;
        let retained_map = serde_json::to_value(sim.zone_grid()).unwrap();
        let timers = (slot.start_frame, slot.aux, slot.duration);

        for _ in 0..2 {
            let mut saved = baseline.capture_saved_template().unwrap();
            saved
                .capture_live_cell_land(sim.resolved_terrain().unwrap())
                .unwrap();
            let saved: SavedTerrainTemplate =
                save_codec::deserialize(&save_codec::serialize(&saved).unwrap()).unwrap();
            let land = saved.user_load_land_values().unwrap();
            let bytes = GameSnapshot::save(&sim, 0, 0, "user", 0);
            let mut loaded = GameSnapshot::load(&bytes).unwrap().sim;
            loaded.restore_after_snapshot_load().unwrap();
            loaded.rebuild_caches_after_load(baseline.clone(), Default::default(), &rules);
            loaded
                .restore_map_authority_after_user_load(&rules, &registry, None, land, false, false)
                .unwrap();
            let cell = loaded.resolved_terrain().unwrap().cell(15, 15).unwrap();
            assert_eq!(
                (cell.land_type, cell.base_land_type, cell.zone_type),
                (2, 7, 0)
            );
            assert_eq!(
                (cell.speed_costs.track, cell.speed_costs.float),
                (
                    Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
                    Some(crate::util::native_x87::NativeF32Bits::ONE)
                )
            );
            assert!(!cell.overlay_blocks);
            assert!(loaded.path_grid().unwrap().is_walkable(15, 15));
            let admits = |speed_type| {
                crate::sim::cell_rect::check_cell_passability(
                    &crate::sim::cell_rect::CellRef::Real(cell),
                    crate::sim::cell_rect::CellPassabilityArgs {
                        speed_type,
                        ignore_infantry: true,
                        ignore_vehicles: true,
                        zone: None,
                        movement_zone: crate::rules::locomotor_type::MovementZone::Normal,
                        level: None,
                        is_bridge: false,
                    },
                    &crate::sim::cell_rect::cell_passability_map(
                        &loaded.substrate.raw_cell_occupation,
                        loaded.zone_grid.as_ref(),
                        loaded.resolved_terrain.as_ref(),
                        loaded.overlay_grid.as_ref(),
                    ),
                )
                .admits()
            };
            assert!(!admits(crate::rules::locomotor_type::SpeedType::Track));
            assert!(!admits(crate::rules::locomotor_type::SpeedType::Wheel));
            assert!(admits(crate::rules::locomotor_type::SpeedType::Float));
            assert!(
                loaded
                    .resolved_terrain()
                    .unwrap()
                    .iter()
                    .all(|cell| cell.zone_type == 0)
            );
            assert_eq!(loaded.overlay_grid().unwrap().cell(15, 15).overlay_id, None);
            let slot = loaded.crate_authority().slots()[0];
            assert_eq!((slot.cell_x, slot.cell_y), (0, 0));
            assert_eq!((slot.start_frame, slot.aux, slot.duration), timers);
            assert_eq!(
                serde_json::to_value(loaded.zone_grid()).unwrap(),
                retained_map
            );
            sim = loaded;
        }
        crate::sim::overlay_grid::recalc_overlay_passability(
            sim.overlay_grid.as_mut().unwrap(),
            sim.resolved_terrain.as_mut().unwrap(),
            &registry,
            15,
            15,
        );
        assert_eq!(
            sim.resolved_terrain()
                .unwrap()
                .cell(15, 15)
                .unwrap()
                .land_type,
            7
        );
        let saved = baseline
            .capture_user_saved_template(sim.resolved_terrain().unwrap())
            .unwrap();
        let mut next = baseline.clone();
        next.restore_user_loaded_land(&saved.user_load_land_values().unwrap(), false)
            .unwrap();
        assert_eq!(next.cell(15, 15).unwrap().land_type, 7);
    }

    #[test]
    fn user_load_keeps_crates_only_in_an_ares_game() {
        use crate::rules::ini_parser::IniFile;
        use crate::sim::snapshot::GameSnapshot;

        let slot = CrateSlot {
            start_frame: 30,
            aux: 0x1234,
            duration: 80,
            cell_x: 15,
            cell_y: 15,
        };
        for ares in [false, true] {
            let _way = crate::rules::ares_switch::read_ares_way(ares);
            let rules = crate_ruleset(if ares {
                "[General]\nTogglePowerAllowed=yes\n"
            } else {
                ""
            });
            assert_eq!(rules.ares(), ares);
            let registry =
                OverlayTypeRegistry::from_ini(&IniFile::from_str("[OverlayTypes]\n"), None);
            let mut sim = sim_with_grid(17);
            let mut baseline = sim.resolved_terrain.take().unwrap();
            baseline.set_land_speed_rules_for_test(&rules.terrain_rules);
            sim.install_resolved_terrain_for_new_map(baseline.clone());
            sim.overlay_grid
                .as_mut()
                .unwrap()
                .place_overlay(15, 15, 179, 3);
            *sim.crate_authority_mut_for_test().slot_mut_for_test(0) = slot;
            assert!(sim.rebuild_dynamic_navigation(&rules));

            let mut saved = baseline.capture_saved_template().unwrap();
            saved
                .capture_live_cell_land(sim.resolved_terrain().unwrap())
                .unwrap();
            let land = saved.user_load_land_values().unwrap();
            let bytes = GameSnapshot::save(&sim, 0, 0, "user", 0);
            let mut loaded = GameSnapshot::load(&bytes).unwrap().sim;
            loaded.restore_after_snapshot_load().unwrap();
            loaded.rebuild_caches_after_load(baseline, Default::default(), &rules);
            loaded
                .restore_map_authority_after_user_load(&rules, &registry, None, land, false, false)
                .unwrap();

            let cell = loaded.overlay_grid().unwrap().cell(15, 15);
            let kept = loaded.crate_authority().slots()[0];
            if ares {
                assert_eq!((cell.overlay_id, cell.overlay_data), (Some(179), 3));
                assert_eq!(kept, slot);
            } else {
                assert_eq!((cell.overlay_id, cell.overlay_data), (None, 0));
                assert_eq!((kept.cell_x, kept.cell_y), (0, 0));
            }
        }
    }

    #[test]
    fn crate_slot_clear_rebases_live_timer_and_pauses() {
        let mut sim = sim_with_grid(0x51);
        let rules = crate_ruleset("");
        let registry = rules.overlay_registry();
        *sim.crate_authority_mut_for_test().slot_mut_for_test(2) = CrateSlot {
            start_frame: 100,
            aux: 0x1234,
            duration: 500,
            cell_x: 9,
            cell_y: 11,
        };

        assert!(clear_crate_slot(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.scenario_rng,
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.crate_authority,
            &rules,
            registry,
            2,
            380
        ));

        let slot = sim.crate_authority().slots()[2];
        assert_eq!(slot.cell_x, 0);
        assert_eq!(slot.cell_y, 0);
        assert_eq!(slot.start_frame, -1);
        assert_eq!(slot.duration, 220, "500 - (380 - 100) remaining frames");
        assert_eq!(slot.aux, 0x1234, "the auxiliary word is never rewritten");
    }

    #[test]
    fn crate_slot_clear_zeroes_expired_and_preserves_paused_duration() {
        let mut sim = sim_with_grid(0x52);
        let rules = crate_ruleset("");
        let registry = rules.overlay_registry();

        *sim.crate_authority_mut_for_test().slot_mut_for_test(0) = CrateSlot {
            start_frame: 10,
            aux: 0,
            duration: 30,
            cell_x: 4,
            cell_y: 4,
        };
        assert!(clear_crate_slot(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.scenario_rng,
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.crate_authority,
            &rules,
            registry,
            0,
            900
        ));
        assert_eq!(sim.crate_authority().slots()[0].duration, 0);
        assert_eq!(sim.crate_authority().slots()[0].start_frame, -1);

        *sim.crate_authority_mut_for_test().slot_mut_for_test(1) = CrateSlot {
            start_frame: -1,
            aux: 0,
            duration: 77,
            cell_x: 5,
            cell_y: 5,
        };
        assert!(clear_crate_slot(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.scenario_rng,
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.crate_authority,
            &rules,
            registry,
            1,
            900
        ));
        assert_eq!(
            sim.crate_authority().slots()[1].duration,
            77,
            "a paused slot keeps its remaining frames verbatim"
        );
        assert_eq!(sim.crate_authority().slots()[1].start_frame, -1);
    }

    #[test]
    fn crate_overlay_removal_is_identity_specific_and_two_fields_wide() {
        let mut sim = sim_with_grid(0x54);
        let rules = crate_ruleset("");
        let registry = rules.overlay_registry();
        let wood = registry.id_for_name("WOOD").expect("WOOD overlay");
        let tiberium = registry.id_for_name("TIB01").expect("TIB01 overlay");

        {
            let grid = sim.overlay_grid.as_mut().expect("grid");
            grid.place_overlay(15, 15, wood, 0xFF);
            grid.place_overlay(16, 15, tiberium, 3);
            grid.cell_mut_for_test(15, 15).wall_owner =
                Some(crate::sim::intern::InternedId::from_index(5));
            let _ = grid.take_dirty_cells();
        }

        assert!(
            !remove_crate_overlay_from_cell(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.resolved_terrain.as_ref(),
                &sim.shared_cell_dummy,
                &mut sim.overlay_grid,
                &rules,
                registry,
                (16, 15)
            ),
            "a non-crate identity is never removed"
        );
        assert_eq!(
            sim.overlay_grid.as_ref().unwrap().cell(16, 15).overlay_id,
            Some(tiberium)
        );

        assert!(remove_crate_overlay_from_cell(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &rules,
            registry,
            (15, 15)
        ));
        let cleared = sim.overlay_grid.as_ref().unwrap().cell(15, 15);
        assert_eq!(cleared.overlay_id, None);
        assert_eq!(cleared.overlay_data, 0);
        assert_eq!(
            cleared.wall_owner,
            Some(crate::sim::intern::InternedId::from_index(5)),
            "removal writes CellClass+0x44 and +0x11E only"
        );
        assert_eq!(
            sim.overlay_grid
                .as_mut()
                .unwrap()
                .take_removed_render_cells(),
            vec![(15, 15)],
            "the removed cell publishes exactly one presentation receipt"
        );
    }

    #[test]
    fn crate_overlay_removal_refuses_an_out_of_bounds_cell() {
        let mut sim = sim_with_grid(0x5B);
        let rules = crate_ruleset("");
        let registry = rules.overlay_registry();
        let wood = registry.id_for_name("WOOD").expect("WOOD overlay");
        {
            let grid = sim.overlay_grid.as_mut().expect("grid");
            grid.place_overlay(5, 5, wood, 0xFF);
            let _ = grid.take_dirty_cells();
        }

        assert!(!remove_crate_overlay_from_cell(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &rules,
            registry,
            (5, 5)
        ));
        assert_eq!(
            sim.overlay_grid.as_ref().unwrap().cell(5, 5).overlay_id,
            Some(wood),
            "In_Bounds rejects 5 + 5 <= size width before Get_CellClass"
        );
    }

    #[test]
    fn crate_regen_gates_on_game_mode_and_the_crates_option() {
        let rules = crate_ruleset("");
        let registry = rules.overlay_registry();
        for (game_mode_nonzero, crates) in [(false, true), (true, false), (false, false)] {
            let mut sim = sim_with_grid(0x56);
            sim.session.set_game_mode(
                crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(
                    game_mode_nonzero,
                ),
            );
            sim.session.game_options_mut_for_test().crates = crates;
            *sim.crate_authority_mut_for_test().slot_mut_for_test(0) = CrateSlot {
                start_frame: -1,
                aux: 0,
                duration: 0,
                cell_x: 8,
                cell_y: 8,
            };
            let rng_before = sim.scenario_rng.state();

            let regen = tick_crate_regeneration(&mut sim, &rules, registry).unwrap();

            assert_eq!(regen, CrateRegeneration::default());
            assert_eq!(sim.crate_authority().slots()[0].cell_x, 8);
            assert_eq!(
                sim.scenario_rng.state(),
                rng_before,
                "a gated call draws nothing"
            );
        }
    }

    #[test]
    fn crate_regen_expires_only_due_slots_and_replaces_each_once() {
        let mut sim = sim_with_grid(0x57);
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        sim.session.game_options_mut_for_test().crates = true;
        sim.session.set_binary_frame_for_test(1_000);
        let rules = crate_ruleset("");
        let registry = rules.overlay_registry();

        *sim.crate_authority_mut_for_test().slot_mut_for_test(0) = CrateSlot {
            start_frame: 900,
            aux: 0,
            duration: 5_000,
            cell_x: 6,
            cell_y: 6,
        };
        *sim.crate_authority_mut_for_test().slot_mut_for_test(1) = CrateSlot {
            start_frame: 100,
            aux: 0,
            duration: 200,
            cell_x: 7,
            cell_y: 7,
        };
        let untouched = sim.crate_authority().slots()[0];

        let regen = tick_crate_regeneration(&mut sim, &rules, registry).unwrap();

        assert_eq!(regen.expired, 1, "only the due slot expires");
        assert_eq!(regen.accepted, 1, "one replacement placer call");
        assert_eq!(
            sim.crate_authority().slots()[0],
            untouched,
            "an unexpired slot is not touched"
        );
        let replaced = sim.crate_authority().slots()[1];
        assert!(
            !replaced.is_empty(),
            "the freed slot is the lowest free one"
        );
        assert_eq!(
            replaced.start_frame, 1_000,
            "the new timer starts this frame"
        );
    }

    #[test]
    fn crate_regen_removes_the_old_overlay_and_marks_the_new_cell() {
        let mut sim = sim_with_grid(0x59);
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        sim.session.game_options_mut_for_test().crates = true;
        sim.session.set_binary_frame_for_test(500);
        let rules = crate_ruleset("");
        let registry = rules.overlay_registry();
        let wood = registry.id_for_name("WOOD").expect("WOOD overlay");

        {
            let grid = sim.overlay_grid.as_mut().expect("grid");
            grid.place_overlay(15, 15, wood, 0xFF);
            let _ = grid.take_dirty_cells();
        }
        *sim.crate_authority_mut_for_test().slot_mut_for_test(0) = CrateSlot {
            start_frame: -1,
            aux: 0,
            duration: 0,
            cell_x: 15,
            cell_y: 15,
        };

        let regen = tick_crate_regeneration(&mut sim, &rules, registry).unwrap();

        assert_eq!(regen.expired, 1);
        assert_eq!(regen.visible, 1);
        let now = sim.crate_authority().slots()[0];
        assert_eq!(now.start_frame, 500, "the replacement armed a fresh timer");
        assert_ne!(
            (now.cell_x, now.cell_y),
            (15, 15),
            "fixture precondition: the replacement drew a different cell, so the              assertions below actually distinguish removal from a no-op"
        );
        assert_eq!(
            sim.overlay_grid.as_ref().unwrap().cell(15, 15).overlay_id,
            None,
            "the expired crate's overlay identity was erased"
        );
        assert_eq!(
            crate_cells(sim.overlay_grid.as_ref(), registry),
            vec![(now.cell_x as u16, now.cell_y as u16)],
            "the expired crate overlay is gone and only the replacement remains"
        );
    }

    #[test]
    fn crate_overlay_removal_accepts_every_rules_image_including_duplicates() {
        for (wood, common, water) in [
            ("WOOD", "SILVER", "WATER"),

            ("SILVER", "SILVER", "WATER"),
        ] {
            let rules =
                super::super::tests::standard_crate_rules_with_images(wood, common, water, "");
            let registry = rules.overlay_registry();
            for name in [wood, common, water] {
                let mut sim = sim_with_grid(0x60);
                let id = registry.id_for_name(name).expect("configured overlay");
                sim.overlay_grid
                    .as_mut()
                    .expect("grid")
                    .place_overlay(15, 15, id, 0xFF);
                assert!(
                    remove_crate_overlay_from_cell(
                        sim.playfield_bounds(),
                        sim.playfield_size_height(),
                        sim.resolved_terrain.as_ref(),
                        &sim.shared_cell_dummy,
                        &mut sim.overlay_grid,
                        &rules,
                        registry,
                        (15, 15)
                    ),
                    "identity {name} is one of the three live Rules crate images"
                );
                assert_eq!(
                    sim.overlay_grid.as_ref().unwrap().cell(15, 15).overlay_id,
                    None
                );
            }
        }
    }

    #[test]
    fn crate_overlay_removal_publishes_a_removal_and_never_a_recalc_dirty_cell() {
        let mut sim = sim_with_grid(0x61);
        let rules = crate_ruleset("");
        let registry = rules.overlay_registry();
        let wood = registry.id_for_name("WOOD").expect("WOOD overlay");
        {
            let grid = sim.overlay_grid.as_mut().expect("grid");
            grid.place_overlay(15, 15, wood, 0xFF);
            let _ = grid.take_dirty_cells();
            let _ = grid.take_removed_render_cells();
        }

        assert!(remove_crate_overlay_from_cell(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &rules,
            registry,
            (15, 15)
        ));

        let grid = sim.overlay_grid.as_mut().expect("grid");
        assert_eq!(
            grid.take_dirty_cells(),
            Vec::new(),
            "a removal must not enter the attribute-recalc queue"
        );
        assert_eq!(
            grid.take_removed_render_cells(),
            vec![(15, 15)],
            "presentation learns about the erased cell on its own channel"
        );
    }

    #[test]
    fn advance_tick_reaches_crate_regeneration_only_while_crates_are_on() {
        let rules = crate_ruleset("");
        let registry = rules.overlay_registry();

        let due_slot = CrateSlot {
            start_frame: -1,
            aux: 0,
            duration: 0,
            cell_x: 15,
            cell_y: 15,
        };

        let mut on = sim_with_grid(0x5C);
        on.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        on.session.game_options_mut_for_test().crates = true;
        *on.crate_authority_mut_for_test().slot_mut_for_test(0) = due_slot;
        on.advance_tick(&[], Some(&rules), None, Some(registry), 33);
        let regenerated = on.crate_authority().slots()[0];
        assert_ne!(
            regenerated, due_slot,
            "the master frame must reach MapClass__UpdateCrateRegenTimers"
        );
        assert_eq!(
            regenerated.start_frame, 0,
            "the rung runs on the pre-increment frame this tick observed"
        );
        assert_eq!(
            on.session.binary_frame(),
            1,
            "the frame counter still commits after every phase"
        );
        assert!(
            !regenerated.is_empty(),
            "the replacement took the free slot"
        );

        let mut off = sim_with_grid(0x5C);
        off.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        off.session.game_options_mut_for_test().crates = false;
        *off.crate_authority_mut_for_test().slot_mut_for_test(0) = due_slot;
        off.advance_tick(&[], Some(&rules), None, Some(registry), 33);
        assert_eq!(
            off.crate_authority().slots()[0],
            due_slot,
            "a paused-crates session never regenerates"
        );
    }
}
