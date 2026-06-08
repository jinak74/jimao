use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;

pub(crate) fn is_locked(match_state: &MatchState) -> bool {
    match_state.sim_runtime.runtime().is_some_and(|runtime| {
        runtime.simulation.session().input_locked()
            || (runtime.simulation.session().scenario_paused()
                && matches!(
                    match_state.session_mode(),
                    crate::app::match_runtime::session::SessionMode::Campaign
                        | crate::app::match_runtime::session::SessionMode::Skirmish
                ))
    })
}

pub(crate) fn cancel_placement_modes(
    input: &mut crate::app::input::state::MatchInputState,
    gadgets: &mut crate::ui::sidebar::gadget_flash::SidebarGadgetState,
) {
    input.clear_building_placement();
    gadgets.disable_cursor_modes();
}

pub(crate) fn apply_lock_effect(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    locked: bool,
    was_locked: bool,
) {
    if locked {
        crate::app::input::chrome_input::cancel(&mut match_state.match_presentation);
        match_state.input.reset_cursor_shape();
    }
    lock_input(&mut match_state.input, locked, was_locked);
    crate::app::presentation::sidebar_render::refresh_sidebar_projection(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        audio,
        persistence,
    );
}

fn lock_input(
    input: &mut crate::app::input::state::MatchInputState,
    locked: bool,
    was_locked: bool,
) {
    if locked {
        input.cancel_tactical_drag();
    }
    input.cursor_visibility.apply_input_lock(locked, was_locked);
    input.clear_command_latches();
}

#[cfg(all(test, tests_app_input_a_c))]
mod tests {
    use crate::app::input::cursor::CursorVisibility;
    use crate::app::input::state::MatchInputState;
    use crate::app::types::{OrderMode, TargetingMode};
    use winit::keyboard::KeyCode;

    #[test]
    fn lock_cleanup_cancels_gestures_but_keeps_armed_modes_selection_and_held_keys() {
        let mut interner = crate::sim::intern::StringInterner::new();
        let owner = interner.intern("FixtureHouse");
        for building in [true, false] {
            let mut input = MatchInputState::new(
                crate::app::input::hotkeys::HotkeyBindings::from_ini_bytes(None),
            );
            if building {
                assert!(input.begin_building_placement("FixtureBuilding", 23, owner,));
            } else {
                input.targeting_mode = Some(TargetingMode::SuperWeapon("FixtureSuper".to_owned()));
            }
            input.building_placement_preview =
                Some(crate::sim::production::BuildingPlacementPreview {
                    rx: 10,
                    ry: 11,
                    width: 1,
                    height: 1,
                    valid: true,
                    in_build_area: true,
                    foundation_visible: true,
                    reason: None,
                    cells: vec![crate::sim::production::BuildingPlacementCell {
                        coord: (10, 11),
                        valid: true,
                        level: 0,
                        slope: 0,
                    }],
                    wall_autofill_cells: vec![],
                });
            assert!(input.begin_minimap_press(winit::event::MouseButton::Left));
            input.selection_state.begin_drag(10.0, 20.0);
            input.selection_state.update_drag(40.0, 50.0);
            assert!(input.tactical_mouse.begin_left_press());
            input.tactical_mouse.right_threshold_crossed = true;
            input.selection_order = vec![11, 12];
            input.follow_target = Some(12);
            input.camera_x = 30.0;
            input.camera_y = 60.0;
            input.keys_held.insert(KeyCode::ArrowLeft);
            input.keys_held.insert(KeyCode::KeyT);
            input
                .type_select
                .press(KeyCode::KeyT, std::time::Instant::now(), false);
            input.queued_order_mode = OrderMode::AttackMove;

            super::lock_input(&mut input, true, false);

            assert!(input.targeting_mode.is_some());
            assert!(input.building_placement_preview.is_some());
            assert!(!input.minimap_press_active());
            assert!(!input.selection_state.is_dragging());
            assert!(!input.tactical_mouse.captured);
            assert!(input.tactical_mouse.left_held());
            assert!(input.tactical_mouse.right_threshold_crossed);
            assert_eq!(input.selection_order, [11, 12]);
            assert_eq!(input.follow_target, Some(12));
            assert_eq!((input.camera_x, input.camera_y), (30.0, 60.0));
            assert!(input.keys_held.contains(&KeyCode::ArrowLeft));
            assert!(input.keys_held.contains(&KeyCode::KeyT));

            assert!(input.type_select.held());
            assert_eq!(input.queued_order_mode, OrderMode::Move);
        }
    }

    #[test]
    fn pause_teardown_cancels_drag_but_keeps_targeting_modes() {
        let mut interner = crate::sim::intern::StringInterner::new();
        let owner = interner.intern("FixtureHouse");
        for building in [true, false] {
            let mut input = MatchInputState::new(
                crate::app::input::hotkeys::HotkeyBindings::from_ini_bytes(None),
            );
            if building {
                assert!(input.begin_building_placement("FixtureBuilding", 23, owner,));
            } else {
                input.targeting_mode = Some(TargetingMode::SuperWeapon("FixtureSuper".to_owned()));
            }
            input.building_placement_preview =
                Some(crate::sim::production::BuildingPlacementPreview {
                    rx: 10,
                    ry: 11,
                    width: 1,
                    height: 1,
                    valid: true,
                    in_build_area: true,
                    foundation_visible: true,
                    reason: None,
                    cells: vec![crate::sim::production::BuildingPlacementCell {
                        coord: (10, 11),
                        valid: true,
                        level: 0,
                        slope: 0,
                    }],
                    wall_autofill_cells: vec![],
                });

            assert!(input.begin_minimap_press(winit::event::MouseButton::Left));
            input.selection_state.begin_drag(10.0, 20.0);
            input.selection_state.update_drag(40.0, 50.0);
            assert!(input.tactical_mouse.begin_left_press());

            input.cancel_tactical_drag();

            assert!(!input.minimap_press_active());
            assert!(!input.selection_state.is_dragging());
            assert!(!input.tactical_mouse.captured);
            assert!(
                input.tactical_mouse.left_held(),
                "physical button state survives — the OS still holds it",
            );
            assert!(
                input.targeting_mode.is_some(),
                "the armed cursor mode must survive the pause teardown",
            );
            assert!(input.building_placement_preview.is_some());
        }
    }

    #[test]
    fn leaving_the_menus_hides_the_pointer_only_while_the_game_is_locked() {

        for (locked_on_leaving, visible) in [(false, true), (true, false)] {
            let mut cursor = CursorVisibility::default();
            cursor.apply_input_lock(true, false);
            cursor.show_for_menus();
            assert!(cursor.is_visible());
            cursor.leave_menus(locked_on_leaving);
            assert_eq!(cursor.is_visible(), visible);
        }

        let mut cursor = CursorVisibility::default();
        cursor.apply_input_lock(true, false);
        cursor.show_for_menus();
        cursor.leave_menus(true);
        cursor.apply_input_lock(false, true);
        assert!(cursor.is_visible());
    }

    #[test]
    fn taction_46_drops_placement_and_cursor_modes_but_keeps_the_super_pointer() {
        let mut interner = crate::sim::intern::StringInterner::new();
        let owner = interner.intern("FixtureHouse");
        for building in [true, false] {
            let mut input = MatchInputState::new(
                crate::app::input::hotkeys::HotkeyBindings::from_ini_bytes(None),
            );
            if building {
                assert!(input.begin_building_placement("FixtureBuilding", 23, owner));
            } else {
                input.targeting_mode = Some(TargetingMode::SuperWeapon("FixtureSuper".to_owned()));
            }
            let mut gadgets = crate::ui::sidebar::gadget_flash::SidebarGadgetState::new();
            gadgets.repair_mode_on = true;
            gadgets.place_beacon_mode_on = true;

            super::cancel_placement_modes(&mut input, &mut gadgets);

            assert_eq!(input.targeting_mode.is_some(), !building);
            assert!(!gadgets.repair_mode_on && !gadgets.place_beacon_mode_on);
        }
    }
}
