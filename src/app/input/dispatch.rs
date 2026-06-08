use winit::event::{ElementState, MouseButton};

use crate::app::AppState;
use crate::app::frontend::state::FrontendState;
use crate::app::input::commands::{place_ready_building_at_cell, preferred_local_owner_name};
use crate::app::input::context_order::{ContextClick, ContextOrderTarget, try_queue_context_order};
use crate::app::input::entity_pick::{
    SelectionMutation, compute_box_selection_snapshot_with_playfield,
    compute_click_selection_snapshot_with_playfield,
    compute_double_click_type_select_with_playfield,
    compute_type_select_box_mutation_with_playfield,
    compute_type_select_click_mutation_with_playfield, map_entity_creation_order,
    pick_entity_at_point,
};
use crate::app::input::precedence::{ModalPage, modal_page};
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::types::OrderMode;
#[cfg(test)]
use crate::sim::command::Command;
use crate::sim::selection::SelectAction;

#[cfg(all(test, tests_app_input_d_z))]
#[path = "area_guard_tests.rs"]
mod area_guard_tests;

#[cfg(all(test, tests_app_input_d_z))]
#[path = "player_scatter_tests.rs"]
mod player_scatter_tests;

#[cfg(all(test, tests_app_input_d_z))]
#[path = "mcv_group_tests.rs"]
mod mcv_group_tests;

mod control_groups;
mod dev_tools;
mod hotkey_dispatch;
mod selection;
mod sidebar;
mod unit_orders;

use super::{build_repeat, commands, context_order, superweapon_cameo, transport_orders};

use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::audio::sfx::SfxPlayer;
pub(crate) use control_groups::GroupPressAction;
use control_groups::{GroupPress, handle_control_group_command, queue_control_group_assignment};
#[cfg(all(test, tests_app_input_d_z))]
use control_groups::{
    TeamSelection, command_bar_team_press_action, control_group_action_for_input,
    control_group_press_action, live_group_members, schedule_control_group_assignment,
    team_selection, team_walk_members,
};
#[cfg(feature = "dev-overlays")]
use dev_tools::handle_dev_hotkey_pressed;
pub(crate) use dev_tools::report_black_cell_causes;
#[cfg(feature = "debug-tools")]
pub(crate) use dev_tools::{
    cycle_terrain_cost_speed_type, request_debug_frame_step, toggle_cell_grid_overlay,
    toggle_debug_pause, toggle_foot_path_overlay, toggle_heightmap_overlay,
    toggle_pathgrid_overlay,
};
#[cfg(any(
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub(crate) use hotkey_dispatch::{dispatch_hud_hotkey, dispatch_hud_type_select};
use hotkey_dispatch::{centre_placement_on_factory, open_pause_menu, press_super_weapon};
pub(crate) use hotkey_dispatch::{
    dispatch_command_bar, handle_hotkey_pressed, handle_type_select_key_edge,
    place_ready_building_for_tab, run_window_command,
};
pub(crate) use selection::{
    CommittedSelection, KeyModifiers, is_alt_held, is_ctrl_held, is_shift_held,
    queue_selection_snapshot_command, reconcile_selection_order_after_sim, selected_in_order,
    selected_stable_ids_in_order, selection_order_for_world,
};
use selection::{apply_selection_action_line_policy, apply_selection_mutation};
#[cfg(all(test, tests_app_input_d_z))]
use selection::{
    apply_selection_action_line_policy_at_frame, insert_selected_id_by_role, logic_selects,
    reconcile_selection_order_for_sim, resolve_selection_mutation, selection_membership_committed,
    selection_voice_recipients,
};
pub(super) use sidebar::local_has_manageable_building;
#[cfg(test)]
pub(crate) use sidebar::wheel_action;
pub(crate) use sidebar::{
    WheelAction, apply_sidebar_action, local_queue_view, push_local_eva, sidebar_scroll_command,
    wheel_notch,
};
#[cfg(all(test, tests_app_input_d_z))]
use unit_orders::deploy_key_command;
#[cfg(all(test, tests_app_input_d_z))]
use unit_orders::{
    deploy_key_commands, queue_area_guard_orders, queue_scatter_orders, queue_stop_orders,
};
use unit_orders::{
    queue_deploy_undeploy_for_selected, queue_guard_for_selected, queue_scatter_for_selected,
    queue_stop_for_selected,
};
#[cfg(test)]
pub(super) use {hotkey_dispatch::ready_tab_factory, sidebar::ready_cameo_factory};

pub(crate) fn handle_mouse_input(
    state: &mut AppState,
    button: MouseButton,
    btn_state: ElementState,
) {

    if modal_page(
        &state.platform,
        &state.renderer,
        &state.frontend,
        &state.match_state,
        &state.persistence,
    ) == Some(ModalPage::NetworkFailure)
    {
        crate::app::match_runtime::network_failure::mouse(
            &state.platform,
            &state.renderer,
            &mut state.frontend,
            &mut state.match_state,
            &state.process_assets,
            &mut state.audio.sfx_player,
            button,
            btn_state.is_pressed(),
        );
        return;
    }
    handle_mouse_input_inner(state, button, btn_state);
    super::commands::reconcile_paid_super_weapon_cursor(&mut state.match_state);
}

fn handle_mouse_input_inner(state: &mut AppState, button: MouseButton, btn_state: ElementState) {
    use crate::app::input::chrome_input::ChromeRoute;
    let pressed = btn_state.is_pressed();
    state
        .match_state
        .input
        .tactical_mouse
        .record_physical_button(button, pressed);
    match modal_page(
        &state.platform,
        &state.renderer,
        &state.frontend,
        &state.match_state,
        &state.persistence,
    ) {

        Some(ModalPage::NetworkWait) => {
            if !pressed {
                state.match_state.input.cancel_tactical_drag();
                crate::app::input::chrome_input::cancel(&mut state.match_state.match_presentation);
            }
            return;
        }
        Some(ModalPage::Keyboard) => {
            crate::app::input::keyboard::mouse(state, button, pressed);
            return;
        }

        Some(ModalPage::ShellError | ModalPage::NetworkFailure | ModalPage::ShellMessageBox)
        | None => {}
    }

    if crate::app::input::layout_edit::active(&state.match_state.match_presentation)
        && !state.match_state.paused()
    {
        crate::app::input::layout_edit::mouse(
            &state.platform,
            &state.renderer,
            &state.diag,
            &state.frontend,
            &mut state.match_state,
            &state.process_assets,
            &mut state.audio,
            &state.persistence,
            button,
            pressed,
        );
        return;
    }

    if state.match_state.paused() {

        if !pressed {
            state.match_state.input.cancel_tactical_drag();
            crate::app::input::chrome_input::cancel(&mut state.match_state.match_presentation);
        }
        match state.match_state.match_presentation.in_game_menu {
            crate::ui::pause_menu::InGameMenuState::SavedGame(_) => {
                if button == MouseButton::Left {
                    crate::app::App::saved_game_mouse(state, pressed);
                }
            }
            menu if button == MouseButton::Left => {
                crate::app::input::dialog_page::in_game_pointer(
                    &mut state.platform,
                    &mut state.renderer,
                    &state.diag,
                    &mut state.frontend,
                    &mut state.match_state,
                    &mut state.process_assets,
                    &mut state.audio,
                    &mut state.persistence,
                    menu,
                    Some(pressed),
                );
            }
            _ => {}
        }
        return;
    }

    if crate::app::input::campaign_input::is_locked(&state.match_state) {
        return;
    }

    if button == MouseButton::Middle {
        if pressed {
            crate::app::input::camera::middle_press_resets_view_distance(
                &state.platform,
                &state.renderer,
                &state.frontend.screen,
                &mut state.match_state,
                &state.persistence,
            );
        }
        return;
    }

    if button == MouseButton::Right {
        crate::app::input::chat::right_button(state);
    }
    if super::chat::skirmish_spawn_mouse(state, button, pressed) {
        return;
    }
    match crate::app::input::chrome_input::mouse_button(state, button, pressed) {
        ChromeRoute::Tactical => tactical_mouse(
            &state.platform,
            &state.renderer,
            &state.diag,
            &state.frontend,
            &mut state.match_state,
            &state.process_assets,
            &mut state.audio.sfx_player,
            &state.persistence,
            button,
            btn_state,
        ),
        ChromeRoute::Minimap => minimap_mouse(
            &state.platform,
            &mut state.renderer,
            &state.diag,
            &state.frontend,
            &mut state.match_state,
            &state.process_assets,
            &mut state.audio.sfx_player,
            &state.persistence,
            button,
            btn_state,
        ),

        ChromeRoute::Consumed | ChromeRoute::NotConsumed => {}
    }
    crate::app::presentation::sidebar_render::refresh_sidebar_projection(
        &state.platform,
        &state.renderer,
        &state.diag,
        &state.frontend,
        &mut state.match_state,
        &state.process_assets,
        &mut state.audio,
        &state.persistence,
    );
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ClickActionRoute<T> {
    ContextOrder(T),
    Selection,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SelectionVoicePolicy {
    FirstAdded,

    FirstAttempted,
    EveryAdded,
    Suppressed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SelectionActionLinePolicy {
    Start,
    Preserve,
}

const ORDINARY_SELECTION_VOICE_POLICY: SelectionVoicePolicy = SelectionVoicePolicy::FirstAdded;
const TYPE_SELECT_TAP_VOICE_POLICY: SelectionVoicePolicy = SelectionVoicePolicy::EveryAdded;
const TEAM_SELECTION_VOICE_POLICY: SelectionVoicePolicy = SelectionVoicePolicy::FirstAttempted;
const HELD_TYPE_SELECT_VOICE_POLICY: SelectionVoicePolicy = SelectionVoicePolicy::Suppressed;
const ORDINARY_SELECTION_ACTION_LINE_POLICY: SelectionActionLinePolicy =
    SelectionActionLinePolicy::Start;
const TYPE_SELECT_TAP_ACTION_LINE_POLICY: SelectionActionLinePolicy =
    SelectionActionLinePolicy::Preserve;

fn route_click_action_before_type_select<T>(
    action: SelectAction,
    context_orders: bool,
    resolve_context_order: impl FnOnce(f32, f32) -> Option<T>,
) -> ClickActionRoute<T> {
    if !context_orders {
        return ClickActionRoute::Selection;
    }
    let SelectAction::Click(sx, sy) = action else {
        return ClickActionRoute::Selection;
    };
    resolve_context_order(sx, sy)
        .map(ClickActionRoute::ContextOrder)
        .unwrap_or(ClickActionRoute::Selection)
}

fn left_click_can_issue_orders(
    input: &MatchInputState,
    options_profile: &RetailOptionsProfile,
) -> bool {
    !options_profile.right_click_orders
        || input.queued_order_mode == OrderMode::AttackMove
        || is_ctrl_held(input)
        || is_alt_held(input)
}

pub(crate) fn tactical_mouse(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    button: MouseButton,
    btn_state: ElementState,
) {
    if crate::app::input::campaign_input::is_locked(match_state) {
        return;
    }
    match button {
        MouseButton::Left => {
            if btn_state.is_pressed() {
                if crate::app::input::planning_mode::refuse_press_at_cursor(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    process_assets,
                    persistence,
                ) {
                    return;
                }

                let press_on_hover_node = crate::app::input::planning_mode::hover_node(
                    platform,
                    renderer,
                    frontend,
                    match_state,
                    persistence,
                )
                .is_some();

                if !match_state.input.tactical_mouse.begin_left_press() {
                    return;
                }

                if press_on_hover_node
                    || match_state.input.targeting_mode.is_some()
                    || match_state
                        .match_presentation
                        .sidebar_gadget_state
                        .repair_mode_on
                    || match_state
                        .match_presentation
                        .sidebar_gadget_state
                        .sell_mode_on

                    || match_state
                        .match_presentation
                        .sidebar_gadget_state
                        .power_mode_on

                    || crate::app::input::beacon::mode_active(&match_state.match_presentation)

                    || match_state.input.ferry.armed()

                    || match_state.input.guard_zone.armed()
                {
                    return;
                }

                if begin_formation_line(frontend, match_state) {
                    return;
                }
                match_state
                    .input
                    .selection_state
                    .begin_drag(match_state.input.cursor_x, match_state.input.cursor_y);
            } else {

                let formation = match_state.input.formation_line.finish();
                if !match_state.input.tactical_mouse.end_left_press() {
                    return;
                }

                if let Some(path) = formation
                    && path.is_order()
                    && crate::app::input::context_order::queue_formation_line(
                        platform,
                        renderer,
                        diag,
                        frontend,
                        match_state,
                        process_assets,
                        sfx_player,
                        persistence,
                        &path,
                    )
                {

                    match_state.input.queued_order_mode = OrderMode::Move;
                    match_state.input.touch_force_fire = false;
                    return;
                }
                band_box_left_up(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    process_assets,
                    sfx_player,
                    persistence,
                    LeftUp::Tactical,
                );
            }
        }
        MouseButton::Right => {
            if btn_state.is_pressed() {

                crate::app::input::planning_mode::right_press(
                    platform,
                    renderer,
                    frontend,
                    match_state,
                    persistence,
                );

                if match_state.input.tactical_mouse.press_may_arm() {
                    match_state
                        .input
                        .tactical_mouse
                        .begin_right_drag((match_state.input.cursor_x, match_state.input.cursor_y));
                }
            } else {

                crate::app::input::planning_mode::right_release(frontend, match_state);
                if let Some(is_click) = match_state.input.tactical_mouse.end_right_press() {

                    if is_click {
                        handle_tactical_right_click(
                            platform,
                            renderer,
                            diag,
                            frontend,
                            match_state,
                            process_assets,
                            sfx_player,
                            persistence,
                        );
                    }

                    match_state.input.selection_state.cancel_drag();

                    match_state.input.formation_line.cancel();
                }
            }
        }
        _ => {}
    }
}

fn begin_formation_line(frontend: &FrontendState, match_state: &mut MatchState) -> bool {
    if !match_state.input.formation_line.key_held() {
        return false;
    }
    let selected = crate::app::input::context_order::formation_unit_count(frontend, match_state);
    if selected < 2 {
        return false;
    }
    let world = crate::app::match_runtime::sim_tick::screen_point_to_world(
        &match_state.input,
        match_state.input.cursor_x,
        match_state.input.cursor_y,
    );

    let block = match_state.input.hotkey_modifiers.shift_key();
    match_state
        .input
        .formation_line
        .begin(world, selected, block);
    true
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum LeftUp {

    Tactical,

    Radar {
        target: crate::render::radar::NativeRadarInputTarget,
        super_weapon: Option<crate::app::input::commands::PlaceAction<'static>>,

        beacon: bool,
    },
}

pub(crate) fn band_box_left_up(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    click: LeftUp,
) {
    left_up_branches(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        sfx_player,
        persistence,
        click,
    );
    match_state.input.queued_order_mode = OrderMode::Move;
    match_state.input.touch_force_fire = false;
}

fn left_up_branches(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    click: LeftUp,
) {

    if let Some(type_id) = match_state.input.armed_building_type().map(str::to_owned) {
        let cell = match click {
            LeftUp::Tactical => crate::app::match_runtime::sim_tick::screen_point_to_world_cell(
                match_state,
                match_state.input.cursor_x,
                match_state.input.cursor_y,
            ),
            LeftUp::Radar { target, .. } => target.cell,
        };
        place_ready_building_at_cell(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            sfx_player,
            persistence,
            &type_id,
            cell,
        );
        return;
    }
    let LeftUp::Radar {
        target,
        super_weapon,
        beacon,
    } = click
    else {
        tactical_left_up(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            sfx_player,
            persistence,
        );
        return;
    };

    if beacon {
        crate::app::input::beacon::place_at_cell(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            sfx_player,
            persistence,
            target.cell,
        );
        return;
    }

    try_queue_context_order(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        sfx_player,
        persistence,
        ContextOrderTarget::Radar(target),
        true,
    );
    if let Some(action) = super_weapon
        && let Some(armed) = match_state
            .input
            .armed_super_weapon_type()
            .map(str::to_owned)
    {
        crate::app::input::commands::launch_super_weapon_at_cell(
            frontend,
            match_state,
            &armed,
            action,
            target.cell,
        );
    }
}

fn tactical_left_up(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
) {

    let selection_empty = selected_stable_ids_in_order(
        match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
        crate::app::state::active_rules(frontend, match_state),
        &match_state.input.selection_order,
        match_state.input.selection_order_pending,
    )
    .is_empty();
    match match_state.input.tactical_pointer_mode(
        &match_state.match_presentation.sidebar_gadget_state,
        selection_empty,
    ) {
        super::state::TacticalPointerMode::SuperWeapon(section) => {
            let section = section.to_owned();
            crate::app::input::commands::launch_super_weapon_at_cursor(
                platform,
                renderer,
                frontend,
                match_state,
                persistence,
                &section,
            );
            return;
        }
        super::state::TacticalPointerMode::RepairSell => {
            crate::app::input::commands::try_repair_sell_mode_click(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                sfx_player,
                persistence,
            );
            return;
        }
        super::state::TacticalPointerMode::Power => {
            crate::app::input::power_mode::click(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                sfx_player,
                persistence,
            );
            return;
        }
        super::state::TacticalPointerMode::Ordinary => {}
    }

    if crate::app::input::ferry::drop_click(match_state) {
        return;
    }

    if crate::app::input::guard_zone::zone_click(match_state) {
        return;
    }

    if crate::app::input::planning_mode::connect_at_cursor(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        persistence,
    ) {
        return;
    }

    if selection_empty && crate::app::input::beacon::mode_active(&match_state.match_presentation) {
        let cell = crate::app::match_runtime::sim_tick::screen_point_to_world_cell(
            match_state,
            match_state.input.cursor_x,
            match_state.input.cursor_y,
        );
        crate::app::input::beacon::place_at_cell(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            sfx_player,
            persistence,
            cell,
        );
        return;
    }

    let release_point = if match_state.input.selection_state.is_band_box_active() {
        clamp_tactical_drag_endpoint(
            match_state.input.cursor_x,
            match_state.input.cursor_y,
            crate::app::input::camera::tactical_viewport_px(
                platform,
                renderer,
                &frontend.screen,
                &match_state.match_presentation,
                persistence,
            ),
        )
    } else {
        (match_state.input.cursor_x, match_state.input.cursor_y)
    };
    let mut action: SelectAction = match_state
        .input
        .selection_state
        .end_drag(release_point.0, release_point.1);
    let band_release = matches!(action, SelectAction::BoxSelect(..));
    if band_release {

        apply_selection_action_line_policy(match_state, ORDINARY_SELECTION_ACTION_LINE_POLICY);
    }

    if matches!(action, SelectAction::None) {
        action = SelectAction::Click(release_point.0, release_point.1);
    }
    let shift = is_shift_held(&match_state.input);

    let mut band_preflight_order = None;
    if let SelectAction::BoxSelect(min_x, min_y, max_x, max_y) = action
        && !shift
    {
        let order =
            crate::app::presentation::instances::tactical_band_preflight_entity_encounter_order(
                platform,
                renderer,
                &frontend.screen,
                match_state,
                persistence,
            );
        if band_caught_drawn_object(
            platform,
            frontend,
            match_state,
            &order,
            min_x,
            min_y,
            max_x,
            max_y,
        ) {
            band_preflight_order = Some(order);
        } else {
            action = SelectAction::Click(release_point.0, release_point.1);
        }
    }

    if let SelectAction::Click(sx, sy) = action
        && selection_empty
    {
        let cell =
            crate::app::match_runtime::sim_tick::screen_point_to_world_cell(match_state, sx, sy);
        if crate::app::input::beacon::beacon_at_cell(match_state, cell) {
            crate::app::input::beacon::select_at_cell(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                sfx_player,
                persistence,
                cell,
            );
            return;
        }
    }

    let type_select_held = match_state.input.type_select.held();

    let pick_toggles = match route_click_action_before_type_select(
        action,
        left_click_can_issue_orders(&match_state.input, &persistence.options_profile),
        |sx, sy| {
            Some(try_queue_context_order(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                sfx_player,
                persistence,
                ContextOrderTarget::ScreenPoint(sx, sy),
                true,
            ))
        },
    ) {
        ClickActionRoute::ContextOrder(ContextClick::Consumed) => return,
        ClickActionRoute::ContextOrder(ContextClick::Select) => false,
        ClickActionRoute::ContextOrder(ContextClick::Pick) | ClickActionRoute::Selection => shift,
    };

    if let SelectAction::Click(sx, sy) = action {
        let ordinary = !type_select_held
            && !shift
            && !is_ctrl_held(&match_state.input)
            && !is_alt_held(&match_state.input)
            && match_state.input.queued_order_mode == OrderMode::Move;
        let window_point = renderer
            .tactical_zoom(&frontend.screen)
            .map_or((sx, sy), |zoom| zoom.source_to_window(sx, sy));
        let admitted = ordinary && persistence.options_profile.right_click_orders;
        let now = frontend.shell_controller.now();
        let double_click = match_state.input.note_tactical_selection_click(
            admitted,
            now,
            (window_point.0.round() as i32, window_point.1.round() as i32),
        );
        if double_click
            && let Some(mutation) = double_click_type_select(
                platform,
                renderer,
                frontend,
                match_state,
                persistence,
                sx,
                sy,
            )
        {
            apply_selection_mutation(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                sfx_player,
                persistence,
                mutation,
                ORDINARY_SELECTION_VOICE_POLICY,
            );
            apply_selection_action_line_policy(match_state, TYPE_SELECT_TAP_ACTION_LINE_POLICY);
            return;
        }
    }
    let mut queued_selection: Option<SelectionMutation> = None;
    let mut held_type_select_batch = false;
    if let Some(sim) = match_state.sim_runtime.runtime().map(|rt| &rt.simulation) {
        let screen_order =
            crate::app::presentation::instances::tactical_screen_entity_encounter_order(
                platform,
                renderer,
                &frontend.screen,
                match_state,
                persistence,
            );
        let current_selection = selected_stable_ids_in_order(
            match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
            crate::app::state::active_rules(frontend, match_state),
            &match_state.input.selection_order,
            match_state.input.selection_order_pending,
        );
        let map_order = map_entity_creation_order(sim.entities());
        let held_type_select = type_select_held;
        let scope_order = if match_state.input.type_select.across_map {
            map_order.as_slice()
        } else {
            screen_order.as_slice()
        };
        match action {
            SelectAction::Click(sx, sy) => {

                let click_order =
                    crate::app::presentation::instances::tactical_entity_encounter_order(
                        sim,
                        crate::app::state::active_rules(frontend, match_state),
                    );
                let world_x: f32 = sx / match_state.input.zoom_level + match_state.input.camera_x;
                let world_y: f32 = sy / match_state.input.zoom_level + match_state.input.camera_y;
                let fog_ref = if match_state.sandbox_full_visibility {
                    None
                } else {
                    Some(sim.fog())
                };
                if held_type_select {
                    let picked = pick_entity_at_point(
                        crate::app::input::entity_pick::presented(
                            platform,
                            frontend,
                            match_state,
                            sim,
                        ),
                        &click_order,
                        fog_ref,
                        preferred_local_owner_name(match_state).as_deref(),
                        world_x,
                        world_y,
                        Some(sim.interner()),
                        sim.resolved_terrain(),
                    );
                    queued_selection = if let Some(clicked_id) = picked {
                        Some(compute_type_select_click_mutation_with_playfield(
                            sim,
                            scope_order,
                            &current_selection,
                            clicked_id,
                            pick_toggles,
                            preferred_local_owner_name(match_state).as_deref(),
                            crate::app::state::active_rules(frontend, match_state),
                            Some(sim.interner()),
                            sim.playfield_bounds().is_some(),
                        ))
                    } else {
                        compute_click_selection_snapshot_with_playfield(
                            crate::app::input::entity_pick::presented(
                                platform,
                                frontend,
                                match_state,
                                sim,
                            ),
                            &click_order,
                            &current_selection,
                            fog_ref,
                            preferred_local_owner_name(match_state).as_deref(),
                            world_x,
                            world_y,
                            pick_toggles,
                            crate::app::state::active_rules(frontend, match_state),
                            Some(sim.interner()),
                            sim.playfield_bounds().is_some(),
                            sim.resolved_terrain(),
                        )
                    };
                    held_type_select_batch = true;
                } else {
                    queued_selection = compute_click_selection_snapshot_with_playfield(
                        crate::app::input::entity_pick::presented(
                            platform,
                            frontend,
                            match_state,
                            sim,
                        ),
                        &click_order,
                        &current_selection,
                        fog_ref,
                        preferred_local_owner_name(match_state).as_deref(),
                        world_x,
                        world_y,
                        pick_toggles,
                        crate::app::state::active_rules(frontend, match_state),
                        Some(sim.interner()),
                        sim.playfield_bounds().is_some(),
                        sim.resolved_terrain(),
                    );
                }
            }
            SelectAction::BoxSelect(min_x, min_y, max_x, max_y) => {
                let fog_ref = if match_state.sandbox_full_visibility {
                    None
                } else {
                    Some((sim.fog(), sim.house_alliances().as_map()))
                };
                let z = match_state.input.zoom_level;
                let (min_x, min_y, max_x, max_y) = (
                    min_x / z + match_state.input.camera_x,
                    min_y / z + match_state.input.camera_y,
                    max_x / z + match_state.input.camera_x,
                    max_y / z + match_state.input.camera_y,
                );
                if held_type_select {
                    queued_selection = Some(compute_type_select_box_mutation_with_playfield(
                        crate::app::input::entity_pick::presented(
                            platform,
                            frontend,
                            match_state,
                            sim,
                        ),
                        &screen_order,
                        scope_order,
                        &current_selection,
                        fog_ref.map(|(fog, _)| fog),
                        preferred_local_owner_name(match_state).as_deref(),
                        min_x,
                        min_y,
                        max_x,
                        max_y,
                        shift,
                        crate::app::state::active_rules(frontend, match_state),
                        Some(sim.interner()),
                        sim.playfield_bounds().is_some(),
                    ));
                    held_type_select_batch = true;
                } else {
                    let preflight_order = band_preflight_order
                        .as_deref()
                        .unwrap_or(screen_order.as_slice());
                    queued_selection = compute_box_selection_snapshot_with_playfield(
                        crate::app::input::entity_pick::presented(
                            platform,
                            frontend,
                            match_state,
                            sim,
                        ),
                        preflight_order,
                        &screen_order,
                        &current_selection,
                        fog_ref,
                        preferred_local_owner_name(match_state).as_deref(),
                        min_x,
                        min_y,
                        max_x,
                        max_y,
                        shift,
                        crate::app::state::active_rules(frontend, match_state),
                        Some(sim.houses()),
                        Some(sim.interner()),
                        sim.playfield_bounds().is_some(),
                    );
                }
            }
            SelectAction::None => {}
        }
    }
    if let Some(mutation) = queued_selection {
        if held_type_select_batch {
            if mutation.select.is_empty() {
                apply_selection_mutation(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    process_assets,
                    sfx_player,
                    persistence,
                    mutation,
                    ORDINARY_SELECTION_VOICE_POLICY,
                );
            } else {
                let prior = match_state.input.selection_voice_enabled;
                match_state.input.selection_voice_enabled = false;
                apply_selection_mutation(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    process_assets,
                    sfx_player,
                    persistence,
                    mutation,
                    HELD_TYPE_SELECT_VOICE_POLICY,
                );
                match_state.input.selection_voice_enabled = prior;
            }
        } else {
            apply_selection_mutation(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                sfx_player,
                persistence,
                mutation,
                ORDINARY_SELECTION_VOICE_POLICY,
            );
        }

        if !band_release {
            apply_selection_action_line_policy(match_state, ORDINARY_SELECTION_ACTION_LINE_POLICY);
        }
    }
}

fn double_click_type_select(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
    sx: f32,
    sy: f32,
) -> Option<SelectionMutation> {
    let sim = match_state.sim_runtime.runtime().map(|rt| &rt.simulation)?;

    if !selection_navigation::selection_navigation_allowed(sim) {
        return None;
    }
    let click_order = crate::app::presentation::instances::tactical_entity_encounter_order(
        sim,
        crate::app::state::active_rules(frontend, match_state),
    );
    let screen_order = crate::app::presentation::instances::tactical_screen_entity_encounter_order(
        platform,
        renderer,
        &frontend.screen,
        match_state,
        persistence,
    );
    let world_x = sx / match_state.input.zoom_level + match_state.input.camera_x;
    let world_y = sy / match_state.input.zoom_level + match_state.input.camera_y;
    let fog = (!match_state.sandbox_full_visibility)
        .then_some((sim.fog(), sim.house_alliances().as_map()));
    compute_double_click_type_select_with_playfield(
        crate::app::input::entity_pick::presented(platform, frontend, match_state, sim),
        &click_order,
        &screen_order,
        fog,
        preferred_local_owner_name(match_state).as_deref(),
        world_x,
        world_y,
        crate::app::state::active_rules(frontend, match_state),
        Some(sim.interner()),
        sim.playfield_bounds().is_some(),
        sim.resolved_terrain(),
    )
}

fn cancel_armed_pointer_mode(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
) -> bool {
    if match_state
        .input
        .cancel_pointer_mode(&mut match_state.match_presentation.sidebar_gadget_state)
    {
        return true;
    }

    if crate::app::input::beacon::mode_active(&match_state.match_presentation) {
        crate::app::input::beacon::set_place_beacon_mode(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            sfx_player,
            persistence,
            crate::app::input::beacon::BeaconModeRequest::Off,
        );
        return true;
    }

    match_state.input.ferry.disarm() || match_state.input.guard_zone.disarm()
}

fn handle_tactical_right_click(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
) {
    if cancel_armed_pointer_mode(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        sfx_player,
        persistence,
    ) {
        return;
    }

    if persistence.options_profile.right_click_orders {
        try_queue_context_order(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            sfx_player,
            persistence,
            ContextOrderTarget::ScreenPoint(match_state.input.cursor_x, match_state.input.cursor_y),
            true,
        );
        match_state.input.queued_order_mode = OrderMode::Move;
        match_state.input.touch_force_fire = false;
    } else {
        unselect_all(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            sfx_player,
            persistence,
        );
    }
}

pub(crate) fn unselect_all(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
) {
    queue_selection_snapshot_command(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        sfx_player,
        persistence,
        Vec::new(),
        false,
    );
}

fn band_caught_drawn_object(
    platform: &PlatformState,
    frontend: &FrontendState,
    match_state: &MatchState,
    encounter_order: &[u64],
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
) -> bool {
    let Some(sim) = match_state.sim_runtime.runtime().map(|rt| &rt.simulation) else {
        return false;
    };
    let z = match_state.input.zoom_level;
    crate::app::input::entity_pick::band_rect_contains_drawn_object(
        crate::app::input::entity_pick::presented(platform, frontend, match_state, sim),
        encounter_order,
        min_x / z + match_state.input.camera_x,
        min_y / z + match_state.input.camera_y,
        max_x / z + match_state.input.camera_x,
        max_y / z + match_state.input.camera_y,
    )
}

pub(crate) fn minimap_mouse(
    platform: &PlatformState,
    renderer: &mut RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    button: MouseButton,
    btn_state: ElementState,
) {
    if crate::app::input::campaign_input::is_locked(match_state) {
        return;
    }
    let right_click_orders = persistence.options_profile.right_click_orders;
    match (button, btn_state.is_pressed()) {
        (MouseButton::Left, true)
            if right_click_orders && match_state.input.minimap_press_active() => {}
        (MouseButton::Left, true)
            if left_click_can_issue_orders(&match_state.input, &persistence.options_profile)
                || match_state.input.targeting_mode.is_some()

                || crate::app::input::radar::minimap_beacon_armed(
                    platform,
                    renderer,
                    frontend,
                    match_state,
                    persistence,
                ) =>
        {
            crate::app::input::radar::begin_context_press(
                platform,
                renderer,
                frontend,
                match_state,
                persistence,
            );
        }
        (MouseButton::Right, true) if right_click_orders => {
            crate::app::input::radar::begin_order_press(
                platform,
                renderer,
                frontend,
                match_state,
                persistence,
                MouseButton::Right,
            );
        }
        (MouseButton::Left | MouseButton::Right, true) => {
            crate::app::input::radar::centre_view_at_cursor(
                platform,
                renderer,
                frontend,
                match_state,
                persistence,
            );
        }
        (MouseButton::Left, false) => {
            crate::app::input::radar::finish_order_press(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                sfx_player,
                persistence,
                MouseButton::Left,
            );
        }
        (MouseButton::Right, false)
            if right_click_orders
                && match_state.input.minimap_press_button() == Some(MouseButton::Right) =>
        {
            if cancel_armed_pointer_mode(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                sfx_player,
                persistence,
            ) {
                match_state.input.cancel_minimap_press();
            } else {
                crate::app::input::radar::finish_order_press(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    process_assets,
                    sfx_player,
                    persistence,
                    MouseButton::Right,
                );
            }
        }
        _ => {}
    }
}

fn clamp_tactical_drag_endpoint(
    cursor_x: f32,
    cursor_y: f32,
    (left, top, width, height): (u32, u32, u32, u32),
) -> (f32, f32) {
    let (left, top) = (left as f32, top as f32);
    (
        cursor_x.clamp(left, left + width.saturating_sub(1) as f32),
        cursor_y.clamp(top, top + height.saturating_sub(1) as f32),
    )
}

pub(crate) fn handle_cursor_moved_in_game(state: &mut AppState) {
    match modal_page(
        &state.platform,
        &state.renderer,
        &state.frontend,
        &state.match_state,
        &state.persistence,
    ) {
        Some(ModalPage::NetworkFailure) => {
            crate::app::match_runtime::network_failure::cursor_moved(
                &state.platform,
                &state.renderer,
                &mut state.frontend,
                &mut state.match_state,
                &state.process_assets,
                &mut state.audio.sfx_player,
            );
            return;
        }
        Some(ModalPage::NetworkWait) => {
            return;
        }
        Some(ModalPage::Keyboard) => {
            crate::app::input::keyboard::cursor_moved(state);
            return;
        }
        Some(ModalPage::ShellError | ModalPage::ShellMessageBox) | None => {}
    }

    if !state.match_state.paused() {
        crate::app::input::chrome_input::refresh_pointer(
            &state.platform,
            &state.renderer,
            &state.frontend,
            &mut state.match_state,
            &state.process_assets,
            &state.persistence,
        );
    }

    if crate::app::input::layout_edit::active(&state.match_state.match_presentation)
        && !state.match_state.paused()
    {
        crate::app::input::layout_edit::cursor_moved(
            &state.platform,
            &state.renderer,
            &state.diag,
            &state.frontend,
            &mut state.match_state,
            &state.process_assets,
            &mut state.audio,
            &state.persistence,
        );
        return;
    }

    if state.match_state.paused() {
        match state.match_state.match_presentation.in_game_menu {
            crate::ui::pause_menu::InGameMenuState::SavedGame(_) => {
                crate::app::App::update_saved_game_browser(state, true);
            }
            menu => crate::app::input::dialog_page::in_game_pointer(
                &mut state.platform,
                &mut state.renderer,
                &state.diag,
                &mut state.frontend,
                &mut state.match_state,
                &mut state.process_assets,
                &mut state.audio,
                &mut state.persistence,
                menu,
                None,
            ),
        }
        return;
    }

    if state.match_state.input.minimap_press_active() {
        return;
    }

    if crate::app::input::campaign_input::is_locked(&state.match_state) {
        return;
    }
    let clamped_endpoint = clamp_tactical_drag_endpoint(
        state.match_state.input.cursor_x,
        state.match_state.input.cursor_y,
        crate::app::input::camera::tactical_viewport_px(
            &state.platform,
            &state.renderer,
            &state.frontend.screen,
            &state.match_state.match_presentation,
            &state.persistence,
        ),
    );

    if state.match_state.input.formation_line.drawing() {
        let world = crate::app::match_runtime::sim_tick::screen_point_to_world(
            &state.match_state.input,
            clamped_endpoint.0,
            clamped_endpoint.1,
        );
        state.match_state.input.formation_line.extend(world);
        return;
    }

    state.match_state.input.selection_state.update_drag(
        state.match_state.input.cursor_x,
        state.match_state.input.cursor_y,
    );
    if state.match_state.input.selection_state.is_band_box_active() {
        state.match_state.input.selection_state.drag_current = Some(clamped_endpoint);
    }
}

#[cfg(all(test, tests_app_input_d_z))]
mod drag_tests {
    use super::clamp_tactical_drag_endpoint;
    use crate::sim::selection::{SelectAction, SelectionState};

    #[test]
    fn item82_captured_drag_live_and_release_endpoints_stop_at_tactical_rect() {
        let endpoint = clamp_tactical_drag_endpoint(950.0, 650.0, (0, 0, 632, 568));
        assert_eq!(endpoint, (631.0, 567.0));

        let moved = (168, 32, 632, 568);
        assert_eq!(
            clamp_tactical_drag_endpoint(10.0, 5.0, moved),
            (168.0, 32.0)
        );
        assert_eq!(
            clamp_tactical_drag_endpoint(950.0, 650.0, moved),
            (799.0, 599.0)
        );

        let mut selection = SelectionState::new();
        selection.begin_drag(100.0, 100.0);
        selection.update_drag(950.0, 650.0);
        selection.drag_current = Some(endpoint);
        assert_eq!(selection.drag_rect(), Some((100.0, 100.0, 631.0, 567.0)));
        let SelectAction::BoxSelect(min_x, min_y, max_x, max_y) =
            selection.end_drag(endpoint.0, endpoint.1)
        else {
            panic!("active drag must end as a box selection");
        };
        assert_eq!((min_x, min_y, max_x, max_y), (100.0, 100.0, 631.0, 567.0));
    }
}

#[path = "selection_navigation.rs"]
pub(crate) mod selection_navigation;

#[cfg(all(test, tests_app_input_d_z))]
mod wheel_tests {
    use super::{WheelAction, wheel_action, wheel_notch};

    #[test]
    fn magnitude_never_scales_the_step() {
        for up in [0.5_f32, 1.0, 3.0, 120.0] {
            assert_eq!(wheel_action(up), WheelAction::SidebarUp, "delta {up}");
        }
        for down in [-0.5_f32, -1.0, -3.0, -120.0] {
            assert_eq!(wheel_action(down), WheelAction::SidebarDown, "delta {down}");
        }
    }

    #[test]
    fn native_sign_test_maps_zero_to_up() {
        assert_eq!(wheel_action(0.0), WheelAction::SidebarUp);
    }

    #[test]
    fn zero_motion_events_issue_no_command() {
        assert_eq!(wheel_notch(0.0), None);
        assert_eq!(wheel_notch(-0.0), None);
        assert_eq!(wheel_notch(-1.0), Some(WheelAction::SidebarDown));
    }
}

#[cfg(all(test, tests_app_input_d_z))]
mod item83_selection_order_tests;

#[cfg(all(test, tests_app_input_d_z))]
mod deploy_key_tests;

#[cfg(all(test, tests_app_input_d_z))]
mod control_group_tests;

#[cfg(all(test, tests_app_input_d_z))]
mod stop_command_tests {
    use crate::audio::events::GameSoundEvent;
    use crate::sim::command::Command;

    #[test]
    fn stop_issues_to_qualifying_units_then_plays_its_retail_cue() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &retail.rules;
        let stop_sound = rules.general.stop_sound.clone();
        assert!(
            stop_sound
                .as_deref()
                .is_some_and(|name| name.eq_ignore_ascii_case("CommandBar"))
        );
        let mut sim = crate::sim::world::Simulation::new();
        for (index, (name, human)) in [("Americans", true), ("Russians", false)]
            .into_iter()
            .enumerate()
        {
            let id = sim.intern(name);
            let mut house =
                crate::sim::house_state::HouseState::new(id, index as u8, None, human, 0, 10);
            house.set_player_control_for_test(human);
            sim.houses_mut_for_test().register(house);
        }
        let owner = sim.interner().get("Americans").unwrap();
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        let own = sim
            .spawn_object("MTNK", "Americans", 10, 10, 0, rules)
            .unwrap();
        let enemy = sim
            .spawn_object("HTNK", "Russians", 12, 10, 0, rules)
            .unwrap();
        let cue = |sounds: &[GameSoundEvent]| matches!(sounds, [GameSoundEvent::UiSound { sound_id }] if Some(sound_id.name_in(rules)) == stop_sound.as_deref());

        assert!(cue(&super::queue_stop_orders(&mut sim, rules, vec![own])));
        let stops: Vec<_> = sim
            .pending_command_snapshot()
            .into_iter()
            .map(|envelope| envelope.payload)
            .collect();
        assert!(matches!(stops.as_slice(), [Command::Stop { entity_id }] if *entity_id == own));

        assert!(cue(&super::queue_stop_orders(&mut sim, rules, vec![enemy])));
        assert_eq!(sim.pending_command_snapshot().len(), 1);
        assert!(super::queue_stop_orders(&mut sim, rules, Vec::new()).is_empty());
    }
}

#[cfg(all(test, tests_app_input_d_z))]
mod modifier_tests {
    use super::KeyModifiers;

    #[test]
    fn bare_key_bindings_require_no_modifier() {
        let bare = KeyModifiers::default();
        assert!(bare.none());
        assert!(!bare.any());
        for m in [
            KeyModifiers {
                shift: true,
                ..Default::default()
            },
            KeyModifiers {
                ctrl: true,
                ..Default::default()
            },
            KeyModifiers {
                alt: true,
                ..Default::default()
            },
        ] {
            assert!(m.any(), "{m:?} should block a bare-key binding");
            assert!(!m.none());
        }
    }

    #[test]
    fn exact_modifier_sets_do_not_overlap() {
        let ctrl_shift = KeyModifiers {
            shift: true,
            ctrl: true,
            alt: false,
        };
        assert!(!ctrl_shift.only_ctrl());
        assert!(!ctrl_shift.only_shift());
        assert!(!ctrl_shift.only_alt());
        assert!(ctrl_shift.dev_chord());
    }
}

#[cfg(all(test, tests_app_input_d_z))]
mod context_click_route_tests {
    use super::*;

    #[test]
    fn click_modifiers_are_resolved_before_selection() {

        let mut resolved = 0;
        let route =
            route_click_action_before_type_select(SelectAction::Click(12.0, 34.0), true, |x, y| {
                resolved += 1;
                assert_eq!((x, y), (12.0, 34.0));
                Some("admitted context action")
            });
        assert_eq!(resolved, 1);
        assert_eq!(
            route,
            ClickActionRoute::ContextOrder("admitted context action")
        );
        let selection = route_click_action_before_type_select::<()>(
            SelectAction::Click(12.0, 34.0),
            true,
            |_, _| None,
        );
        assert_eq!(selection, ClickActionRoute::Selection);
        assert_eq!(
            route_click_action_before_type_select::<()>(SelectAction::None, true, |_, _| panic!(
                "a box/empty selection action is not a context click"
            )),
            ClickActionRoute::Selection
        );
    }

    #[test]
    fn right_click_orders_leave_an_ordinary_left_click_to_selection() {
        assert_eq!(
            route_click_action_before_type_select::<()>(
                SelectAction::Click(12.0, 34.0),
                false,
                |_, _| panic!("with Right-Click Orders a plain left click only selects"),
            ),
            ClickActionRoute::Selection
        );
    }
}

#[cfg(all(test, tests_app_input_d_z))]
#[path = "building_occupant_deploy_tests.rs"]
mod building_occupant_deploy_tests;
