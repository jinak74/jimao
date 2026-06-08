use super::{
    centre_placement_on_factory, is_alt_held, is_ctrl_held, open_pause_menu, press_super_weapon,
    queue_deploy_undeploy_for_selected, queue_selection_snapshot_command,
};
use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::input::commands::{
    cancel_build_by_type, preferred_command_owner, queue_build_by_type, schedule_command,
    suspend_build,
};
use crate::app::input::sidebar_eva;
use crate::app::match_audio::MatchAudioState;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::presentation::sidebar_render::current_sidebar_view;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::audio::sfx::SfxPlayer;
use crate::map::entities::EntityCategory;
use crate::sim::command::Command;
use crate::ui::game_screen::GameScreen;
use crate::ui::sidebar::SidebarAction;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WheelAction {

    SidebarUp,

    SidebarDown,
}

pub(crate) fn wheel_action(delta_lines: f32) -> WheelAction {
    if delta_lines < 0.0 {
        WheelAction::SidebarDown
    } else {
        WheelAction::SidebarUp
    }
}

pub(crate) fn wheel_notch(delta_lines: f32) -> Option<WheelAction> {
    (delta_lines != 0.0).then(|| wheel_action(delta_lines))
}

pub(crate) fn sidebar_scroll_command(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    action: WheelAction,
) {
    if crate::app::input::campaign_input::is_locked(match_state) {
        return;
    }
    let Some(visible_rows) = current_sidebar_view(&match_state.match_presentation)
        .map(|view| view.layout.side2_tile_count)
    else {
        return;
    };

    let (x, y) = crate::app::state::sidebar_frame(
        platform,
        persistence,
        renderer,
        screen,
        &match_state.match_presentation.sidebar_layout_spec,
    )
    .point_to_layout(match_state.input.cursor_x, match_state.input.cursor_y);
    let over = current_sidebar_view(&match_state.match_presentation).and_then(|view| {
        view.added_grids
            .iter()
            .find(|grid| grid.rect.contains(x, y))
            .copied()
    });
    if let Some(grid) = over {
        let scroll = &mut match_state.match_presentation.added_grid_scroll;
        if scroll.len() <= grid.part {
            scroll.resize(grid.part + 1, 0);
        }
        scroll[grid.part] = if action == WheelAction::SidebarDown {
            (grid.scroll_rows + 1).min(grid.max_scroll_rows)
        } else {
            grid.scroll_rows.saturating_sub(1)
        };
        return;
    }
    let presentation = &mut match_state.match_presentation;
    presentation.sidebar_projection.model.queue_scroll(
        presentation.active_sidebar_tab,
        action == WheelAction::SidebarDown,
        visible_rows,
        1,
    );
}

pub(crate) fn local_queue_view(
    frontend: &FrontendState,
    match_state: &MatchState,
) -> Vec<crate::sim::production::QueueItemView> {
    let Some(owner) = preferred_command_owner(&match_state.sim_runtime) else {
        return Vec::new();
    };
    match (
        match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
        crate::app::state::active_rules(frontend, match_state),
    ) {
        (Some(sim), Some(rules)) => {
            crate::sim::production::queue_view_for_owner(sim, rules, &owner)
        }
        _ => Vec::new(),
    }
}

fn local_interned(sim_runtime: &SimHost, type_id: &str) -> Option<crate::sim::intern::InternedId> {
    sim_runtime
        .runtime()
        .and_then(|rt| rt.simulation.interner().get(type_id))
}

pub(crate) fn push_local_eva(match_audio: &mut MatchAudioState, event: &str) {
    match_audio
        .sound_events
        .push(crate::audio::events::GameSoundEvent::Eva {
            event: event.to_string(),
            type_override: None,
        });
}

fn sidebar_cameo_press(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    type_id: &str,
    press: sidebar_eva::CameoPress,
    at_build_limit: bool,
    shift: bool,
) {
    let Some(category) = crate::app::state::active_rules(frontend, match_state)
        .and_then(|rules| rules.object(type_id))
        .map(crate::sim::production::category_for_object)
    else {
        return;
    };
    let queue = local_queue_view(frontend, match_state);
    let type_iid = local_interned(&match_state.sim_runtime, type_id);
    let linked_factory = preferred_command_owner(&match_state.sim_runtime).and_then(|owner| {
        let sim = &match_state.sim_runtime.runtime()?.simulation;
        match_state
            .match_presentation
            .sidebar_projection
            .model
            .cameo_factory(sim, sim.interner().get(&owner)?, type_iid?)
            .map(|factory| {
                (
                    factory.cameo_state(),
                    factory
                        .complete_object()
                        .and_then(|object| object.entity_id.map(|held| (object.type_id, held))),
                )
            })
    });

    let own_for_repeat = linked_factory.map(|(status, _)| status);

    let building_production_queue = crate::app::state::active_rules(frontend, match_state)
        .is_some_and(|rules| rules.general.building_production_queue);
    let click = sidebar_eva::cameo_click_with_queue(
        &queue,
        category,
        type_iid,
        own_for_repeat,
        type_iid.and_then(|type_id| {
            match_state
                .match_presentation
                .sidebar_projection
                .model
                .cameo_request(type_id)
        }),
        press,
        at_build_limit,
        building_production_queue,
    );

    let jim_keys = persistence.options_profile.shift_queue;
    let click = if jim_keys {
        sidebar_eva::shift_right_cancels_running(click, press)
    } else {
        click
    };
    let ctrl_repeat = jim_keys
        && press == sidebar_eva::CameoPress::Left
        && is_ctrl_held(&match_state.input)
        && super::build_repeat::repeats(category);
    let repeat = &mut match_state.input.build_repeat;
    if ctrl_repeat && repeat.stop(type_id) {
        crate::app::App::play_shell_rules_sound(
            frontend,
            match_state,
            process_assets,
            sfx_player,
            |rules| rules.general.gui_build_sound.as_deref(),
        );
        return;
    }
    match click.order {
        Some(sidebar_eva::CameoOrder::Produce) if ctrl_repeat => {
            repeat.toggle(type_id);
        }
        Some(sidebar_eva::CameoOrder::Abandon { .. }) => {
            repeat.stop(type_id);
        }
        _ if click.then_abandon.is_some() => {
            repeat.stop(type_id);
        }
        _ => {}
    }
    if click.clear_building_placement {
        match_state.input.cancel_building_placement();
    }
    if click.sound {
        crate::app::App::play_shell_rules_sound(
            frontend,
            match_state,
            process_assets,
            sfx_player,
            |rules| rules.general.gui_build_sound.as_deref(),
        );
    }
    if let Some(line) = click.eva {
        push_local_eva(&mut match_state.match_audio, line);

        crate::app::input::messages::post_eva_production_start(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            sfx_player,
            persistence,
            line,
            type_id,
        );

        if line == sidebar_eva::EVA_CANCELED && sidebar_eva::cancel_names_clicked_type(click.order)
        {
            crate::app::input::messages::post_eva_cancel(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                sfx_player,
                persistence,
                type_id,
                sidebar_eva::is_structure_strip(category),
            );
        }
    }
    let owner = preferred_command_owner(&match_state.sim_runtime).and_then(|name| {
        match_state
            .sim_runtime
            .runtime()?
            .simulation
            .interner()
            .get(&name)
    });
    if let (Some(runtime), Some(owner), Some(type_id)) =
        (match_state.sim_runtime.runtime(), owner, type_iid)
    {
        match_state
            .match_presentation
            .sidebar_projection
            .model
            .record_cameo_click(
                &runtime.simulation,
                &runtime.resources.rules,
                owner,
                type_id,
                click,
            );
    }
    match click.order {
        None => {}
        Some(sidebar_eva::CameoOrder::Produce) => {

            let ares = crate::app::state::active_rules(frontend, match_state)
                .is_some_and(|rules| rules.ares());
            let profile = &persistence.options_profile;
            let repeat = sidebar_eva::produce_copies(
                category,
                own_for_repeat,
                shift,
                profile.shift_queue,
                profile.shift_queue_count,
                building_production_queue,
                ares,
            );

            let appends = !matches!(
                own_for_repeat,
                Some(
                    crate::sim::production::BuildQueueState::Paused
                        | crate::sim::production::BuildQueueState::Done
                )
            );
            let front = (profile.shift_queue
                && press == sidebar_eva::CameoPress::Left
                && is_alt_held(&match_state.input)
                && !sidebar_eva::is_structure_strip(category)
                && appends)
                .then(|| {
                    sidebar_eva::front_of_queue(
                        &queue,
                        category,
                        type_iid?,
                        repeat,
                        crate::app::state::active_rules(frontend, match_state)?
                            .general
                            .maximum_queued_objects,
                    )
                })
                .flatten();
            match front {
                Some((jumped, copies)) => {
                    let jumped: Vec<String> = jumped
                        .into_iter()
                        .filter_map(|id| {
                            let sim = &match_state.sim_runtime.runtime()?.simulation;
                            Some(sim.interner().resolve(id).to_string())
                        })
                        .collect();
                    for queued in &jumped {
                        cancel_build_by_type(
                            platform,
                            renderer,
                            diag,
                            frontend,
                            match_state,
                            process_assets,
                            sfx_player,
                            persistence,
                            queued,
                            false,
                        );
                    }
                    queue_build_by_type(
                        platform,
                        renderer,
                        diag,
                        frontend,
                        match_state,
                        process_assets,
                        sfx_player,
                        persistence,
                        type_id,
                        copies,
                    );
                    for queued in &jumped {
                        queue_build_by_type(
                            platform,
                            renderer,
                            diag,
                            frontend,
                            match_state,
                            process_assets,
                            sfx_player,
                            persistence,
                            queued,
                            1,
                        );
                    }
                }
                None => queue_build_by_type(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    process_assets,
                    sfx_player,
                    persistence,
                    type_id,
                    repeat,
                ),
            }
        }
        Some(sidebar_eva::CameoOrder::Suspend) => {
            suspend_build(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                sfx_player,
                persistence,
                type_id,
            );

            if let Some(all) = click.then_abandon {
                crate::app::App::play_shell_rules_sound(
                    frontend,
                    match_state,
                    process_assets,
                    sfx_player,
                    |rules| rules.general.gui_build_sound.as_deref(),
                );
                cancel_build_by_type(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    process_assets,
                    sfx_player,
                    persistence,
                    type_id,
                    all,
                );
            }
        }
        Some(sidebar_eva::CameoOrder::Abandon { all }) => {
            cancel_build_by_type(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                sfx_player,
                persistence,
                type_id,
                all,
            );
        }
        Some(sidebar_eva::CameoOrder::Place) => {

            let ready_target =
                preferred_command_owner(&match_state.sim_runtime).and_then(|owner| {
                    let runtime = match_state.sim_runtime.runtime()?;
                    let sim = &runtime.simulation;
                    let rules = &runtime.resources.rules;
                    let owner_id = sim.interner().get(&owner)?;

                    let (held_type, held) = linked_factory?.1?;
                    let builder = ready_cameo_factory(sim, rules, held)?;
                    Some((
                        owner_id,
                        held,
                        sim.interner().resolve(held_type).to_string(),
                        sim.entities().get(held)?.category() == EntityCategory::Structure,
                        builder,
                    ))
                });
            let Some((owner_id, held, held_type, is_building, builder)) = ready_target else {
                return;
            };
            let Some(builder) = builder else {
                cancel_build_by_type(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    process_assets,
                    sfx_player,
                    persistence,
                    type_id,
                    false,
                );
                push_local_eva(
                    &mut match_state.match_audio,
                    sidebar_eva::EVA_UNABLE_TO_COMPLY,
                );
                return;
            };
            if !is_building {

                let issued = match_state.sim_runtime.runtime().and_then(|runtime| {
                    let sim = &runtime.simulation;
                    let rules = &runtime.resources.rules;
                    let mut selection = crate::sim::production::ProductionSelection::for_type(
                        rules,
                        rules.object(type_id)?,
                    )?;
                    selection.type_index = -1;

                    let product_owner = sim.entities().get(held)?.owner();
                    let record = sim.encode_place_record(product_owner, selection, (0, 0))?;
                    Some((sim.interner().resolve(product_owner).to_owned(), record))
                });
                if let Some((owner, record)) = issued {
                    schedule_command(
                        platform,
                        renderer,
                        diag,
                        frontend,
                        match_state,
                        process_assets,
                        sfx_player,
                        persistence,
                        &owner,
                        Command::SynchronizedRecord { record },
                    );
                }
                return;
            }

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
    }
}

pub(in crate::app::input) fn ready_cameo_factory(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    held: u64,
) -> Option<Option<u64>> {
    use crate::sim::production::AresObjectFactory;
    if !rules.ares_form() {
        return Some(sim.object_find_factory(rules, held, false, false));
    }
    match crate::sim::production::ares_object_factory(sim, rules, held) {
        AresObjectFactory::Unpowered => None,
        AresObjectFactory::Missing => Some(None),
        AresObjectFactory::Found(id) => Some(Some(id)),
    }
}

pub(crate) fn apply_sidebar_action(
    platform: &mut PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &mut PersistenceState,
    action: SidebarAction,
) {
    apply_sidebar_action_inner(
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
    super::commands::reconcile_paid_super_weapon_cursor(match_state);
}

fn apply_sidebar_action_inner(
    platform: &mut PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &mut PersistenceState,
    action: SidebarAction,
) {
    if crate::app::input::campaign_input::is_locked(match_state) {
        return;
    }
    match action {
        SidebarAction::None => {}

        SidebarAction::OpenPauseMenu => open_pause_menu(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
        ),
        SidebarAction::OpenDiplomacy => crate::app::input::diplomacy::open(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            crate::app::input::diplomacy::DiplomacyRequest::SidebarButton,
        ),
        SidebarAction::SelectTab(tab) => {

            match_state.match_presentation.active_sidebar_tab = tab;
        }
        SidebarAction::CameoPress {
            type_id,
            right,
            shift,
            at_build_limit,
        } => {
            let press = if right {
                sidebar_eva::CameoPress::Right { shift }
            } else {
                sidebar_eva::CameoPress::Left
            };
            sidebar_cameo_press(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                &mut audio.sfx_player,
                persistence,
                &type_id,
                press,
                at_build_limit,
                shift,
            );
        }
        SidebarAction::SuperWeaponPress { section, right } => {
            press_super_weapon(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                &mut audio.sfx_player,
                persistence,
                &section,
                right,
                true,
            );
        }
        SidebarAction::ToggleRepairMode | SidebarAction::ToggleSellMode => {
            use crate::ui::sidebar::gadget_flash::SelectionMode;
            let mode = if matches!(action, SidebarAction::ToggleRepairMode) {
                SelectionMode::Repair
            } else {
                SelectionMode::Sell
            };
            let has_building = match_state
                .sim_runtime
                .runtime()
                .is_some_and(|runtime| local_has_manageable_building(&runtime.simulation));
            let placement_armed = match_state.input.armed_building_type().is_some();
            if match_state
                .match_presentation
                .sidebar_gadget_state
                .toggle_selection_mode(mode, placement_armed, i32::from(has_building))
            {

                if crate::app::state::active_rules(frontend, match_state)
                    .is_some_and(|rules| rules.npatch_fixes())
                    && match_state.input.armed_super_weapon_type().is_some()
                {
                    match_state.input.targeting_mode = None;
                    match_state.input.building_placement_preview = None;
                }
                queue_selection_snapshot_command(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    process_assets,
                    &mut audio.sfx_player,
                    persistence,
                    Vec::new(),
                    false,
                );
            }
        }
        SidebarAction::Deploy => {
            queue_deploy_undeploy_for_selected(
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
    }
}

pub(in crate::app::input) fn local_has_manageable_building(
    sim: &crate::sim::world::Simulation,
) -> bool {
    let control = sim.control_projection();
    let tracked_buildings = |owner| {
        sim.houses()
            .get(&owner)
            .is_some_and(|house| house.tracking().buildings() > 0)
    };
    if sim.session().has_custom_control_grants() {
        sim.houses()
            .order()
            .iter()
            .copied()
            .any(|owner| control.can_manage(owner) && tracked_buildings(owner))
    } else {
        control.local_command_house().is_some_and(tracked_buildings)
    }
}
