use crate::app::match_runtime::sim_host::SimWrite;
use std::collections::{BTreeMap, HashMap};

use crate::app::loading::init;
use crate::app::presentation::render;
use crate::map::basic::BasicSection;
use crate::map::houses::HouseRoster;
use crate::render::radar::minimap::MinimapRenderer;
use crate::render::selection_overlay::SelectionOverlay;
use crate::ui::game_screen::GameScreen;
use crate::ui::sidebar::SidebarTab;

use crate::app::AppState;

const CLEAR_COLOR: wgpu::Color = wgpu::Color {
    r: 0.02,
    g: 0.04,
    b: 0.12,
    a: 1.0,
};

pub(crate) fn sync_in_game_options_speed_from_sim(
    match_state: &mut crate::app::match_runtime::state::MatchState,
) {
    let world = match_state.sim_runtime.runtime().map(|rt| &rt.simulation);
    mirror_world_speed(&mut match_state.match_presentation.in_game_options, world);
}

pub(crate) fn mirror_world_speed(
    options: &mut crate::ui::shell::in_game_options_state::InGameOptionsState,
    world: Option<&crate::sim::world::Simulation>,
) {
    if let Some(game_speed) =
        world.and_then(crate::sim::world::Simulation::projected_in_game_options_speed)
    {
        options.game_speed = u32::from(game_speed);
    }
}

pub(crate) fn fallback_map_load_result() -> init::MapLoadResult {
    init::MapLoadResult {
        pending_atlases: None,
        scenario: init::ScenarioLoadInputs {
            campaign_names: None,
            startup: crate::app::match_bootstrap::LoadingStartup::Generic {
                selected_map_file: "fallback".to_string(),
            },
            map_source: crate::map::source::LoadedMapSource::LegacyFallback {
                label: "fallback".to_string(),
            },
            map_hash: None,
            basic: BasicSection::default(),
            ranking: crate::map::ranking::RankingSection::default(),
            terrain_grid: None,
            resolved_terrain: None,
            simulation: None,
            overlays: Vec::new(),
            terrain_objects: Vec::new(),
            house_roster: HouseRoster::default(),
            rules: None,
            map_lighting_config: crate::map::lighting::LightingConfig::default(),
            theater_name: "TEMPERATE".to_string(),
            theater_ext: "tem".to_string(),
            sandbox_full_visibility: false,
            opening_view_cell: None,
            camera_anchor_x: 0.0,
            camera_anchor_y: 0.0,
        },
        presentation: init::PresentationLoadAssets {
            tile_atlas: None,
            building_zshape: None,
            unit_atlas: None,
            palette_set: None,
            sprite_atlas: None,
            overlay_atlas: None,
            bridge_atlas: None,
            sidebar_cameo_atlas: None,
            sidebar_chrome: None,
            match_layout_ini: None,
            map_layout_parts: Vec::new(),
            #[cfg(feature = "phobos")]
            sw_sidebar_ui: crate::rules::phobos_sw_sidebar::SuperWeaponSidebarUi::default(),
            #[cfg(feature = "phobos")]
            center_pause_menu_background: false,
            #[cfg(feature = "phobos")]
            sw_sidebar_art: None,
            outcome_banner_side_art: None,
            end_game_banner: None,
            software_cursor: None,
            overlay_names: BTreeMap::new(),
            overlay_radar_colors: HashMap::new(),
            house_color_map: HashMap::new(),
            lighting_grid: crate::map::lighting::CellLightGrid::new(),
            csf: None,
            fnt_file: None,
        },
        asset_manager: None,
    }
}

pub(crate) struct MapPresentationInputs {
    pub(crate) campaign_names: Option<crate::rules::campaign_loading::CampaignScenarioNames>,
    pub(crate) basic: BasicSection,
    pub(crate) ranking: crate::map::ranking::RankingSection,
    pub(crate) source: crate::map::source::LoadedMapSource,
    pub(crate) map_hash: Option<u64>,
    pub(crate) terrain_grid: Option<crate::map::terrain::TerrainGrid>,
    pub(crate) overlays: Vec<crate::map::overlay::OverlayEntry>,
    pub(crate) terrain_objects: Vec<crate::map::overlay::TerrainObject>,
    pub(crate) house_roster: HouseRoster,
    pub(crate) lighting_config: crate::map::lighting::LightingConfig,

    pub(crate) lighting_events: Option<Vec<crate::sim::light_sources::LightingEvent>>,
    pub(crate) theater_name: String,
    pub(crate) theater_ext: String,
}

pub(crate) fn resolve_status_texts(
    frontend: &crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    process_assets: &crate::app::process_assets::ProcessAssets,
) {
    let ares_status_texts = crate::app::state::active_rules(frontend, match_state)
        .filter(|rules| rules.ares())
        .map(|rules| {
            crate::app::presentation::sidebar_build::ares_status_texts(rules, |label| {
                process_assets.csf_text(label)
            })
        });
    let status_texts = crate::app::presentation::state::StatusTexts::resolve(process_assets);
    let presentation = &mut match_state.match_presentation;
    presentation.ares_status_texts = ares_status_texts;
    presentation.status_texts = status_texts;
}

pub(crate) fn install_world_presentation(
    platform: &crate::app::PlatformState,
    renderer: &mut crate::app::renderer_state::RendererState,
    frontend: &mut crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    process_assets: &mut crate::app::process_assets::ProcessAssets,
    persistence: &crate::app::persistence::PersistenceState,
    map: MapPresentationInputs,
    assets: init::PresentationLoadAssets,
) {
    if let Some(names) = map.campaign_names {
        match_state.campaign_names = names;
    }
    match_state.map_basic = map.basic;
    match_state.map_ranking = map.ranking;
    match_state.loaded_map_source = Some(map.source);
    match_state.loaded_map_hash = map.map_hash;
    match_state.match_presentation.terrain_grid = map.terrain_grid;
    frontend.shell_preview_overlay_registry = match_state
        .sim_runtime
        .runtime()
        .map(|runtime| runtime.resources.rules.retain_overlay_registry());

    match_state.match_presentation.unit_motion.clear();
    match_state.match_presentation.combat_lights.clear();
    renderer.performance_overlay.clear_simulation_rate();
    match_state.match_presentation.lasers.clear_on_load();

    match_state
        .match_presentation
        .flying_credits
        .borrow_mut()
        .clear_on_load();
    match_state.match_presentation.talk_bubble.clear_on_load();
    match_state
        .match_presentation
        .electric_bolts
        .clear_on_load();
    match_state.match_presentation.airstrike_shades = Default::default();
    match_state.match_presentation.pixel_fx.clear_on_load();
    if let Some(runtime) = match_state.sim_runtime.runtime() {
        match_state
            .match_presentation
            .detail
            .borrow_mut()
            .configure_normal(&runtime.resources.rules.general.detail);
    }
    match_state.match_presentation.line_trails.clear_on_load();
    match_state.match_presentation.hidden_super_anims.clear();
    match_state.match_presentation.super_timer_blinks.clear();
    match_state.match_presentation.super_timer_next_flip_ms = None;
    match_state.match_presentation.super_timer_dock.reset();
    sync_in_game_options_speed_from_sim(match_state);

    match_state.match_presentation.tile_atlas = assets.tile_atlas;
    match_state.match_presentation.building_zshape = assets.building_zshape;

    match_state.match_presentation.atlas_growth.cancel();
    match_state.match_presentation.atlas_check = Default::default();
    match_state.match_presentation.unit_atlas = assets.unit_atlas;

    *renderer.vxl_pose_frame_cache.borrow_mut() = Default::default();

    *renderer.model_frame.borrow_mut() = Default::default();
    match_state.match_presentation.palette_set = assets.palette_set;
    match_state.match_presentation.surface_palette = Default::default();
    match_state.match_presentation.sprite_atlas = assets.sprite_atlas;

    match_state
        .match_presentation
        .zshape_skips
        .get_mut()
        .forget_frames();
    match_state.match_presentation.overlay_atlas = assets.overlay_atlas;
    match_state.match_presentation.bridge_atlas = assets.bridge_atlas;
    match_state.match_presentation.sidebar_cameo_atlas = assets.sidebar_cameo_atlas;
    match_state.match_presentation.sidebar_chrome = assets.sidebar_chrome;

    #[cfg(target_os = "android")]
    {
        crate::touch_hud::set_enabled(persistence.options_profile.touch_controls);
        crate::app::App::sync_zoom_pass(platform, renderer, &persistence.options_profile);
    }

    crate::app::presentation::player_layout::install(
        platform,
        frontend,
        match_state,
        persistence,
        assets.match_layout_ini,
        assets.map_layout_parts,
    );
    #[cfg(feature = "phobos")]
    {
        match_state.match_presentation.center_pause_menu_background =
            assets.center_pause_menu_background;
        match_state.match_presentation.sw_sidebar_art = assets.sw_sidebar_art;
        let significance = match_state
            .match_presentation
            .sw_sidebar
            .required_significance;
        match_state
            .match_presentation
            .sw_sidebar
            .configure(assets.sw_sidebar_ui, significance);
        match_state
            .match_presentation
            .sidebar_projection
            .model
            .reset_sw_sidebar();
    }
    match_state.match_presentation.outcome_banner_side_art = assets.outcome_banner_side_art;
    resolve_status_texts(frontend, match_state, process_assets);
    match_state.match_presentation.end_game_banner = assets.end_game_banner;

    if crate::app::state::active_rules(frontend, match_state).is_some_and(|rules| rules.ares()) {
        let side = match_state
            .sim_runtime
            .runtime()
            .map_or(-1, |runtime| runtime.simulation.session().scenario_side());
        let pair = process_assets.side_dialog_background(side);
        if frontend.shell_dialog_background != pair {
            frontend.shell_dialog_background = pair;
            frontend.skirmish_shell_chrome = None;
        }
    }

    if let Some(ref fnt) = assets.fnt_file
        && !renderer.bit_font.is_built_from(fnt)
    {
        renderer.bit_font = crate::render::bit_font::BitFont::from_fnt(
            &renderer.gpu.device,
            &renderer.gpu.queue,
            &renderer.batch_renderer,
            fnt,
        );
    }

    match_state.match_presentation.radar_anim = None;
    match_state.match_presentation.radar_animation_source = None;
    match_state.match_presentation.radar_content_insets = None;
    match_state.match_presentation.has_radar = false;
    match_state.match_presentation.loaded_radar_housing = None;
    match_state.match_presentation.software_cursor = assets.software_cursor;
    match_state
        .match_presentation
        .overlays
        .replace_from_source(map.overlays);
    match_state.match_presentation.terrain_objects = map.terrain_objects;
    match_state.match_presentation.overlay_names = assets.overlay_names;
    match_state.match_presentation.overlay_radar_colors = assets.overlay_radar_colors;
    match_state.match_presentation.house_color_map = assets.house_color_map;

    match_state.match_presentation.relation_colors = false;
    match_state.match_presentation.team_colors = false;
    match_state.match_presentation.team_by_owner = None;
    match_state.match_presentation.relation_color_map = None;

    let saved_timers = persistence.options_profile.superweapon_building_timers;
    match_state.match_presentation.superweapon_building_timers = saved_timers;

    let help = persistence.options_profile.convenience_help;
    match_state.match_presentation.convenience_help = help;
    match_state.sim_runtime.show_status_rows(help);
    match_state.match_presentation.house_roster = map.house_roster;
    process_assets.csf = assets.csf;
    match_state.match_presentation.theater_name = map.theater_name;
    match_state.match_presentation.theater_ext = map.theater_ext;

    let live = match_state.sim_runtime.runtime().and_then(|runtime| {
        runtime
            .view()
            .resolved_terrain()
            .map(|terrain| (terrain, &runtime.simulation))
    });
    let presentation = &mut match_state.match_presentation;
    presentation.lighting.install(
        assets.lighting_grid,
        map.lighting_config,
        presentation.in_game_options.detail_level,
        live,
        map.lighting_events.as_deref(),
    );

    let (playfield_bounds, playfield_revision) =
        crate::app::input::camera::playfield_presentation_authority(&match_state.sim_runtime);
    let minimap = match_state
        .match_presentation
        .terrain_grid
        .as_ref()
        .map(|grid| {
            let runtime = match_state.sim_runtime.runtime();
            let overlay_registry =
                runtime.map(|runtime| runtime.resources.rules.overlay_registry());
            let rules = runtime.map(|runtime| &runtime.resources.rules);
            let overlay_data = build_minimap_overlay_data(
                match_state.match_presentation.overlays.as_slice(),
                &match_state.match_presentation.terrain_objects,
                overlay_registry,
                rules,
            );
            MinimapRenderer::new(
                &renderer.gpu.device,
                &renderer.gpu.queue,
                &renderer.batch_renderer,
                grid,
                runtime,
                &overlay_data,
                &match_state.match_presentation.overlay_radar_colors,
                &match_state.match_presentation.theater_name,
                playfield_bounds,
                playfield_revision,
            )
        });
    match_state.match_presentation.minimap = minimap;

    let picture_sizes = match_state.sim_runtime.runtime().map_or(
        crate::render::interface_picture::PictureSizes::None,
        |runtime| {
            crate::render::interface_picture::PictureSizes::Art(runtime.resources.rules.art())
        },
    );
    match_state.match_presentation.selection_overlay = Some(SelectionOverlay::new(
        &renderer.gpu,
        &renderer.batch_renderer,
        process_assets.manager(),
        picture_sizes,
    ));

    #[cfg(feature = "phobos")]
    if let Some(assets) = process_assets.manager()
        && let Some(rules) = match_state
            .sim_runtime
            .runtime()
            .map(|runtime| &runtime.resources.rules)
        && let Some(overlay) = match_state.match_presentation.selection_overlay.as_mut()
    {
        overlay.load_digital_display_shapes(
            &renderer.gpu.device,
            &renderer.gpu.queue,
            &renderer.batch_renderer,
            assets,
            rules.digital_display_types().types(),
            crate::render::interface_picture::PictureSizes::Art(rules.art()),
        );
    }

    if let Some(assets) = process_assets.manager()
        && let Some(rules) = match_state
            .sim_runtime
            .runtime()
            .map(|runtime| &runtime.resources.rules)
        && let Some(overlay) = match_state.match_presentation.selection_overlay.as_mut()
    {
        overlay.load_insignia_shapes(
            &renderer.gpu.device,
            &renderer.gpu.queue,
            &renderer.batch_renderer,
            assets,
            rules,
        );
    }

    if let Some(assets) = process_assets.manager()
        && let Some(rules) = match_state
            .sim_runtime
            .runtime()
            .map(|runtime| &runtime.resources.rules)
        && rules.ares_form()
        && let Some(overlay) = match_state.match_presentation.selection_overlay.as_mut()
    {
        overlay.load_ares_bomb_images(
            &renderer.gpu.device,
            &renderer.gpu.queue,
            &renderer.batch_renderer,
            assets,
            rules,
        );
    }

    #[cfg(feature = "phobos")]
    match_state
        .match_presentation
        .placement_preview_art
        .borrow_mut()
        .reset();

    let beacon_side =
        crate::app::presentation::sidebar_render::current_sidebar_side(frontend, match_state);
    let beacon_ares =
        crate::app::state::active_rules(frontend, match_state).is_some_and(|rules| rules.ares());
    match_state.match_presentation.beacon_art = process_assets.manager().and_then(|assets| {
        let runtime = match_state.sim_runtime.runtime()?;
        let sim = &runtime.simulation;
        let colors = &match_state.match_presentation.house_color_map;
        let ramps: Vec<_> = sim
            .houses()
            .order()
            .iter()
            .map(|house| {
                let index = colors
                    .get(sim.interner().resolve(*house))
                    .copied()
                    .unwrap_or(crate::rules::house_colors::NO_REMAP);
                *runtime.resources.rules.house_color_ramps.ramp(index)
            })
            .collect();
        let unit_palette = crate::map::theater::load_theater_unit_and_iso_palettes(
            assets,
            &match_state.match_presentation.theater_name,
        )
        .map(|(unit, _)| unit);
        Some(crate::render::beacon_art::BeaconArt::new(
            &renderer.gpu.device,
            &renderer.gpu.queue,
            &renderer.batch_renderer,
            assets,
            beacon_side,
            beacon_ares,
            unit_palette.as_ref(),
            &ramps,
            crate::render::interface_picture::PictureSizes::Art(runtime.resources.rules.art()),
        ))
    });
    let shroud_buffer = process_assets.manager().and_then(|assets| {
        let grid = match_state.sim_runtime.runtime()?.simulation.path_grid()?;
        let shp =
            crate::assets::shp_file::ShpFile::from_bytes(assets.get_ref("shroud.shp")?).ok()?;
        let (frame_pixels, cw, ch) = crate::render::shroud_buffer::extract_shp_brightness(&shp);
        let mut buffer = crate::render::shroud_buffer::ShroudBuffer::new(
            &renderer.gpu.device,
            &renderer.gpu.queue,
            [
                renderer.render_width(&frontend.screen),
                renderer.render_height(&frontend.screen),
            ],
            [grid.width(), grid.height()],
            frame_pixels,
            [cw, ch],
            crate::render::shroud_buffer::SHROUD_EDGE_LUT,
        );
        buffer.set_translucent_fog(&renderer.gpu.queue, platform.translucent_fog_enabled());

        let fog = crate::assets::shp_file::ShpFile::from_bytes(assets.get_ref("fog.shp")?).ok()?;
        let (frames, width, height) = crate::render::shroud_buffer::extract_shp_brightness(&fog);
        buffer.install_fog_frames(
            &renderer.gpu.device,
            &renderer.gpu.queue,
            frames,
            [width, height],
        );
        Some(buffer)
    });
    match_state.match_presentation.shroud_buffer = shroud_buffer;
}

pub(crate) fn finish_fresh_scenario_read(state: &mut AppState, mut result: init::MapLoadResult) {
    assert!(
        result.pending_atlases.is_none(),
        "install requires completed presentation"
    );

    result
        .scenario
        .basic
        .resolve_retained_destinations(&state.match_state.map_basic);
    let action_movie = result.scenario.startup.campaign().and_then(|startup| {

        if !startup.plays_action_movie() {
            return None;
        }
        let name = result.scenario.basic.action.as_deref()?;
        let movies = state.process_assets.native_rules()?.movies();
        movies.name(movies.find_index(name)).map(str::to_owned)
    });
    if let Some(movie) = action_movie {
        if let Some(manager) = result.asset_manager.take() {
            state.process_assets.return_from_loading(manager);
        }
        crate::app::loading::pump::clear_loading_state(
            &mut state.renderer,
            &mut state.frontend,
            &mut state.process_assets,
        );
        crate::app::App::start_fullscreen_movie(
            state,
            &movie,
            crate::app::frontend::fullscreen_movie::MovieReturn::CampaignLoaded(Box::new(result)),
        );
    } else {
        apply_map_load_result(state, result);
    }
}

pub(crate) fn apply_map_load_result(state: &mut AppState, result: init::MapLoadResult) {

    crate::app::match_runtime::sim_tick::finish_threaded_frame(state);
    crate::app::match_runtime::scenario_pause::reset_clock(
        &mut state.match_state.match_presentation,
    );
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
    crate::app::input::dispatch::selection_navigation::reset_for_world_replacement(
        &mut state.match_state.input,
    );

    crate::app::loading::pump::present_game_mode_blank(
        &state.platform,
        &state.renderer,
        &state.match_state,
    );

    state.audio.cancel_scenario_theme_request();
    let startup = result.scenario.startup;
    let returns_scenario_rng_to_multiplayer_shell = startup.launch_session().is_some();

    state.match_state.scenario_elapsed_clock.reset();
    #[cfg(feature = "telemetry-dashboard")]
    crate::app::telemetry_capture::reset_observation(&mut state.diag, &mut state.match_state);
    crate::app::loading::pump::clear_loading_state(
        &mut state.renderer,
        &mut state.frontend,
        &mut state.process_assets,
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
    let incoming = result.scenario.simulation.zip(result.scenario.rules);
    if let Some(sfx) = state.audio.sfx_player.as_mut() {

        sfx.stop_all();
    }
    if incoming.is_some() {

        state
            .frontend
            .random_map_retention
            .discard_pending_mapgen_on_simulation_install();
    } else if let Some(outgoing) = state.match_state.sim_runtime.take_runtime() {

        let continuation = outgoing.simulation.mapgen_continuation_for_fresh_load();
        state
            .frontend
            .random_map_retention
            .publish_mapgen_continuation(None, continuation);

        state
            .match_state
            .session
            .retake_mode_from_world(outgoing.simulation.session().game_mode());
    }
    state
        .match_state
        .sim_runtime
        .install(incoming.map(|(mut simulation, rules)| {
            simulation.install_fresh_process_main(&state.frontend.frontend_main_rng);
            simulation.publish_scenario_started();
            simulation.configure_match_execution();
            crate::sim::runtime::SimRuntime {
                simulation,
                resources: crate::sim::runtime::SimResources {
                    terrain_template: result.scenario.resolved_terrain,
                    rules,
                }
                .into(),
            }
        }));
    if let Some(runtime) = state.match_state.sim_runtime.runtime() {
        state
            .match_state
            .session
            .hand_mode_to_world(runtime.simulation.session().game_mode());
    }
    crate::app::audio_runtime::bind_match_eva_context(
        &state.match_state.sim_runtime,
        &mut state.audio,
    );

    if let Some(manager) = result.asset_manager {
        state.process_assets.return_from_loading(manager);
    }
    let lighting_events = state
        .match_state
        .sim_runtime
        .write_sim(SimWrite::Presentation)
        .map(|runtime| runtime.simulation.take_lighting_events());
    install_world_presentation(
        &state.platform,
        &mut state.renderer,
        &mut state.frontend,
        &mut state.match_state,
        &mut state.process_assets,
        &state.persistence,
        MapPresentationInputs {
            campaign_names: result.scenario.campaign_names,
            basic: result.scenario.basic,
            ranking: result.scenario.ranking,
            source: result.scenario.map_source,
            map_hash: result.scenario.map_hash,
            terrain_grid: result.scenario.terrain_grid,
            overlays: result.scenario.overlays,
            terrain_objects: result.scenario.terrain_objects,
            house_roster: result.scenario.house_roster,
            lighting_config: result.scenario.map_lighting_config,
            lighting_events,
            theater_name: result.scenario.theater_name,
            theater_ext: result.scenario.theater_ext,
        },
        result.presentation,
    );
    if let Some(rules) = crate::app::state::active_rules(&state.frontend, &state.match_state) {
        state
            .match_state
            .match_presentation
            .voxel_images
            .borrow_mut()
            .start_scenario(|type_id| {
                rules
                    .object(type_id)
                    .is_some_and(|object| object.voxel_image_load().is_some())
            });
    }
    state
        .match_state
        .match_presentation
        .sinking_waterlines
        .borrow_mut()
        .clear();

    let wall_ms =
        crate::app::diagnostics::state::radar_presentation_ms(&state.diag, &state.match_state);
    state
        .match_state
        .match_presentation
        .power_bar_anim
        .reset(wall_ms);
    state
        .match_state
        .match_presentation
        .sidebar_projection
        .model
        .reset_cameo_seed();
    let owner = state.match_state.local_player_owner().map(str::to_owned);
    state
        .match_state
        .match_presentation
        .sidebar_projection
        .model
        .start_scenario_credits_counter(owner.as_deref());
    if let Some(runtime) = state.match_state.sim_runtime.write_sim(SimWrite::Lifecycle) {
        runtime
            .simulation
            .set_input_delay_ticks(state.match_state.configured_input_delay_ticks);
    }

    let (tactical_x, tactical_y, tactical_width, tactical_height) =
        crate::app::input::camera::tactical_viewport_px(
            &state.platform,
            &state.renderer,
            &state.frontend.screen,
            &state.match_state.match_presentation,
            &state.persistence,
        );
    let (centring_width, centring_height) = crate::app::input::camera::tactical_centring_size(
        &state.platform,
        &state.renderer,
        &state.frontend.screen,
        &state.match_state.match_presentation,
        &state.persistence,
    );
    let (camera_x, camera_y) = crate::app::input::camera::tactical_camera_top_left(
        (
            result.scenario.camera_anchor_x,
            result.scenario.camera_anchor_y,
        ),
        centring_width as f32,
        centring_height as f32,
        state.match_state.input.zoom_level,
    );
    crate::app::input::camera::reset_camera_for_new_scenario(&mut state.match_state.input);
    state.match_state.input.cursor_visibility.reset();
    crate::app::input::camera::set_camera_position(
        &mut state.match_state.input,
        (camera_x, camera_y),
    );

    crate::app::input::camera::seed_view_bookmarks_from_opening_view(
        &state.platform,
        &state.renderer,
        &state.frontend.screen,
        &mut state.match_state,
        &state.persistence,
        result.scenario.opening_view_cell,
    );
    state.match_state.input.reset_targeting_for_new_world();
    state.match_state.match_presentation.active_sidebar_tab = SidebarTab::default_active_tab();

    crate::app::input::chrome_input::build_for_match(&mut state.match_state.match_presentation);

    let mut message_list = crate::ui::messages::MessageList::scenario();
    let shell = crate::app::persistence::options_profile::RETAIL_SHELL_SIZE;
    if (
        state.renderer.render_width(&state.frontend.screen),
        state.renderer.render_height(&state.frontend.screen),
    ) != (shell.width, shell.height)
    {
        message_list.set_width(tactical_width as i32);
    }
    state.match_state.match_presentation.message_list = message_list;
    crate::app::input::messages::post_layout_problem(
        &state.platform,
        &state.renderer,
        &state.diag,
        &state.frontend,
        &mut state.match_state,
        &state.process_assets,
        &mut state.audio.sfx_player,
        &state.persistence,
    );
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
    state.match_state.match_presentation.chat = Default::default();

    state.match_state.match_presentation.beacons = Default::default();
    state
        .match_state
        .match_presentation
        .sidebar_gadget_state
        .clear_for_new_scenario();
    state.match_state.input.cancel_minimap_press();
    state.match_state.input.tactical_mouse.reset_for_new_view();
    state.match_state.input.keys_held.clear();
    state.match_state.input.cursor_x = tactical_x as f32 + tactical_width as f32 * 0.5;
    state.match_state.input.cursor_y = tactical_y as f32 + tactical_height as f32 * 0.5;
    state.platform.frame_pacer.reset_for_new_world();
    state.match_state.input.queued_order_mode = render::OrderMode::Move;
    state.match_state.match_audio.reset_for_new_match();
    state.match_state.sandbox_full_visibility = result.scenario.sandbox_full_visibility;

    let music_now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    crate::app::audio_runtime::bind_match_theme_context(
        &state.match_state,
        &state.process_assets,
        &mut state.audio,
    );
    if let Some(assets) = state.process_assets.manager() {
        state.audio.request_scenario_theme(
            state.match_state.map_basic.theme.as_deref(),
            assets,
            music_now_ms,
        );
    }

    let mut initial_replay_effects = Vec::new();
    let jol_start = matches!(&startup, crate::app::match_bootstrap::LoadingStartup::DirectJol(_));
    let installation = match startup {
        crate::app::match_bootstrap::LoadingStartup::Campaign(prepared) => {
            let installed = state.match_state.startup.acknowledge_campaign(
                &prepared,
                state
                    .match_state
                    .sim_runtime
                    .runtime()
                    .map(|rt| &rt.simulation),
                matches!(state.frontend.screen, GameScreen::Loading),
            );

            if installed.is_ok()
                && let Some(record) = prepared.carry_over()
                && let Some(runtime) = state.match_state.sim_runtime.write_sim(SimWrite::Lifecycle)
            {
                runtime
                    .simulation
                    .restore_campaign_carry_over(record, &runtime.resources.rules);
            }
            installed
        }
        crate::app::match_bootstrap::LoadingStartup::Accepted(prepared) => {
            state.match_state.startup.acknowledge(
                prepared,
                state
                    .match_state
                    .sim_runtime
                    .runtime()
                    .map(|rt| &rt.simulation),
                matches!(state.frontend.screen, GameScreen::Loading),
            )
        }
        crate::app::match_bootstrap::LoadingStartup::DirectJol(prepared) => {
            state.match_state.startup.clear();
            state
                .match_state
                .loaded_map_source
                .as_ref()
                .zip(state.match_state.sim_runtime.runtime())
                .ok_or_else(|| "JOL startup did not install a local world".to_owned())
                .and_then(|(source, runtime)| {
                    let actual =
                        crate::net::jol_scenario::content_for(source, &runtime.resources.rules)
                            .map_err(|error| error.to_string())?;
                    crate::net::jol_scenario::require_content(&prepared.content, &actual)
                        .map_err(|error| error.to_string())
                })
        }
        crate::app::match_bootstrap::LoadingStartup::Replay { .. }
        | crate::app::match_bootstrap::LoadingStartup::AuthoredCampaignReplay { .. } => {
            state.match_state.startup.clear();
            let playback = match (
                state.match_state.sim_runtime.write_sim(SimWrite::Lifecycle),
                state.match_state.loaded_map_source.as_ref(),
                state.match_state.loaded_map_hash,
            ) {
                (Some(runtime), Some(source), Some(map_hash)) => state
                    .match_state
                    .match_diagnostics
                    .install_playback(runtime, source, map_hash),
                _ => Err(anyhow::anyhow!(
                    "replay loader did not install an authored world"
                )),
            };
            match playback {
                Ok(effects) => initial_replay_effects = effects,
                Err(error) => {
                    log::error!("Replay startup failed: {error:#}");
                    let message = if matches!(
                        startup,
                        crate::app::match_bootstrap::LoadingStartup::AuthoredCampaignReplay { .. }
                    ) {
                        crate::i18n::tr("JIM:CampaignReplayUnavailable")
                    } else {
                        format!("Replay startup failed: {error:#}")
                    };
                    state.frontend.external_launch_error = Some(message);
                }
            }

            Ok(())
        }
        crate::app::match_bootstrap::LoadingStartup::UnverifiedLegacy { session, .. } => {
            state.match_state.startup.install_legacy(session);
            Ok(())
        }
        crate::app::match_bootstrap::LoadingStartup::Generic { .. } => {
            state.match_state.startup.clear();
            Ok(())
        }
    };
    match installation {
        Ok(()) => {
            if jol_start
                && let Some(runtime) = state.match_state.sim_runtime.write_sim(SimWrite::Lifecycle)
            {
                runtime.simulation.enable_jol_local_orders();
            }
            let now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
            state.match_state.scenario_elapsed_clock.start(now_ms);

            state.match_state.match_presentation.modal_latch = true;
            state.frontend.screen = GameScreen::InGame;

            state.frontend.skirmish_shell_chrome = None;

            state.frontend.main_menu_shell_chrome = None;

            crate::app::frontend::skirmish_shell_render::prepare_in_game_pictures(
                &state.renderer,
                &mut state.frontend,
                &state.match_state,
                (state.platform.game_config.as_ref()).map(|config| config.paths.settings_dir()),
            );
            if !initial_replay_effects.is_empty() {
                crate::app::match_runtime::sim_tick::apply_trigger_effects(
                    state,
                    &initial_replay_effects,
                );
            }
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            crate::web::match_started();
            if returns_scenario_rng_to_multiplayer_shell {
                state
                    .frontend
                    .multiplayer_shell_runtime
                    .mark_gameplay_scenario_return_pending();
            }
            log::info!("Transitioned to InGame after scenario installation");
        }
        Err(err) => {
            state.match_state.startup.clear();
            if jol_start {
                log::warn!("JOL local scenario installation failed: {err}");
                crate::app::jol_game::abort_start(state, jimao_jol_protocol::StartFailure::ContentMismatch, true);
                return;
            }
            state.frontend.screen = GameScreen::MissionResult {
                title: crate::i18n::tr("JIM:StartupRejected"),
                detail: err.clone(),
            };
            log::error!("Scenario installation rejected startup: {err}");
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

pub(crate) fn build_minimap_overlay_data(
    overlays: &[crate::map::overlay::OverlayEntry],
    terrain_objects: &[crate::map::overlay::TerrainObject],
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) -> Vec<crate::render::radar::minimap::MinimapOverlayDatum> {
    use crate::render::radar::minimap::{
        MinimapCellRadarSource, MinimapOverlayDatum, OverlayClassification, minimap_overlay_datum,
    };

    let mut data = Vec::with_capacity(overlays.len() + terrain_objects.len());

    for entry in overlays {
        data.push(minimap_overlay_datum(
            entry.rx,
            entry.ry,
            entry.overlay_id,
            entry.frame,
            overlay_registry,
            rules,
        ));
    }

    for obj in terrain_objects {
        data.push(MinimapOverlayDatum {
            rx: obj.rx,
            ry: obj.ry,
            classification: OverlayClassification::TerrainObject,
            source: MinimapCellRadarSource::TerrainObject,
        });
    }

    data
}

pub(crate) fn clear_screen(encoder: &mut wgpu::CommandEncoder, view: &wgpu::TextureView) {
    let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Clear Pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(CLEAR_COLOR),
                store: wgpu::StoreOp::Store,
            },
            depth_slice: None,
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
}

#[cfg(all(test, tests_app))]
mod game_speed_tests {
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::house_state::HouseState;
    use crate::sim::world::Simulation;

    #[test]
    fn loaded_lobby_speed_projection_includes_due_transition() {
        let mut sim = Simulation::new();
        let owner = sim.intern("Local");
        sim.houses_mut_for_test()
            .register(HouseState::new(owner, 0, None, true, 0, 10));
        sim.queue_command(CommandEnvelope::new(
            owner,
            1,
            Command::SetGameSpeed { speed: 4 },
        ));

        assert_eq!(sim.projected_in_game_options_speed(), Some(4));
    }
}
