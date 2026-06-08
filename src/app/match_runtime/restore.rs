use crate::app::AppState;
use crate::app::match_runtime::sim_host::SimWrite;

pub(crate) fn commit_prepared_load(
    state: &mut AppState,
    path: &std::path::Path,
    prepared: crate::app::persistence::PreparedSavedGame,
    from_menu: bool,
) {

    crate::app::match_runtime::sim_tick::finish_threaded_frame(state);
    let wall_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    crate::app::radar_movie::retire(
        &state.platform,
        &state.renderer,
        &state.diag,
        &state.frontend,
        &mut state.match_state,
        &state.process_assets,
        &mut state.audio,
        &state.persistence,
        wall_ms,
    );
    crate::app::chrono_screen::retire(
        &state.frontend.screen,
        &mut state.match_state,
        &mut state.audio,
        wall_ms,
    );
    let native_tiberium_stats = prepared.native_tiberium_stats();
    log::info!(
        "Load: rebuilt native tiberium queues ({} growth, {} spread)",
        native_tiberium_stats.growth_entries,
        native_tiberium_stats.spread_entries,
    );

    if let Some(sfx) = state.audio.sfx_player.as_mut() {
        sfx.stop_all();
    }
    state.match_state.match_audio.reset_for_new_match();
    crate::app::input::dispatch::selection_navigation::reset_for_world_replacement(
        &mut state.match_state.input,
    );

    crate::app::match_runtime::sim_tick::close_replay_segment_for_new_timeline(state);
    let npatch = crate::app::state::active_rules(&state.frontend, &state.match_state)
        .is_some_and(|rules| rules.npatch_fixes());
    crate::app::reset_scenario_exit_runtime(
        &mut state.frontend,
        &mut state.match_state,
        &mut state.audio,
        npatch,
    );
    let committed = prepared.commit_into(
        &mut state.process_assets,
        &state.frontend.frontend_main_rng,
        &mut state.match_state.sim_runtime,
    );
    crate::app::audio_runtime::bind_match_eva_context(
        &state.match_state.sim_runtime,
        &mut state.audio,
    );

    state.frontend.screen = crate::ui::game_screen::GameScreen::InGame;

    state.process_assets.refresh_campaigns_if_available();

    let launch_dir = state
        .match_state
        .startup
        .installed_campaign()
        .and_then(|campaign| campaign.scenario_directory());
    let campaign = state.process_assets.campaigns().and_then(|campaigns| {
        crate::app::match_bootstrap::PreparedCampaignStartup::from_saved_scenario(
            campaigns,
            &state
                .match_state
                .sim_runtime
                .runtime()
                .expect("prepared saved game installs a runtime")
                .simulation,
            committed.map.source(),
            state
                .platform
                .game_config
                .as_ref()
                .map(|config| config.paths.ra2_dir.as_path()),
            launch_dir,
            state.process_assets.manager(),
        )
    });

    state.match_state.startup.acknowledge_saved_load(campaign);
    if from_menu {

        state.match_state.match_presentation.modal_latch = true;
        crate::app::loading::pump::present_game_mode_blank(
            &state.platform,
            &state.renderer,
            &state.match_state,
        );
    }

    let game_mode = state
        .match_state
        .sim_runtime
        .runtime()
        .expect("prepared saved game installs a runtime")
        .simulation
        .session()
        .game_mode();
    if game_mode == crate::sim::scenario_session::ScenarioGameMode::Campaign {

        state.persistence.loaded_campaign();
    }
    state
        .match_state
        .session
        .restore_from_save(game_mode, committed.map.local_player_name());
    state.match_state.scenario_elapsed_clock = committed.elapsed_clock;
    #[cfg(feature = "telemetry-dashboard")]
    crate::app::telemetry_capture::reset_observation(&mut state.diag, &mut state.match_state);
    super::scenario_pause::load_clock(&mut state.match_state.match_presentation, wall_ms);
    let pause_effects = state
        .match_state
        .sim_runtime
        .write_sim(SimWrite::Lifecycle)
        .map_or_else(Vec::new, |rt| {
            crate::app::radar_movie::release_saved_scenario_hold(
                &mut rt.simulation,
                committed.map.radar_pause_credit(),
            )
        });

    super::scenario_pause::resume(
        &state.frontend.screen,
        &mut state.match_state,
        &mut state.audio,
        wall_ms,
    );
    state.match_state.sandbox_full_visibility = false;
    let runtime = state
        .match_state
        .sim_runtime
        .runtime()
        .expect("prepared saved game installs a runtime");
    let theater_name = runtime.simulation.session().theater().to_owned();
    let theater_ext = crate::app::loading::init_helpers::theater_ext_for(&theater_name).to_owned();
    let binary_frame = runtime.simulation.session().binary_frame();
    let map = crate::app::loading::transitions::MapPresentationInputs {
        campaign_names: Some(committed.map.campaign_names().clone()),
        basic: committed.map.basic().clone(),
        ranking: committed.map.ranking().clone(),
        source: committed.map.source().clone(),
        map_hash: Some(committed.map.map_hash()),
        terrain_grid: committed.terrain_grid,
        overlays: committed.details.occupied_overlays,
        terrain_objects: committed.map.terrain_objects().to_vec(),
        house_roster: committed.map.house_roster().clone(),
        lighting_config: committed.map.lighting().clone(),
        lighting_events: None,
        theater_name,
        theater_ext,
    };
    crate::app::loading::transitions::install_world_presentation(
        &state.platform,
        &mut state.renderer,
        &mut state.frontend,
        &mut state.match_state,
        &mut state.process_assets,
        &state.persistence,
        map,
        committed.presentation,
    );

    state.match_state.match_presentation.has_radar =
        crate::app::presentation::building_anim::local_has_radar(
            &state.frontend,
            &state.match_state,
        );
    state.match_state.match_presentation.loaded_radar_housing = committed.radar_housing;

    let tactical_w = crate::app::input::camera::tactical_viewport_size(
        &state.platform,
        &state.renderer,
        &state.frontend.screen,
        &state.match_state.match_presentation,
        &state.persistence,
    )
    .0 as i32;
    let message_list = &mut state.match_state.match_presentation.message_list;
    *message_list = crate::ui::messages::MessageList::scenario();
    message_list.set_width(tactical_w);
    crate::app::input::messages::post_art_problems(
        &state.platform,
        &state.renderer,
        &state.diag,
        &state.frontend,
        &mut state.match_state,
        &state.process_assets,
        &mut state.audio.sfx_player,
        &state.persistence,
    );
    state
        .match_state
        .match_presentation
        .voxel_images
        .borrow_mut()
        .load_game();

    let power_ms =
        crate::app::diagnostics::state::radar_presentation_ms(&state.diag, &state.match_state);
    let mut power = committed.power_bar_anim;
    power.reanchor_after_load(power_ms);
    state.match_state.match_presentation.power_bar_anim = power;

    if let Some(tick) = state
        .match_state
        .sim_runtime
        .presentation()
        .map(|rt| rt.simulation.session().tick())
    {
        state
            .match_state
            .match_presentation
            .sidebar_gadget_state
            .last_sim_tick = tick;
    }

    if let (Some(sfx), Some(catalog)) = (
        state.audio.sfx_player.as_mut(),
        state.process_assets.audio_catalog(),
    ) {
        sfx.restore_static_sounds(committed.map.static_sounds(), catalog.sounds());
    }

    crate::app::audio_runtime::bind_match_theme_context(
        &state.match_state,
        &state.process_assets,
        &mut state.audio,
    );
    let music_now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    if let Some(assets) = state.process_assets.manager() {
        state.audio.restore_saved_theme(
            committed.map.theme_slots(),
            state.persistence.options_profile.in_game_music,
            assets,
            music_now_ms,
        );
    }

    state
        .match_state
        .match_presentation
        .target_lines
        .reanchor_after_load(binary_frame);
    state
        .match_state
        .match_presentation
        .sinking_waterlines
        .borrow_mut()
        .restore(committed.details.sinking_waterlines);
    state
        .match_state
        .match_presentation
        .lighting
        .restore_anim_intensities(committed.details.anim_intensities);

    state.match_state.match_presentation.active_sidebar_tab =
        crate::app::sidebar_projection::loaded_active_tab(committed.details.sidebar_order.as_ref());
    state
        .match_state
        .match_presentation
        .sidebar_projection
        .model
        .restore_order(committed.details.sidebar_order);

    let owner = state.match_state.local_player_owner().map(str::to_owned);
    state
        .match_state
        .match_presentation
        .sidebar_projection
        .model
        .restore_credits_counter(owner.as_deref(), committed.credits_counter);
    if let Some(owner) = owner {
        state
            .match_state
            .sim_runtime
            .write_sim(SimWrite::Lifecycle)
            .expect("prepared saved game installs a runtime")
            .simulation
            .prepare_fog_view_for(&owner);
    }
    if let Some(shroud) = state.match_state.match_presentation.shroud_buffer.as_mut() {
        shroud.mark_stale();
    }
    if let Some(minimap) = state.match_state.match_presentation.minimap.as_mut() {
        minimap.mark_stale();
        minimap.restore_radar_events(committed.radar_events);
    }

    committed.local_view.commit_into(
        &mut state.match_state.input,
        &mut state.match_state.match_presentation.sidebar_gadget_state,
    );
    crate::app::input::camera::restore_tactical_view(
        &state.platform,
        &mut state.renderer,
        &state.frontend.screen,
        &mut state.match_state,
        &state.persistence,
        committed.details.tactical_view,
    );

    state.platform.frame_pacer.reset_for_new_world();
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

    let power_budget = crate::app::presentation::building_anim::power_bar_budget_px(
        &state.platform,
        &state.renderer,
        &state.frontend.screen,
        &state.match_state.match_presentation,
        &state.persistence,
    );
    state
        .match_state
        .match_presentation
        .power_bar_anim
        .set_max_segments(power_budget);
    log::debug!(
        "Load: restored Power at {power_ms}ms: {:?}",
        state.match_state.match_presentation.power_bar_anim,
    );

    super::sim_tick::apply_trigger_effects(state, &pause_effects);

    log::info!("Load: restored simulation from {}", path.display());
}
