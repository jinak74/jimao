#[cfg(feature = "dev-overlays")]
use super::KeyModifiers;
#[cfg(feature = "dev-overlays")]
use super::handle_dev_hotkey_pressed;
use super::selection_navigation;
use super::{
    GroupPress, GroupPressAction, TYPE_SELECT_TAP_ACTION_LINE_POLICY, TYPE_SELECT_TAP_VOICE_POLICY,
    WheelAction, apply_selection_action_line_policy, apply_selection_mutation,
    apply_sidebar_action, handle_control_group_command, push_local_eva,
    queue_control_group_assignment, queue_deploy_undeploy_for_selected, queue_guard_for_selected,
    queue_scatter_for_selected, queue_selection_snapshot_command, queue_stop_for_selected,
    selected_stable_ids_in_order, sidebar_scroll_command,
};
use crate::app::AppState;
use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::performance_overlay::PerformanceOverlay;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::input::commands::{
    preferred_command_owner, preferred_local_owner_name, queue_house_cheer,
};
use crate::app::input::entity_pick::{
    compute_type_select_tap_with_playfield, map_entity_creation_order,
};
use crate::app::input::hotkeys::{HotkeyCommand, HotkeyFallback, HotkeyResolution};
use crate::app::input::sidebar_eva;
use crate::app::match_runtime::sim_host::SimWrite;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::types::OrderMode;
use crate::audio::sfx::SfxPlayer;
use crate::ui::sidebar::{SidebarAction, SidebarTab};
use winit::event::ElementState;

pub(crate) fn handle_type_select_key_edge(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    resolution: HotkeyResolution,
    physical_code: winit::keyboard::KeyCode,
    element_state: ElementState,
    repeat: bool,
) -> bool {
    if crate::app::input::campaign_input::is_locked(match_state) {
        return false;
    }
    let is_type_select = resolution == HotkeyResolution::Command(HotkeyCommand::TypeSelect);
    if element_state.is_pressed() {
        if !is_type_select {
            return false;
        }
        match_state.input.type_select.press(
            physical_code,
            crate::util::time::Instant::now(),
            repeat,
        );
        return true;
    }
    if !is_type_select && !match_state.input.type_select.owns_key(physical_code) {
        return false;
    }
    let execute_tap = match_state
        .input
        .type_select
        .release(physical_code, crate::util::time::Instant::now());
    if execute_tap {
        execute_type_select_tap(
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
    true
}

fn execute_type_select_tap(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
) {

    if match_state
        .sim_runtime
        .runtime()
        .is_some_and(|rt| !selection_navigation::selection_navigation_allowed(&rt.simulation))
    {
        return;
    }
    match_state.input.type_select.prepare_tap_scope();
    let result = {
        let Some(sim) = match_state.sim_runtime.runtime().map(|rt| &rt.simulation) else {
            return;
        };
        let screen_order =
            crate::app::presentation::instances::tactical_screen_entity_encounter_order(
                platform,
                renderer,
                &frontend.screen,
                match_state,
                persistence,
            );
        let map_order = map_entity_creation_order(sim.entities());
        let current = selected_stable_ids_in_order(
            match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
            crate::app::state::active_rules(frontend, match_state),
            &match_state.input.selection_order,
            match_state.input.selection_order_pending,
        );
        let fog = (!match_state.sandbox_full_visibility)
            .then_some((sim.fog(), sim.house_alliances().as_map()));
        compute_type_select_tap_with_playfield(
            sim,
            &screen_order,
            &map_order,
            &current,
            fog,
            preferred_local_owner_name(match_state).as_deref(),
            crate::app::state::active_rules(frontend, match_state),
            Some(sim.interner()),
            match_state.input.type_select.across_map,
            sim.playfield_bounds().is_some(),
        )
    };
    let outcome = result.outcome;
    let across_map = result.across_map;
    apply_selection_mutation(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        sfx_player,
        persistence,
        result.mutation,
        TYPE_SELECT_TAP_VOICE_POLICY,
    );
    match_state
        .input
        .type_select
        .finish_tap(outcome, across_map);
    crate::app::input::messages::post_type_select_feedback(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        persistence,
        outcome.csf_key(),
    );

    apply_selection_action_line_policy(match_state, TYPE_SELECT_TAP_ACTION_LINE_POLICY);
}

pub(crate) fn handle_hotkey_pressed(
    state: &mut AppState,
    resolution: HotkeyResolution,
    physical_code: winit::keyboard::KeyCode,
) {
    if crate::app::match_runtime::network_failure::pending(
        &state.frontend.screen,
        &state.match_state,
    ) {
        return;
    }
    handle_hotkey_pressed_inner(state, resolution, physical_code);
    super::commands::reconcile_paid_super_weapon_cursor(&mut state.match_state);
}

fn handle_hotkey_pressed_inner(
    state: &mut AppState,
    resolution: HotkeyResolution,
    physical_code: winit::keyboard::KeyCode,
) {
    if crate::app::input::campaign_input::is_locked(&state.match_state)
        && resolution != HotkeyResolution::Command(HotkeyCommand::Options)
    {
        return;
    }
    match resolution {
        HotkeyResolution::Command(command) => dispatch_retail_hotkey(
            &mut state.platform,
            &mut state.renderer,
            &state.diag,
            &mut state.frontend,
            &mut state.match_state,
            &mut state.process_assets,
            &mut state.audio,
            &mut state.persistence,
            command,
        ),
        HotkeyResolution::Fallback(HotkeyFallback::DiplomacyDialog) => {
            crate::app::input::diplomacy::open(
                &mut state.platform,
                &state.renderer,
                &mut state.frontend,
                &mut state.match_state,
                &state.process_assets,
                &mut state.audio,
                &mut state.persistence,
                crate::app::input::diplomacy::DiplomacyRequest::Hotkey,
            );
        }
        HotkeyResolution::Fallback(
            HotkeyFallback::ArrowLeft
            | HotkeyFallback::ArrowUp
            | HotkeyFallback::ArrowRight
            | HotkeyFallback::ArrowDown,
        ) => {}
        HotkeyResolution::Unhandled => {
            #[cfg(feature = "dev-overlays")]
            if KeyModifiers::from_modifiers_state(state.match_state.input.hotkey_modifiers)
                .dev_chord()
            {
                handle_dev_hotkey_pressed(state, physical_code);
            }

            #[cfg(not(feature = "dev-overlays"))]
            let _ = physical_code;
        }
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

fn select_sidebar_tab_command(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    index: i32,
) {
    if crate::app::input::campaign_input::is_locked(match_state) {
        return;
    }
    let Some(tab) = match_state
        .match_presentation
        .sidebar_projection
        .model
        .selectable_tab(index)
    else {
        return;
    };
    match_state.match_presentation.active_sidebar_tab = tab;
    if matches!(tab, SidebarTab::Building | SidebarTab::Defense) {
        place_ready_building_for_tab(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            sfx_player,
            persistence,
            tab,
        );
    }
}

pub(crate) fn place_ready_building_for_tab(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    tab: SidebarTab,
) {
    let Some(owner_name) = preferred_command_owner(&match_state.sim_runtime) else {
        return;
    };
    let ready_target = {
        let Some(runtime) = match_state.sim_runtime.runtime() else {
            return;
        };
        let sim = &runtime.simulation;
        let rules = &runtime.resources.rules;
        let Some(owner_id) = sim.interner().get(&owner_name) else {
            return;
        };
        match_state
            .match_presentation
            .sidebar_projection
            .model
            .ready_building_for_tab(sim, owner_id, tab)
            .and_then(|(type_id, held)| {

                let builder = ready_tab_factory(sim, rules, held)?;
                Some((
                    owner_id,
                    held,
                    builder,
                    sim.interner().resolve(type_id).to_string(),
                ))
            })
    };
    let Some((owner_id, held, builder, held_type)) = ready_target else {
        return;
    };
    if match_state
        .input
        .begin_building_placement(&held_type, held, owner_id)
    {
        centre_placement_on_factory(
            platform,
            renderer,
            frontend,
            match_state,
            persistence,
            builder,
        );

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
        let gadgets = &mut match_state.match_presentation.sidebar_gadget_state;
        gadgets.disable_cursor_modes();
    }
}

pub(in crate::app::input) fn ready_tab_factory(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    held: u64,
) -> Option<u64> {
    sim.object_find_factory(rules, held, false, rules.ares_form())
}

pub(super) fn centre_placement_on_factory(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    factory: u64,
) {
    use crate::app::match_runtime::sim_tick::{
        FoundationCentre, update_building_placement_preview,
    };
    let Some(cell) = match_state.sim_runtime.runtime().and_then(|runtime| {
        let sim = &runtime.simulation;
        let location =
            crate::sim::movement::ground_pose::object_location(sim.entities().get(factory)?, None);
        Some((
            crate::util::lepton::lepton_to_cell_packed(location.x) as u16,
            crate::util::lepton::lepton_to_cell_packed(location.y) as u16,
        ))
    }) else {
        return;
    };
    update_building_placement_preview(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
        FoundationCentre::Cell(cell),
    );
}

fn dispatch_retail_hotkey(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
    diag: &DiagnosticsState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &mut ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &mut PersistenceState,
    command: HotkeyCommand,
) {
    match command {

        HotkeyCommand::CameraUp
        | HotkeyCommand::CameraDown
        | HotkeyCommand::CameraLeft
        | HotkeyCommand::CameraRight => {}
        HotkeyCommand::HealthNav => selection_navigation::execute_category_navigation(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            &mut audio.sfx_player,
            persistence,
            crate::app::types::CategoryNavigationKind::Health,
        ),
        HotkeyCommand::CombatantSelect => selection_navigation::execute_combatant_selection(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            &mut audio.sfx_player,
            persistence,
        ),
        HotkeyCommand::NextObject => selection_navigation::execute_object_navigation(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            &mut audio.sfx_player,
            persistence,
            selection_navigation::ObjectDirection::Next,
        ),
        HotkeyCommand::PreviousObject => selection_navigation::execute_object_navigation(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            &mut audio.sfx_player,
            persistence,
            selection_navigation::ObjectDirection::Previous,
        ),
        HotkeyCommand::CursorCheat => {

            match_state.input.cursor_coordinates = !match_state.input.cursor_coordinates;
        }
        HotkeyCommand::StopObject => queue_stop_for_selected(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            &mut audio.sfx_player,
            persistence,
        ),
        HotkeyCommand::DeployObject => queue_deploy_undeploy_for_selected(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            &mut audio.sfx_player,
            persistence,
        ),
        HotkeyCommand::GuardObject => queue_guard_for_selected(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            &mut audio.sfx_player,
            persistence,
        ),

        HotkeyCommand::StructureTab => select_sidebar_tab_command(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            &mut audio.sfx_player,
            persistence,
            0,
        ),
        HotkeyCommand::DefenseTab => select_sidebar_tab_command(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            &mut audio.sfx_player,
            persistence,
            1,
        ),
        HotkeyCommand::InfantryTab => select_sidebar_tab_command(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            &mut audio.sfx_player,
            persistence,
            2,
        ),
        HotkeyCommand::UnitTab => select_sidebar_tab_command(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            &mut audio.sfx_player,
            persistence,
            3,
        ),

        HotkeyCommand::TypeSelect => {}
        HotkeyCommand::ToggleRepair => apply_sidebar_action(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            SidebarAction::ToggleRepairMode,
        ),
        HotkeyCommand::ToggleSell => apply_sidebar_action(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            SidebarAction::ToggleSellMode,
        ),
        HotkeyCommand::CenterBase => {
            jump_camera_to_base(platform, renderer, frontend, match_state, persistence)
        }
        HotkeyCommand::CenterOnRadarEvent => {

            let event = match_state
                .match_presentation
                .minimap
                .as_mut()
                .and_then(|minimap| minimap.cycle_radar_event(crate::util::time::Instant::now()));
            if let Some((rx, ry)) = event {
                crate::app::input::camera::center_camera_on_cell(
                    platform,
                    renderer,
                    &frontend.screen,
                    match_state,
                    persistence,
                    rx,
                    ry,
                );

                crate::app::match_runtime::sim_tick::update_building_placement_preview(
                    platform,
                    renderer,
                    frontend,
                    match_state,
                    persistence,
                    crate::app::match_runtime::sim_tick::FoundationCentre::Cursor,
                );
            }
        }
        HotkeyCommand::ScreenCapture => {
            match_state.input.retail_screenshot_requested = true;
            platform.window.request_redraw();
        }
        HotkeyCommand::View(slot) => crate::app::input::camera::recall_view_bookmark(
            platform,
            renderer,
            frontend,
            match_state,
            persistence,
            slot,
        ),
        HotkeyCommand::SetView(slot) => crate::app::input::camera::set_view_bookmark(
            platform,
            renderer,
            &frontend.screen,
            match_state,
            persistence,
            slot,
        ),
        HotkeyCommand::TeamSelect(slot) => handle_control_group_command(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            &mut audio.sfx_player,
            persistence,
            slot,
            GroupPress::Key,
        ),
        HotkeyCommand::TeamAddSelect(slot) => handle_control_group_command(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            &mut audio.sfx_player,
            persistence,
            slot,
            GroupPress::Fixed(GroupPressAction::AddToSelection),
        ),
        HotkeyCommand::TeamCreate(slot) => handle_control_group_command(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            &mut audio.sfx_player,
            persistence,
            slot,
            GroupPress::Fixed(GroupPressAction::Assign),
        ),
        HotkeyCommand::TeamCenter(slot) => handle_control_group_command(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            &mut audio.sfx_player,
            persistence,
            slot,
            GroupPress::Fixed(GroupPressAction::Center),
        ),

        HotkeyCommand::SidebarUp => sidebar_scroll_command(
            platform,
            renderer,
            &frontend.screen,
            match_state,
            persistence,
            WheelAction::SidebarUp,
        ),
        HotkeyCommand::SidebarDown => sidebar_scroll_command(
            platform,
            renderer,
            &frontend.screen,
            match_state,
            persistence,
            WheelAction::SidebarDown,
        ),

        HotkeyCommand::Options
            if crate::app::input::layout_edit::active(&match_state.match_presentation)
                && !match_state.paused() =>
        {
            crate::app::input::layout_edit::cancel(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                audio,
                persistence,
            )
        }
        HotkeyCommand::Options => handle_options_hotkey(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
        ),
        HotkeyCommand::CenterView => crate::app::input::camera::center_view_on_selection(
            platform,
            renderer,
            frontend,
            match_state,
            persistence,
        ),
        HotkeyCommand::Follow => {
            crate::app::input::camera::toggle_follow_target(frontend, match_state)
        }
        HotkeyCommand::PlanningMode => crate::app::input::planning_mode::toggle(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            persistence,
            false,
        ),

        HotkeyCommand::Delete => {
            if !crate::app::input::planning_mode::delete_highlighted(match_state) {
                crate::app::input::beacon::delete_selected(match_state);
            }
        }
        HotkeyCommand::ScatterObject => queue_scatter_for_selected(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            &mut audio.sfx_player,
            persistence,
        ),
        HotkeyCommand::AllToCheer => queue_house_cheer(match_state),
        HotkeyCommand::VeterancyNav => selection_navigation::execute_category_navigation(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            &mut audio.sfx_player,
            persistence,
            crate::app::types::CategoryNavigationKind::Veterancy,
        ),
        HotkeyCommand::ToggleAlliance => {
            crate::app::input::diplomacy::toggle_alliance_hotkey(frontend, match_state)
        }

        HotkeyCommand::Taunt(n) => crate::app::input::taunt::execute(
            &mut frontend.multiplayer_shell_runtime,
            match_state,
            process_assets,
            audio,
            n as u8 + 1,
            crate::app::match_runtime::frame_pacer::wall_clock_ms(),
        ),
        HotkeyCommand::PlaceBeacon => crate::app::input::beacon::execute_command(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            &mut audio.sfx_player,
            persistence,
        ),
        #[cfg(feature = "phobos")]
        HotkeyCommand::FireTacticalSw(index) => {
            if crate::app::state::active_rules(frontend, match_state)
                .is_some_and(|rules| rules.sw_sidebar.keys_enabled)
                && let Some(entry) = crate::app::presentation::sw_sidebar::positional_entry(
                    &match_state.match_presentation,
                    index,
                )
            {
                let type_id = entry.type_id.clone();
                press_super_weapon(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    process_assets,
                    &mut audio.sfx_player,
                    persistence,
                    &type_id,
                    false,
                    false,
                );
            }
        }
        #[cfg(feature = "phobos")]
        HotkeyCommand::ToggleSwSidebar => {
            if crate::app::state::active_rules(frontend, match_state)
                .is_some_and(|rules| rules.sw_sidebar.toggle_key_enabled)
                && crate::app::presentation::sw_sidebar::toggle(&mut match_state.match_presentation)
            {
                crate::app::input::chrome_input::play_gui_main_button_sound(
                    frontend,
                    match_state,
                    process_assets,
                    &mut audio.sfx_player,
                );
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
        }
        HotkeyCommand::AutoLoad => crate::app::input::smart_command::hotkey_pressed(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            &mut audio.sfx_player,
            persistence,
        ),
        HotkeyCommand::FpsCounter => {
            crate::app::presentation::ares_tactical_text::execute_fps_counter(frontend, match_state)
        }
        HotkeyCommand::TogglePower => crate::app::input::power_mode::execute_command(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            &mut audio.sfx_player,
            persistence,
        ),

        HotkeyCommand::PerformanceStats
        | HotkeyCommand::ThreadStats
        | HotkeyCommand::LockCursor
        | HotkeyCommand::FullScreen
        | HotkeyCommand::StringKeys => run_window_command(
            platform,
            &mut renderer.performance_overlay,
            frontend,
            match_state,
            process_assets,
            &persistence.options_profile,
            command,
        ),

        HotkeyCommand::LayoutEdit => crate::app::input::layout_edit::toggle(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
        ),

        HotkeyCommand::SuperweaponTimers => {
            let timers = &mut match_state.match_presentation.superweapon_building_timers;
            *timers = !*timers;
            let on = *timers;
            persistence.options_profile.superweapon_building_timers = on;
            crate::app::persistence::options::persist_options_profile(
                platform,
                &persistence.options_profile,
            );
            log::info!(
                "Super weapon building timers: {}",
                if on { "shown" } else { "hidden" }
            );
        }

        HotkeyCommand::ConvenienceHelp => {
            let help = &mut match_state.match_presentation.convenience_help;
            *help = !*help;
            let on = *help;
            persistence.options_profile.convenience_help = on;
            match_state.sim_runtime.show_status_rows(on);
            crate::app::persistence::options::persist_options_profile(
                platform,
                &persistence.options_profile,
            );
            log::info!("Convenience help: {}", if on { "shown" } else { "hidden" });
        }

        HotkeyCommand::FormationLine => {}
        HotkeyCommand::FormationLock => {
            crate::app::input::context_order::toggle_formation_lock(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                &mut audio.sfx_player,
                persistence,
            );
        }

        HotkeyCommand::Ferry => crate::app::input::ferry::hotkey_pressed(match_state),

        HotkeyCommand::GuardZone => crate::app::input::guard_zone::hotkey_pressed(match_state),

        HotkeyCommand::RotatePrimary => {
            crate::app::input::primary_rotation::hotkey_pressed(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                &mut audio.sfx_player,
                persistence,
            );
        }

        HotkeyCommand::RelationColors => {
            let presentation = &mut match_state.match_presentation;
            presentation.relation_colors = !presentation.relation_colors;

            if presentation.relation_colors {
                presentation.team_colors = false;
            }
            match_state.refresh_relation_colors();
        }

        HotkeyCommand::ToggleHdArt => {

            if !crate::render::hd_art::pack_available() {
                crate::app::input::messages::post_hd_art(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    process_assets,
                    &mut audio.sfx_player,
                    persistence,
                    None,
                );
                return;
            }
            let on = !crate::app::state::hd_art_on(persistence).0;
            persistence.options_profile.hd_art_on = on;
            crate::app::persistence::options::persist_options_profile(
                platform,
                &persistence.options_profile,
            );
            crate::app::input::messages::post_hd_art(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                &mut audio.sfx_player,
                persistence,
                Some(on),
            );
            log::info!("HD art: {}", if on { "on" } else { "off" });
        }

        HotkeyCommand::TeamColours => {
            let presentation = &mut match_state.match_presentation;
            presentation.team_colors = !presentation.team_colors;
            if presentation.team_colors {
                presentation.relation_colors = false;
            }
            match_state.refresh_relation_colors();

            let recoloured = match_state
                .match_presentation
                .relation_color_map
                .as_ref()
                .map_or(0, |map| {
                    let plain = &match_state.match_presentation.house_color_map;
                    map.iter()
                        .filter(|(owner, color)| plain.get(*owner) != Some(*color))
                        .count()
                });
            log::info!(
                "JIM team colours {}: {recoloured} house(s) recoloured",
                if match_state.match_presentation.team_colors {
                    "on"
                } else {
                    "off"
                }
            );
        }
    }
}

fn follow_performance_stats(
    frontend: &mut FrontendState,
    presentation: &mut MatchPresentationState,
    shown: bool,
) {
    if let Some(dialog) = frontend.options_dialog.as_mut() {
        dialog.sync_performance_stats(shown);
    }
    if let Some(page) = presentation.options_page.as_mut() {
        page.dialog.sync_performance_stats(shown);
    }
    crate::app::App::shell_menu_follow_performance_stats(&mut frontend.shell_message_box, shown);
    log::info!(
        "Performance stats: {}",
        if shown { "shown" } else { "hidden" }
    );
}

pub(crate) fn run_window_command(
    platform: &mut PlatformState,
    performance_overlay: &mut PerformanceOverlay,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &mut ProcessAssets,
    options_profile: &RetailOptionsProfile,
    command: HotkeyCommand,
) {
    match command {
        HotkeyCommand::LockCursor => crate::app::input::cursor::toggle_cursor_confinement(platform),

        HotkeyCommand::FullScreen if platform.capture_client_size.is_none() => {
            let full_screen = platform.window.fullscreen().is_none();
            crate::app::App::set_full_screen(platform, options_profile, full_screen);
        }
        HotkeyCommand::PerformanceStats => {
            let shown = performance_overlay.toggle();
            follow_performance_stats(frontend, &mut match_state.match_presentation, shown);
        }

        HotkeyCommand::ThreadStats => {
            let rows = performance_overlay.toggle_thread_rows();
            if rows && !performance_overlay.is_visible() {
                performance_overlay.set_visible(true);
                follow_performance_stats(frontend, &mut match_state.match_presentation, true);
            }
            log::info!("Thread stats: {}", if rows { "shown" } else { "hidden" });
        }
        HotkeyCommand::StringKeys => crate::app::shell_main_menu::toggle_string_keys_view(
            &platform.window,
            frontend,
            match_state,
            process_assets,
        ),
        _ => return,
    }
    platform.window.request_redraw();
}

pub(super) fn press_super_weapon(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    section: &str,
    right: bool,
    gui_sound: bool,
) {
    let ares = crate::app::state::active_rules(frontend, match_state)
        .is_some_and(crate::rules::ruleset::RuleSet::ares_form);
    let selection = (|| {
        let runtime = match_state.sim_runtime.runtime()?;
        let sim = &runtime.simulation;
        let rules = &runtime.resources.rules;
        let owner = sim.control_projection().local_command_house()?;
        let type_id = sim.interner().get(section)?;
        let view = crate::sim::superweapon::superweapon_views_for_owner(sim, rules, &owner)
            .into_iter()
            .find(|view| view.type_id == type_id)?;
        Some((view, rules.super_weapon(section)?.action.clone()))
    })();
    let click = super::superweapon_cameo::press(
        &mut match_state.input,
        &mut match_state.match_presentation.sidebar_gadget_state,
        selection.as_ref().map(|(view, _)| view),
        selection.as_ref().and_then(|(_, action)| action.as_deref()),
        right,
    );
    if gui_sound && click.gui_sound() {
        crate::app::App::play_shell_rules_sound(
            frontend,
            match_state,
            process_assets,
            sfx_player,
            |rules| rules.general.gui_build_sound.as_deref(),
        );
    }
    match click {
        super::superweapon_cameo::SuperWeaponClick::Refused
            if selection.as_ref().is_some_and(|(view, _)| {
                if ares {
                    view.ares_refusal
                        == Some(crate::sim::superweapon::AresCameoRefusal::InsufficientFunds)
                } else {
                    view.can_fire && !view.can_afford
                }
            }) =>
        {
            let cue = crate::app::state::active_rules(frontend, match_state)
                .and_then(|rules| {
                    rules
                        .super_weapon(section)
                        .map(|sw| crate::sim::superweapon::financial_type(rules, sw))
                })
                .and_then(|sw| sw.insufficient_funds_eva.clone());
            if let Some(cue) = cue {
                push_local_eva(&mut match_state.match_audio, &cue);
            }
        }
        super::superweapon_cameo::SuperWeaponClick::Target => {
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

            let cue = if ares {
                crate::app::state::active_rules(frontend, match_state)
                    .and_then(|rules| rules.super_weapon(section))
                    .and_then(|sw| sw.select_target_eva.clone())
            } else {
                Some(sidebar_eva::EVA_SELECT_TARGET.to_owned())
            };
            if let Some(cue) = cue {
                push_local_eva(&mut match_state.match_audio, &cue);
            }
        }
        super::superweapon_cameo::SuperWeaponClick::Launch(sw_type_id) => {
            if let Some(owner) = preferred_command_owner(&match_state.sim_runtime) {
                crate::app::input::commands::queue_super_weapon_click(
                    match_state,
                    &owner,
                    sw_type_id,
                    (0, 0),
                );
            }
        }
        _ => {}
    }
    if ares
        && click == super::superweapon_cameo::SuperWeaponClick::Refused
        && let Some(refusal) = selection.as_ref().and_then(|(view, _)| view.ares_refusal)
    {

        if refusal == crate::sim::superweapon::AresCameoRefusal::NotReady
            && let Some(cue) = crate::app::state::active_rules(frontend, match_state)
                .and_then(|rules| rules.super_weapon(section))
                .and_then(|sw| sw.impatient_eva.clone())
        {
            push_local_eva(&mut match_state.match_audio, &cue);
        }
        crate::app::input::messages::post_ares_superweapon_refusal(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            sfx_player,
            persistence,
            section,
            refusal,
        );
    }
}

pub(crate) fn dispatch_command_bar(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
    diag: &DiagnosticsState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &mut ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &mut PersistenceState,
    command: usize,
    right: bool,
) {
    if crate::app::input::campaign_input::is_locked(match_state) {
        return;
    }
    let action = match command {
        0..=2 => {
            let group = command + 1;
            if right {
                queue_control_group_assignment(&mut match_state.sim_runtime, group, Vec::new());
                return;
            }
            handle_control_group_command(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                &mut audio.sfx_player,
                persistence,
                group,
                GroupPress::CommandBar,
            );
            return;
        }
        3 => {
            execute_type_select_tap(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                &mut audio.sfx_player,
                persistence,
            );
            return;
        }
        4 => HotkeyCommand::DeployObject,
        5 => {
            match_state.input.queued_order_mode = OrderMode::AttackMove;
            return;
        }
        6 => HotkeyCommand::GuardObject,

        7 => {
            crate::app::input::beacon::enter_placement_mode(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                &mut audio.sfx_player,
                persistence,
            );
            return;
        }
        8 => HotkeyCommand::StopObject,
        9 => {
            crate::app::input::planning_mode::toggle(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                persistence,
                true,
            );
            return;
        }
        10 => HotkeyCommand::AllToCheer,
        _ => return,
    };
    dispatch_retail_hotkey(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        audio,
        persistence,
        action,
    );
}

#[cfg(any(
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub(crate) fn dispatch_hud_hotkey(state: &mut AppState, command: HotkeyCommand) {
    if crate::app::input::campaign_input::is_locked(&state.match_state) {
        return;
    }
    dispatch_retail_hotkey(
        &mut state.platform,
        &mut state.renderer,
        &state.diag,
        &mut state.frontend,
        &mut state.match_state,
        &mut state.process_assets,
        &mut state.audio,
        &mut state.persistence,
        command,
    );
}

#[cfg(any(
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub(crate) fn dispatch_hud_type_select(state: &mut AppState) {
    execute_type_select_tap(
        &state.platform,
        &state.renderer,
        &state.diag,
        &state.frontend,
        &mut state.match_state,
        &state.process_assets,
        &mut state.audio.sfx_player,
        &state.persistence,
    );
}

pub(super) fn open_pause_menu(
    platform: &mut PlatformState,
    renderer: &RendererState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &mut PersistenceState,
) {

    if crate::app::commander_feedback::verdict_is_waiting_for_clip(
            &match_state.match_presentation,
        )
    {

        crate::app::App::enter_in_game_menu_state(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            crate::ui::pause_menu::InGameMenuState::Menu,
        );
        return;
    }
    if let Some(runtime) = match_state.sim_runtime.write_sim(SimWrite::Command) {

        let _ = runtime.simulation.queue_options_request();
    }
}

fn handle_options_hotkey(
    platform: &mut PlatformState,
    renderer: &RendererState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &mut PersistenceState,
) {

    debug_assert!(!match_state.match_presentation.in_game_menu.is_open());
    if match_state.debug_pause {
        match_state.debug_pause = false;
        platform.frame_pacer.reset_for_immediate_frame();
        log::info!("Game resumed");
    } else {

        open_pause_menu(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
        );
    }
}

fn jump_camera_to_base(
    platform: &PlatformState,
    renderer: &mut RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
) {
    let coord = match_state.sim_runtime.runtime().and_then(|runtime| {
        let cells = runtime
            .simulation
            .resolved_terrain()
            .map(crate::map::resolved_terrain::NativeCellQuery::isolated);
        crate::app::state::active_rules(frontend, match_state).and_then(|rules| {
            runtime
                .simulation
                .home_camera_coordinate(rules, cells.as_ref())
        })
    });
    crate::app::input::camera::apply_home_camera(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
        coord,
    );
}
