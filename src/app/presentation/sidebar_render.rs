use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::input::commands::preferred_local_owner_name;
use crate::app::sidebar_projection::SidebarViewInputs;
use crate::sim::production;
use crate::ui::sidebar::{self, ArtKey, SidebarPart, SidebarView};

use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
pub(crate) use crate::app::presentation::sidebar_build::{
    build_command_bar_instances, build_sidebar_cameo_instances, build_sidebar_chrome_instances,
};
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::ui::game_screen::GameScreen;

pub(crate) fn current_sidebar_view(presentation: &MatchPresentationState) -> Option<&SidebarView> {
    presentation.sidebar_projection.view()
}

pub(crate) fn current_sidebar_layout(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    persistence: &PersistenceState,
) -> sidebar::SidebarLayout {
    match current_sidebar_view(presentation) {
        Some(view) => view.layout,
        None => sidebar::compute_layout_with_spec(
            presentation.sidebar_layout_spec,
            crate::app::state::sidebar_frame(
                platform,
                persistence,
                renderer,
                screen,
                &presentation.sidebar_layout_spec,
            ),
        ),
    }
}

pub(crate) fn counter_credits(sim: &crate::sim::world::Simulation, owner: &str) -> i32 {
    production::credits_for_owner(sim, owner).max(0)
}

pub(crate) fn advance_sidebar_credits(
    frontend: &FrontendState,
    match_state: &mut MatchState,
    visits: u64,
) {
    if visits == 0 {
        return;
    }
    let Some(owner_name) = preferred_local_owner_name(match_state) else {
        return;
    };
    let Some(sim) = match_state
        .sim_runtime
        .presentation()
        .map(|rt| &rt.simulation)
    else {
        return;
    };
    if sim.interner().get(&owner_name).is_some_and(|owner| {
        crate::app::presentation::observer_strip::shows_observer_sidebar(sim, owner)
    }) {

        let seconds = match_state
            .scenario_elapsed_clock
            .elapsed_seconds(crate::app::match_runtime::frame_pacer::wall_clock_ms());
        match_state
            .match_presentation
            .sidebar_projection
            .model
            .set_observer_clock(&owner_name, seconds);
        return;
    }
    let credits = counter_credits(sim, &owner_name);
    let projection = &mut match_state.match_presentation.sidebar_projection;
    let mut last_step = None;
    for _ in 0..visits {
        let Some(step) = projection.model.advance_credits(&owner_name, credits) else {
            break;
        };
        last_step = Some(step);
    }
    let Some(tick) = last_step else {
        return;
    };

    let Some(sound_id) = crate::app::state::active_rules(frontend, match_state).and_then(|rules| {
        crate::app::sidebar_projection::credit_tick_sound(&rules.general.credit_ticks, tick)
            .map(|name| rules.sound_name(name))
    }) else {
        return;
    };
    match_state
        .match_audio
        .sound_events
        .push(crate::audio::events::GameSoundEvent::CreditTick { sound_id });
}

fn apply_cameo_transitions(
    transitions: crate::ui::sidebar::cameo_order::CameoTransitions,
    active_tab: &mut sidebar::SidebarTab,
    gadgets: &mut crate::ui::sidebar::gadget_flash::SidebarGadgetState,
) {
    for tab in sidebar::SidebarTab::all() {
        if let Some(disabled) = transitions.tab_button_disabled(tab) {
            gadgets.set_tab_disabled(tab.tab_index(), disabled);
        }
    }
    if let Some(destination) = transitions.active_tab_destination() {
        *active_tab = destination;
    }
}

pub(crate) fn refresh_sidebar_projection(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
) {
    refresh_projection(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        audio,
        persistence,
        false,
    );
}

pub(crate) fn republish_sidebar_projection(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
) {
    refresh_projection(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        audio,
        persistence,
        true,
    );
}

pub(crate) fn sidebar_layout_spec(
    platform: &PlatformState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> crate::ui::sidebar::SidebarChromeLayoutSpec {
    let theme = current_sidebar_theme(frontend, match_state);
    let map_picture = platform.capture_presentation.map_picture;
    let presentation = &match_state.match_presentation;
    let custom = frontend.mods.battle_hud();
    let built_in = presentation.mod_layout_ini.is_none()
        && presentation.player_layout_text.iter().all(u8::is_ascii_whitespace)
        && presentation.layout_edit.is_none();
    #[cfg(any(
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    let built_in = built_in && !crate::app::mobile_hud::active();
    if !map_picture && (frontend.mods.battle_hud_declared() || built_in) {
        let window = platform.capture_client_size.unwrap_or_else(|| platform.window.inner_size());
        let scale = platform.window.scale_factor().max(1.0) as f32;
        let logical_width = window.width as f32 / scale;
        let logical_height = window.height as f32 / scale;
        let touch = cfg!(target_os = "android");
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let touch = touch || crate::web::browser_touch_controls();
        let compact = touch || logical_height < 480.0 || logical_width < 900.0;
        let prefs = custom.map_or_else(Default::default, |hud| hud.layout_for(compact));
        let size = persistence.sidebar_size(platform.capture_choices());
        let requested_scale = size.percent(window.width, window.height) as f32 / 100.0;
        let available_height = window.height as f32 / requested_scale.max(scale);
        let configured_columns = persistence.options_profile.sidebar_columns.count();
        let columns = prefs.slots.map_or(configured_columns, usize::from);
        return sidebar::SidebarChromeLayoutSpec::battle_hud(
            theme,
            sidebar::BattleHudSettings {
                compact,
                available_height,
                panel_width: prefs.panel_width,
                minimap_size: prefs.minimap_size,
                margin: prefs.margin,
                gap: prefs.gap,
                columns,
                show_minimap: prefs.show_minimap.unwrap_or(true),
                show_resources: prefs.show_resource_strip.unwrap_or(true),
                dock: if prefs.dock == Some(crate::ui::battle_hud_mod::HudDock::Left) {
                    sidebar::Edge::Left
                } else {
                    sidebar::Edge::Right
                },
            },
        );
    }

    let mut spec = crate::ui::sidebar::SidebarChromeLayoutSpec::for_theme_and_positions(
        theme,
        gdi_positions(frontend, match_state),
    );
    if let Some(atlas) = current_sidebar_chrome(frontend, match_state) {
        let height = |key| {
            atlas
                .art(SidebarPart::Cameos, key, 0)
                .map(|art| art.pixel_size[1])
        };
        spec.side2_height = height(ArtKey::RowArt).unwrap_or(spec.side2_height);
        spec.side3_height = height(ArtKey::EndArt).unwrap_or(spec.side3_height);
    }

    if let Some(layout) = side_layout(frontend, match_state).filter(|_| !map_picture) {
        layout.apply_to_sidebar(&mut spec);
    }

    let columns = if platform.capture_client_size.is_some() {
        2
    } else {
        persistence.options_profile.sidebar_columns.count()
    };
    spec.apply_player_columns(columns);
    spec
}

pub(crate) fn local_side_name<'a>(
    frontend: &'a FrontendState,
    match_state: &'a MatchState,
) -> Option<&'a str> {
    let rules = crate::app::state::active_rules(frontend, match_state)?;
    let side = u8::try_from(current_sidebar_side(frontend, match_state)).ok()?;
    rules.side_name(crate::rules::ruleset::SideIdx(side))
}

fn gdi_positions(frontend: &FrontendState, match_state: &MatchState) -> bool {
    let allied = current_sidebar_theme(frontend, match_state)
        == crate::render::sidebar_chrome::SidebarTheme::Allied;
    #[cfg(feature = "phobos")]
    return crate::app::state::active_rules(frontend, match_state).map_or(allied, |rules| {
        rules.side_gdi_positions(current_sidebar_side(frontend, match_state))
    });
    #[cfg(not(feature = "phobos"))]
    allied
}

fn side_layout<'a>(
    frontend: &FrontendState,
    match_state: &'a MatchState,
) -> Option<&'a crate::ui::match_layout::MatchLayout> {
    match_state.match_presentation.match_layouts.for_side(
        local_side_name(frontend, match_state),
        gdi_positions(frontend, match_state),
    )
}

fn added_grids(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    persistence: &PersistenceState,
) -> Vec<sidebar::AddedGrid> {
    use crate::ui::added_parts::{AddedKind, Holder};
    let spec = presentation.sidebar_layout_spec;
    let side = crate::app::state::sidebar_frame(
        platform,
        persistence,
        renderer,
        screen,
        &presentation.sidebar_layout_spec,
    )
    .side_area();
    presentation
        .added_parts
        .iter()
        .enumerate()
        .filter_map(|(part, added)| {
            let AddedKind::CameoGrid { tab, columns, rows } = added.kind else {
                return None;
            };
            if added.holder != Holder::Side {
                return None;
            }
            let columns = columns.unwrap_or(spec.columns());

            let natural = spec.grid_size(columns, rows).map(|v| v as i32);
            let [x, y, _, _] = added.rect_in(side, natural);
            Some(sidebar::AddedGrid {
                part,
                tab,
                origin: [x as f32, y as f32],
                columns,
                rows,
                scroll_rows: presentation
                    .added_grid_scroll
                    .get(part)
                    .copied()
                    .unwrap_or(0),
            })
        })
        .collect()
}

pub(crate) fn refresh_added_parts(
    platform: &PlatformState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
) {
    let map_picture = platform.capture_presentation.map_picture;
    let added = side_layout(frontend, match_state)
        .filter(|_| !map_picture)
        .map(|layout| layout.added().clone());
    let kept = &mut match_state.match_presentation.added_parts;
    match added {
        Some(added) if !std::sync::Arc::ptr_eq(&added, kept) => *kept = added,
        None if !kept.is_empty() => *kept = Default::default(),
        _ => {}
    }

    use crate::app::presentation::layout_parts::StockParts;
    let theme = current_sidebar_theme(frontend, match_state);
    let original =
        crate::ui::match_layout::MatchLayout::original(gdi_positions(frontend, match_state));
    let kept = &match_state.match_presentation.stock_parts;
    let stock = match side_layout(frontend, match_state).filter(|_| !map_picture) {
        Some(layout) if kept.is_read_from(layout.added(), theme) => None,
        Some(layout) => Some(StockParts::read(layout, original, theme)),
        None if kept.is_original() => None,
        None => Some(StockParts::default()),
    };
    if let Some(stock) = stock {
        match_state.match_presentation.stock_parts = stock;
    }
}

fn refresh_projection(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    reuse_sim_inputs: bool,
) {
    let spec = sidebar_layout_spec(platform, frontend, match_state, persistence);
    match_state.match_presentation.sidebar_layout_spec = spec;
    refresh_radar_animation_source(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        audio,
        persistence,
    );
    refresh_added_parts(platform, frontend, match_state);

    let sidebar_frame = crate::app::state::sidebar_frame(
        platform,
        persistence,
        renderer,
        &frontend.screen,
        &match_state.match_presentation.sidebar_layout_spec,
    );
    let visible_rows = sidebar::compute_layout_with_spec(spec, sidebar_frame).side2_tile_count;
    let Some(owner_name) = preferred_local_owner_name(match_state) else {
        match_state.match_presentation.sidebar_projection.clear();
        return;
    };
    let Some(owner) = match_state.sim_runtime.presentation().map(|runtime| {
        runtime
            .simulation
            .interner()
            .get(&owner_name)
            .unwrap_or_default()
    }) else {
        match_state.match_presentation.sidebar_projection.clear();
        return;
    };

    let seed_additions = if match_state
        .match_presentation
        .sidebar_projection
        .model
        .needs_cameo_seed(owner)
    {
        if match_state.sim_runtime.is_lent() {
            return;
        }
        let Some(live) = match_state.sim_runtime.runtime() else {
            return;
        };
        production::initial_construction_options(&live.simulation, &live.resources.rules)
    } else {
        Vec::new()
    };

    let asked = match_state
        .match_presentation
        .sidebar_projection
        .model
        .asked_types(&seed_additions);
    match_state.sim_runtime.ask_sidebar_types(&asked);
    match_state.sim_runtime.ensure_frame();
    let inputs = {
        let Some(frame) = match_state.sim_runtime.frame() else {
            match_state.match_presentation.sidebar_projection.clear();
            return;
        };

        if !frame.scene.ui.sidebar_types().covers(&asked) {
            return;
        }
        let Some(inputs) = frame.scene.ui.sidebar() else {
            match_state.match_presentation.sidebar_projection.clear();
            return;
        };
        std::sync::Arc::clone(inputs)
    };

    let runtime = match_state
        .sim_runtime
        .presentation()
        .expect("sidebar runtime");
    let (sim, rules) = (&runtime.simulation, &runtime.resources.rules);

    #[cfg(feature = "phobos")]
    let sw_plan = crate::app::presentation::sw_sidebar::plan(
        platform,
        renderer,
        frontend,
        match_state,
        process_assets,
        persistence,
        owner,
        &inputs.sw_views,
    );
    #[cfg(feature = "phobos")]
    let right_sw_views: Vec<crate::sim::superweapon::SuperWeaponView> = {
        let left: std::collections::HashSet<&str> = sw_plan
            .1
            .iter()
            .map(|entry| entry.type_id.as_str())
            .collect();
        inputs
            .sw_views
            .iter()
            .filter(|view| !left.contains(sim.interner().resolve(view.type_id)))
            .cloned()
            .collect()
    };
    #[cfg(not(feature = "phobos"))]
    let right_sw_views = inputs.sw_views.clone();
    let cameos = match_state
        .match_presentation
        .sidebar_projection
        .cameo_candidates(
            sim,
            rules,
            process_assets.csf.as_ref(),
            owner,
            &inputs,
            &right_sw_views,
            reuse_sim_inputs,
        );
    match_state
        .match_presentation
        .sidebar_projection
        .model
        .set_cameo_columns(spec.columns());
    let reconciled = match_state
        .match_presentation
        .sidebar_projection
        .model
        .reconcile_cameos(owner, &cameos, visible_rows, &seed_additions, rules.ares());
    match_state
        .match_presentation
        .sidebar_projection
        .model
        .set_observer_entries(inputs.observers.as_ref().map(Vec::len));
    match_state
        .match_presentation
        .sidebar_projection
        .model
        .set_cameo_frame(sim.session().binary_frame() as i32);
    match_state
        .match_presentation
        .sidebar_projection
        .model
        .reconcile_factory_links(sim, owner);
    match_state
        .match_presentation
        .sidebar_projection
        .model
        .advance_cameo_requests(sim, owner);
    {
        let presentation = &mut match_state.match_presentation;
        apply_cameo_transitions(
            reconciled.transitions(),
            &mut presentation.active_sidebar_tab,
            &mut presentation.sidebar_gadget_state,
        );
    }
    if reconciled.build_inserted() {
        crate::app::input::dispatch::push_local_eva(
            &mut match_state.match_audio,
            crate::app::input::sidebar_eva::EVA_NEW_CONSTRUCTION_OPTIONS,
        );
        crate::app::input::messages::post_eva_new_construction(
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

    let display_credits = match_state
        .match_presentation
        .sidebar_projection
        .model
        .displayed_credits_or_seed(&owner_name, inputs.credits);
    let [
        tab_btn_size,
        repair_btn_size,
        sell_btn_size,
        scroll_down_btn_size,
        scroll_up_btn_size,
        diplomacy_btn_size,
        options_btn_size,
    ] = spec.battle_hud_button_sizes().unwrap_or_else(|| {
        let atlas = current_sidebar_chrome(frontend, match_state);
        let size = |part| {
            atlas
                .and_then(|atlas| atlas.art(part, ArtKey::Art, 0))
                .map(|entry| entry.pixel_size)
        };
        [
            size(SidebarPart::Buildings),
            size(SidebarPart::Repair),
            size(SidebarPart::Sell),
            size(SidebarPart::ScrollDown),
            size(SidebarPart::ScrollUp),
            size(SidebarPart::Diplomacy),
            size(SidebarPart::Options),
        ]
    });
    let top_btn_sizes = [diplomacy_btn_size, options_btn_size];

    let armed_entry = match_state
        .input
        .targeting_mode
        .as_ref()
        .map(|mode| match mode {
            crate::app::types::TargetingMode::BuildingPlacement(section) => {
                sidebar::ArmedSidebarEntry::BuildingPlacement(section.type_id().to_string())
            }
            crate::app::types::TargetingMode::SuperWeapon(section) => {
                sidebar::ArmedSidebarEntry::SuperWeapon(section.clone())
            }
        });
    let view_inputs = SidebarViewInputs {
        spec: match_state.match_presentation.sidebar_layout_spec,
        frame: sidebar_frame,
        tab: match_state.match_presentation.active_sidebar_tab,
        credits: display_credits,
        sim: inputs,
        button_sizes: [
            tab_btn_size,
            repair_btn_size,
            sell_btn_size,
            scroll_down_btn_size,
            scroll_up_btn_size,
            top_btn_sizes[0],
            top_btn_sizes[1],
        ],
        armed: armed_entry,
        supers: right_sw_views,
        gadgets: match_state.match_presentation.sidebar_gadget_state.clone(),
        grids: added_grids(
            platform,
            renderer,
            &frontend.screen,
            &match_state.match_presentation,
            persistence,
        ),
    };

    let holds = match_state
        .match_presentation
        .sidebar_projection
        .view_holds_for(&view_inputs);
    if !holds || crate::sim::live_read_check_enabled() {
        let view = build_view(frontend, match_state, process_assets, &view_inputs, owner);
        let projection = &mut match_state.match_presentation.sidebar_projection;
        if holds {
            assert_eq!(
                projection.view(),
                Some(&view),
                "the sidebar view changed while its inputs held"
            );
        }
        projection.replace_built_view(view, view_inputs);
    }
    #[cfg(feature = "phobos")]
    {
        let sw = &mut match_state.match_presentation.sw_sidebar;
        sw.layout = sw_plan.0;
        sw.entries = sw_plan.1;
    }
}

fn build_view(
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    inputs: &SidebarViewInputs,
    owner: crate::sim::intern::InternedId,
) -> SidebarView {
    let mut view = sidebar::build_sidebar_view_with_spec(
        inputs.spec,
        inputs.frame,
        inputs.tab,
        inputs.credits,
        inputs.sim.power_produced,
        inputs.sim.power_drained,
        inputs.button_sizes[0],
        &inputs.sim.queue_items,
        &inputs.sim.build_options,
        &inputs.sim.ready_buildings,
        inputs.armed.as_ref(),
        match_state
            .sim_runtime
            .presentation()
            .map(|rt| &rt.simulation)
            .map(|sim| sim.interner()),
        &inputs.supers,
        &inputs.gadgets,
        inputs.button_sizes[1],
        inputs.button_sizes[2],
        inputs.button_sizes[3],
        inputs.button_sizes[4],
        [inputs.button_sizes[5], inputs.button_sizes[6]],
        match_state
            .match_presentation
            .sidebar_projection
            .model
            .cameo_strips(),
    );

    sidebar::append_added_grids(
        &mut view,
        inputs.spec,
        &inputs.grids,
        &inputs.sim.queue_items,
        &inputs.sim.build_options,
        &inputs.sim.ready_buildings,
        inputs.armed.as_ref(),
        match_state
            .sim_runtime
            .presentation()
            .map(|rt| &rt.simulation)
            .map(|sim| sim.interner()),
        &inputs.supers,
        match_state
            .match_presentation
            .sidebar_projection
            .model
            .cameo_strips(),
    );
    {
        let scroll = &mut match_state.match_presentation.added_grid_scroll;
        for grid in &view.added_grids {
            if scroll.len() <= grid.part {
                scroll.resize(grid.part + 1, 0);
            }
            scroll[grid.part] = grid.scroll_rows;
        }
    }

    if let Some(houses) = inputs.sim.observers.as_deref()
        && let Some(sim) = match_state
            .sim_runtime
            .presentation()
            .map(|rt| &rt.simulation)
    {
        let entries = crate::app::presentation::observer_strip::observer_entries(
            frontend,
            match_state,
            process_assets,
            sim,
            houses,
        );
        let top = match_state
            .match_presentation
            .sidebar_projection
            .model
            .cameo_strips()
            .scroll_row(inputs.tab);
        sidebar::apply_observer_strip(&mut view, inputs.spec, entries, top, &inputs.gadgets);
    }

    match_state
        .match_presentation
        .sidebar_projection
        .model
        .set_scroll_row(inputs.tab, view.scroll_rows);
    if let Some(atlas) = match_state.match_presentation.sidebar_cameo_atlas.as_ref() {
        let simulation = match_state
            .sim_runtime
            .presentation()
            .map(|rt| &rt.simulation);
        let house = simulation.and_then(|sim| sim.houses().get(&owner));
        let rules = crate::app::state::active_rules(frontend, match_state);
        for item in &mut view.items {
            item.alt_cameo = !item.is_superweapon
                && house.is_some_and(|house| {
                    rules.is_some_and(|rules| {
                        rules.object(&item.type_id).is_some_and(|obj| {
                            let country = simulation
                                .map_or("", |sim| sim.interner().resolve(house.house_type_id()));
                            shows_alt_cameo(
                                house,
                                obj,
                                rules,
                                country,
                                atlas.has_alternate(&item.type_id),
                            )
                        })
                    })
                });
            item.has_cameo_art = if item.is_superweapon {
                atlas.superweapon(&item.type_id)
            } else {
                atlas.cameo(&item.type_id, item.alt_cameo)
            }
            .is_some();
        }
    }

    if let (Some(runtime), Some(frame)) = (
        match_state.sim_runtime.presentation(),
        match_state.sim_runtime.frame(),
    ) {
        let sim = &runtime.simulation;
        let armed_building = inputs
            .armed
            .as_ref()
            .and_then(sidebar::ArmedSidebarEntry::as_building_placement)
            .and_then(|name| sim.interner().get(name));
        match_state
            .match_presentation
            .sidebar_projection
            .model
            .apply_cameo_draw_state(
                &mut view,
                sim,
                frame,
                &runtime.resources.rules,
                owner,
                armed_building,
            );
    }
    view
}

pub(crate) fn refresh_sidebar_cameo_draw_state(match_state: &mut MatchState) {
    let Some(owner_name) = preferred_local_owner_name(match_state) else {
        return;
    };

    match_state.sim_runtime.ensure_frame();
    let (Some(runtime), Some(frame)) = (
        match_state.sim_runtime.presentation(),
        match_state.sim_runtime.frame(),
    ) else {
        return;
    };
    let sim = &runtime.simulation;
    let owner = sim.interner().get(&owner_name).unwrap_or_default();
    let armed_building = match_state
        .input
        .targeting_mode
        .as_ref()
        .and_then(crate::app::types::TargetingMode::as_building_placement)
        .and_then(|name| sim.interner().get(name));
    match_state
        .match_presentation
        .sidebar_projection
        .refresh_cameo_draw_state(sim, frame, &runtime.resources.rules, owner, armed_building);
}

fn shows_alt_cameo(
    house: &crate::sim::house_state::HouseState,
    obj: &crate::rules::object_type::ObjectType,
    rules: &crate::rules::ruleset::RuleSet,
    country: &str,
    has_alternate: bool,
) -> bool {
    use crate::rules::object_type::ObjectCategory;
    if !has_alternate {
        return false;
    }
    if rules.ares() {
        if obj.category == ObjectCategory::Building && obj.undeploys_into.is_some() {
            return false;
        }
        if rules.country_starts_veteran(country, obj) {
            return true;
        }

        return obj.trainable
            && match obj.category {
                ObjectCategory::Infantry => !obj.naval && house.veteran_infantry(),
                ObjectCategory::Vehicle if obj.naval => house.naval_veterancy(),
                ObjectCategory::Vehicle => house.veteran_units(),
                ObjectCategory::Aircraft => house.aircraft_veterancy(),
                ObjectCategory::Building => house.building_veterancy(),
            };
    }
    if rules.npatch_fixes() {
        if rules.country_starts_veteran(country, obj) {
            return true;
        }

        if obj.naval {
            return false;
        }
        return obj.trainable
            && match obj.category {
                ObjectCategory::Infantry => house.veteran_infantry(),
                ObjectCategory::Vehicle => house.veteran_units(),
                ObjectCategory::Building => {
                    house.veteran_units() && obj.undeploys_into.is_some()
                }
                ObjectCategory::Aircraft => false,
            };
    }
    obj.trainable
        && match obj.category {
            ObjectCategory::Infantry => house.veteran_infantry(),
            ObjectCategory::Vehicle => house.veteran_units(),
            ObjectCategory::Building => house.veteran_units() && obj.undeploys_into.is_some(),
            ObjectCategory::Aircraft => false,
        }
}

pub(crate) fn minimap_shown(presentation: &MatchPresentationState) -> bool {
    let spec = presentation.sidebar_layout_spec;
    if !spec.shows(crate::ui::sidebar::SidebarPart::Radar) {
        return false;
    }
    if spec.battle_hud.is_some() {
        return presentation.has_radar
            || presentation.sidebar_projection.view().is_some_and(|view| view.observer.is_some());
    }
    presentation.radar_anim.as_ref().is_none_or(|ra| ra.is_minimap_visible())
}

pub(crate) fn is_cursor_over_radar_gadget(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> bool {
    let (x, y) = sidebar_cursor(
        platform,
        renderer,
        &frontend.screen,
        match_state,
        persistence,
    );
    match_state
        .match_presentation
        .sidebar_layout_spec
        .shows(crate::ui::sidebar::SidebarPart::Radar)
        && active_minimap_screen_rect(platform, renderer, frontend, match_state, persistence)
            .contains(x, y)
}

pub(crate) fn is_cursor_over_minimap(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> bool {

    if !minimap_shown(&match_state.match_presentation) {
        return false;
    }
    let Some(minimap) = &match_state.match_presentation.minimap else {
        return false;
    };
    let rect = active_minimap_screen_rect(platform, renderer, frontend, match_state, persistence);
    let (x, y) = sidebar_cursor(
        platform,
        renderer,
        &frontend.screen,
        match_state,
        persistence,
    );
    minimap.contains_screen_point_in_rect(x, y, rect.x, rect.y, rect.w, rect.h)
}

pub(crate) fn minimap_camera_target(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> Option<crate::render::radar::NativeRadarCameraTarget> {
    let rect = active_minimap_screen_rect(platform, renderer, frontend, match_state, persistence);
    let (cursor_x, cursor_y) = sidebar_cursor(
        platform,
        renderer,
        &frontend.screen,
        match_state,
        persistence,
    );
    let minimap = match_state.match_presentation.minimap.as_ref()?;

    let frame = match_state.sim_runtime.frame()?;
    let runtime = match_state.sim_runtime.presentation();
    let native_facts = runtime.and_then(|runtime| {
        let view = runtime.view();
        Some((
            view.resolved_terrain()?,
            view.simulation().map_size_diamond()?,
        ))
    });
    let (tactical_w, tactical_h) = crate::app::input::camera::tactical_viewport_size(
        platform,
        renderer,
        &frontend.screen,
        &match_state.match_presentation,
        persistence,
    );
    native_facts.and_then(|(terrain, map_size)| {
        minimap.native_click_target_in_rect(
            cursor_x,
            cursor_y,
            sidebar_cursor_centre(
                platform,
                renderer,
                &frontend.screen,
                match_state,
                persistence,
            ),
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            frame,
            terrain,
            map_size,
            (tactical_w as i32, tactical_h as i32),
        )
    })
}

pub(crate) fn minimap_input_target(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> Option<crate::render::radar::NativeRadarInputTarget> {
    let rect = active_minimap_screen_rect(platform, renderer, frontend, match_state, persistence);

    let frame = match_state.sim_runtime.frame()?;
    match_state
        .match_presentation
        .minimap
        .as_ref()?
        .native_input_target_in_rect(
            sidebar_cursor(
                platform,
                renderer,
                &frontend.screen,
                match_state,
                persistence,
            ),
            sidebar_cursor_centre(
                platform,
                renderer,
                &frontend.screen,
                match_state,
                persistence,
            ),
            [rect.x, rect.y, rect.w, rect.h],
            frame,
        )
}

pub(crate) fn minimap_object_click_position(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
    id: u64,
) -> Option<[u32; 2]> {
    let rect = active_minimap_screen_rect(platform, renderer, frontend, match_state, persistence);
    let minimap = match_state.match_presentation.minimap.as_ref()?;
    let (x, y) = minimap.native_object_click_point_in_rect(id, [rect.x, rect.y, rect.w, rect.h])?;
    let [x, y, ..] = crate::app::state::sidebar_frame(
        platform,
        persistence,
        renderer,
        &frontend.screen,
        &match_state.match_presentation.sidebar_layout_spec,
    )
    .rect_to_frame_px(crate::ui::sidebar::Rect {
        x,
        y,
        w: 1.0,
        h: 1.0,
    });
    Some([x.max(0) as u32, y.max(0) as u32])
}

pub(crate) fn update_camera_from_minimap_cursor(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
) {
    let native_target =
        minimap_camera_target(platform, renderer, frontend, match_state, persistence);
    if let Some(target) = native_target {

        let (x, y, z) = target.world_leptons;
        crate::app::input::camera::center_camera_on_lepton_point(
            platform,
            renderer,
            &frontend.screen,
            match_state,
            persistence,
            x,
            y,
            z,
        );
        return;
    }
    let rect = active_minimap_screen_rect(platform, renderer, frontend, match_state, persistence);
    let Some(minimap) = match_state.match_presentation.minimap.as_ref() else {
        return;
    };
    if minimap.has_playfield_authority() {

        return;
    }

    let (cursor_x, cursor_y) = sidebar_cursor(
        platform,
        renderer,
        &frontend.screen,
        match_state,
        persistence,
    );
    let sw = renderer.render_width(&frontend.screen) as f32;
    let sh = renderer.render_height(&frontend.screen) as f32;

    let (tactical_w, tactical_h) = crate::app::input::camera::tactical_centring_size(
        platform,
        renderer,
        &frontend.screen,
        &match_state.match_presentation,
        persistence,
    );
    let z = match_state.input.zoom_level;
    let (cx, cy) = minimap.camera_top_left_for_screen_point_in_rect(
        cursor_x,
        cursor_y,
        tactical_w as f32 / z,
        tactical_h as f32 / z,
        rect.x,
        rect.y,
        rect.w,
        rect.h,
    );
    crate::app::input::camera::set_camera_position(&mut match_state.input, (cx, cy));
    crate::app::input::camera::clamp_camera_to_playable_area(
        platform,
        renderer,
        match_state,
        persistence,
        sw,
        sh,
    );
}

pub(crate) fn active_minimap_content_screen_rect(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> crate::ui::sidebar::Rect {
    let aperture =
        active_minimap_screen_rect(platform, renderer, frontend, match_state, persistence);
    let Some(minimap) = match_state.match_presentation.minimap.as_ref() else {
        return crate::ui::sidebar::Rect {
            x: aperture.x,
            y: aperture.y,
            w: 0.0,
            h: 0.0,
        };
    };
    let Some([x, y, w, h]) =
        minimap.content_screen_rect_in_rect(aperture.x, aperture.y, aperture.w, aperture.h)
    else {
        return crate::ui::sidebar::Rect {
            x: aperture.x,
            y: aperture.y,
            w: 0.0,
            h: 0.0,
        };
    };
    crate::ui::sidebar::Rect { x, y, w, h }
}

fn sidebar_cursor(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> (f32, f32) {
    crate::app::state::sidebar_frame(
        platform,
        persistence,
        renderer,
        screen,
        &match_state.match_presentation.sidebar_layout_spec,
    )
    .point_to_layout(match_state.input.cursor_x, match_state.input.cursor_y)
}

fn sidebar_cursor_centre(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> (f32, f32) {
    let half = 0.5
        / renderer
            .match_zoom_pass(screen)
            .map_or(1.0, |pass| pass.geometry().scale());
    crate::app::state::sidebar_frame(
        platform,
        persistence,
        renderer,
        screen,
        &match_state.match_presentation.sidebar_layout_spec,
    )
    .point_to_layout(
        match_state.input.cursor_x + half,
        match_state.input.cursor_y + half,
    )
}

pub(crate) fn active_minimap_screen_rect(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> crate::ui::sidebar::Rect {
    let spec = &match_state.match_presentation.sidebar_layout_spec;
    if spec.battle_hud.is_some() || current_sidebar_chrome(frontend, match_state).is_some() {
        current_sidebar_layout(
            platform,
            renderer,
            &frontend.screen,
            &match_state.match_presentation,
            persistence,
        )
        .minimap_rect(spec)
    } else {

        let (_, sh) = crate::app::state::sidebar_frame(
            platform,
            persistence,
            renderer,
            &frontend.screen,
            &match_state.match_presentation.sidebar_layout_spec,
        )
        .layout_screen();
        let (x, y, w, h) = crate::render::radar::minimap::default_minimap_rect(sh);
        crate::ui::sidebar::Rect { x, y, w, h }
    }
}

pub(crate) fn ensure_current_sidebar_chrome(
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
) {
    let side = current_sidebar_side(frontend, match_state);
    let Some(assets) = process_assets.manager() else {
        return;
    };
    if let Some(set) = match_state.match_presentation.sidebar_chrome.as_mut() {
        set.ensure_side(side, &renderer.gpu, &renderer.batch_renderer, assets);
    }
}

pub(crate) fn prepare_smooth_sidebar(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
) {
    let scale = (persistence.smooth_sidebar(platform.capture_choices())
        || crate::app::state::hd_art_on(persistence).0)
        .then(|| {
            crate::app::state::sidebar_frame(
                platform,
                persistence,
                renderer,
                &frontend.screen,
                &match_state.match_presentation.sidebar_layout_spec,
            )
            .draw_scale()
        })
        .filter(|scale| *scale >= 2.0 && scale.fract() == 0.0)
        .map(|scale| scale as u32);
    let side = current_sidebar_side(frontend, match_state);
    let (gpu, batch) = (&renderer.gpu, &renderer.batch_renderer);
    let presentation = &mut match_state.match_presentation;
    if let Some(atlas) = presentation.sidebar_cameo_atlas.as_mut() {
        atlas.set_smooth_scale(gpu, batch, scale);
    }
    if let Some(set) = presentation.sidebar_chrome.as_mut() {
        set.set_smooth_scale(side, gpu, batch, scale);
    }
}

pub(crate) fn current_sidebar_theme(
    frontend: &FrontendState,
    match_state: &MatchState,
) -> crate::render::sidebar_chrome::SidebarTheme {
    let ares = match match_state.match_presentation.sidebar_chrome.as_ref() {
        Some(set) => set.ares(),
        None => {
            crate::app::state::active_rules(frontend, match_state).is_some_and(|rules| rules.ares())
        }
    };
    crate::render::sidebar_chrome::sidebar_theme_for_side(
        current_sidebar_side(frontend, match_state),
        ares,
    )
}

pub(crate) fn current_sidebar_side(frontend: &FrontendState, match_state: &MatchState) -> i32 {
    let ares =
        crate::app::state::active_rules(frontend, match_state).is_some_and(|rules| rules.ares());
    let sim = match_state
        .sim_runtime
        .presentation()
        .map(|rt| &rt.simulation);
    let owner = if ares {
        None
    } else {
        preferred_local_owner_name(match_state)
    };
    project_sidebar_side(sim, owner.as_deref(), ares)
}

pub(crate) fn project_sidebar_side(
    simulation: Option<&crate::sim::world::Simulation>,
    owner: Option<&str>,
    ares: bool,
) -> i32 {
    if ares && let Some(sim) = simulation {
        return sim.session().scenario_side();
    }
    owner
        .zip(simulation)
        .and_then(|(owner, sim)| {
            crate::sim::house_state::house_state_for_owner(sim.houses(), owner, sim.interner())
                .map(|house| house.side_index())
        })
        .unwrap_or(0)
}

fn current_sidebar_resolution<'a>(
    frontend: &FrontendState,
    match_state: &'a MatchState,
) -> Option<crate::render::sidebar_chrome::ResolvedSidebarChrome<'a>> {
    let set = match_state.match_presentation.sidebar_chrome.as_ref()?;
    set.resolve_side(current_sidebar_side(frontend, match_state))
}

pub(crate) fn current_sidebar_chrome<'a>(
    frontend: &FrontendState,
    match_state: &'a MatchState,
) -> Option<&'a crate::render::sidebar_chrome::SidebarChromeAtlas> {
    current_sidebar_resolution(frontend, match_state).map(|resolved| resolved.atlas)
}

fn refresh_radar_animation_source(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
) {
    let presentation = &match_state.match_presentation;
    let modern = presentation.sidebar_layout_spec.battle_hud.is_some();
    if modern
        && presentation.radar_anim.is_none()
        && presentation.radar_animation_source.is_none()
        && !crate::app::radar_movie::has_pending(presentation)
    {
        return;
    }
    let resolved = (!modern).then(|| current_sidebar_resolution(frontend, match_state)).flatten();
    let Some(resolved) = resolved else {
        let wall_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
        crate::app::radar_movie::retire(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            wall_ms,
        );

        crate::app::radar_movie::end_radar_sound_loop(audio);
        let presentation = &mut match_state.match_presentation;
        presentation.radar_anim = None;
        presentation.radar_animation_source = None;
        presentation.radar_content_insets = None;
        return;
    };
    if match_state
        .match_presentation
        .radar_animation_source
        .as_ref()
        .is_some_and(|current| {
            current.requested_theme == resolved.requested_theme
                && current.actual_theme == resolved.actual_theme
                && &current.atlas == resolved.atlas.source_identity()
        })
    {
        return;
    }
    let identity = resolved.identity();
    let frames = resolved.atlas.radar_frames.clone();
    let [width, height] = resolved.atlas.radar_frame_size;
    let insets = resolved.atlas.radar_content_insets;
    let presentation = &mut match_state.match_presentation;
    if let Some(radar) = presentation.radar_anim.as_mut() {
        if !radar.replace_frames(
            &renderer.gpu.device,
            &renderer.gpu.queue,
            &renderer.batch_renderer,
            frames,
            width,
            height,
        ) {
            presentation.radar_anim = None;
        }
    } else {
        presentation.radar_anim = crate::render::radar::anim::RadarAnimState::new(
            &renderer.gpu.device,
            &renderer.gpu.queue,
            &renderer.batch_renderer,
            frames,
            width,
            height,
        );
        if let Some(radar) = presentation.radar_anim.as_mut() {

            match presentation.loaded_radar_housing.take() {
                Some(saved) => radar.restore_saved_housing(saved),
                None => radar.restore_availability(presentation.has_radar),
            }
        }
    }
    presentation.radar_animation_source = Some(identity);
    presentation.radar_content_insets = Some(insets);
    if presentation.radar_anim.is_none() {
        let wall_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
        crate::app::radar_movie::retire(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            wall_ms,
        );
        crate::app::radar_movie::end_radar_sound_loop(audio);
    }
}

pub(crate) fn begin_main_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    view: &'a wgpu::TextureView,
    depth_view: &'a wgpu::TextureView,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Main Pass"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            resolve_target: None,
            depth_slice: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(crate::app::presentation::render::CLEAR_COLOR),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth_view,
            stencil_ops: None,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(crate::render::native_z::STORED_DEPTH_CLEAR),
                store: wgpu::StoreOp::Store,
            }),
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

pub(crate) fn begin_main_load_pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    view: &'a wgpu::TextureView,
    depth_view: &'a wgpu::TextureView,
) -> wgpu::RenderPass<'a> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Main Pass (resume after combat lights)"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            resolve_target: None,
            depth_slice: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth_view,
            stencil_ops: None,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            }),
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::shows_alt_cameo;
    use crate::sim::house_state::HouseState;
    use crate::sim::intern::StringInterner;
    use crate::ui::sidebar::SidebarTab;
    use crate::ui::sidebar::cameo_order::{Cameo, CameoId, CameoKey, CameoStrips};
    use crate::ui::sidebar::gadget_flash::SidebarGadgetState;

    #[test]
    fn restored_populated_tabs_replace_outgoing_disabled_state() {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[Countries]\n0=Americans\n[Americans]\nSide=GDI\n\
                 [InfantryTypes]\n0=E1\n[E1]\nCost=100\nTechLevel=1\nOwner=Americans\n",
            ))
            .unwrap();
        let mut sim = crate::sim::world::Simulation::new();
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.intern("Americans");
        sim.houses_mut_for_test()
            .register(HouseState::new(owner, 0, None, true, 1000, 10));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        let infantry = sim.interner().get("E1").unwrap();
        let cameo = Cameo {
            id: CameoId::Object(infantry),
            tab: SidebarTab::Infantry,
            available: true,
            key: CameoKey::Techno {
                own_side: true,
                considered_aircraft: false,
                naval: false,
                tech_level: 1,
                cost: 100,
                name: "E1".into(),
            },
        };
        let mut saved = crate::app::sidebar_projection::SidebarProjectionState::default();
        saved
            .model
            .reconcile_cameos(owner, &[cameo.clone()], 3, &[infantry], false);
        let order = saved.model.saved_order().unwrap();
        let mut outgoing = crate::app::sidebar_projection::SidebarProjectionState::default();
        let mut active = SidebarTab::Building;
        let mut gadgets = SidebarGadgetState::default();
        gadgets.set_tab_disabled(SidebarTab::Infantry.tab_index(), true);
        let prepared =
            crate::app::sidebar_projection::prepare_saved_order(Some(order.clone()), &sim, &rules)
                .unwrap();
        outgoing.model.restore_order(prepared);
        let reconciled = outgoing
            .model
            .reconcile_cameos(owner, &[cameo], 3, &[], false);
        super::apply_cameo_transitions(reconciled.transitions(), &mut active, &mut gadgets);
        assert_eq!(gadgets.tab_disabled, [true, true, false, true]);
        assert_eq!(
            outgoing.model.saved_order().unwrap().strips(),
            order.strips()
        );
        assert!(
            !reconciled.build_inserted(),
            "saved entries are not new additions"
        );
    }

    #[test]
    fn native_tab_relocation_follows_the_first_populated_strip() {
        let mut interner = StringInterner::new();
        let infantry = interner.intern("TESTSOLDIER");
        let building = interner.intern("TESTYARD");
        let cameo = |id, tab| Cameo {
            id: CameoId::Object(id),
            tab,
            available: true,
            key: CameoKey::Techno {
                own_side: true,
                considered_aircraft: false,
                naval: false,
                tech_level: 1,
                cost: 100,
                name: "Test Type".to_string(),
            },
        };
        let mut strips = CameoStrips::default();
        let mut active = SidebarTab::Building;
        let mut gadgets = SidebarGadgetState::default();
        let reconcile = |strips: &mut CameoStrips,
                         candidates: &[Cameo],
                         active: &mut SidebarTab,
                         gadgets: &mut SidebarGadgetState| {
            let reconciled = strips.reconcile_fixture(candidates, 3, true, false);
            super::apply_cameo_transitions(reconciled.transitions(), active, gadgets);
        };

        reconcile(
            &mut strips,
            &[cameo(infantry, SidebarTab::Infantry)],
            &mut active,
            &mut gadgets,
        );
        assert_eq!(active, SidebarTab::Infantry);
        assert!(!gadgets.tab_disabled[SidebarTab::Infantry.tab_index()]);

        reconcile(
            &mut strips,
            &[
                cameo(infantry, SidebarTab::Infantry),
                cameo(building, SidebarTab::Building),
            ],
            &mut active,
            &mut gadgets,
        );
        assert_eq!(active, SidebarTab::Infantry);

        let mut pruned = vec![
            cameo(infantry, SidebarTab::Infantry),
            cameo(building, SidebarTab::Building),
        ];
        pruned[0].available = false;
        reconcile(&mut strips, &pruned, &mut active, &mut gadgets);
        assert_eq!(active, SidebarTab::Building);
        assert!(gadgets.tab_disabled[SidebarTab::Infantry.tab_index()]);

        let mut emptied = pruned.clone();
        emptied[1].available = false;
        reconcile(&mut strips, &emptied, &mut active, &mut gadgets);
        assert_eq!(active, SidebarTab::Building);
        assert!(gadgets.tab_disabled[SidebarTab::Building.tab_index()]);
    }

    #[test]
    fn retail_alt_cameos_follow_the_stolen_veterancy() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &retail.rules;
        let id = crate::sim::intern::InternedId::default();
        let shows = |house: &HouseState, kind: &str| {
            shows_alt_cameo(
                house,
                rules.object(kind).expect("a retail type"),
                rules,
                "",
                true,
            )
        };
        let mut barracks = HouseState::new(id, 0, None, true, 0, 10);
        barracks.grant_veteran_infantry();
        assert!(shows(&barracks, "E1"));
        assert!(!shows(&barracks, "SPY"), "Trainable=no");
        assert!(!shows(&barracks, "MTNK"));
        let mut war_factory = HouseState::new(id, 0, None, true, 0, 10);
        war_factory.grant_veteran_units();
        assert!(shows(&war_factory, "MTNK"));
        assert_eq!(
            shows(&war_factory, "DEST"),
            !rules.ares(),
            "stock GetCameo uses the ground spy flag for ships; Ares separates naval gains"
        );
        assert!(!shows(&war_factory, "ORCA"));
        assert!(!shows(&war_factory, "E1"));

        let alt = |kind: &str| {
            let image = &rules.object(kind).unwrap().image;
            rules.art().resolve_declared_alt_cameo_id(kind, image)
        };
        assert_eq!(alt("E1").as_deref(), Some("GIUICO"));
        assert_eq!(alt("MTNK").as_deref(), Some("GTNKUICO"));
        assert_eq!(
            alt("ORCA").as_deref(),
            Some("FALCUICO"),
            "declared, but GetCameo never draws an aircraft's"
        );
    }

}

#[derive(Clone, Debug, Default)]
pub(crate) struct UiFrame {

    theoretical_power: i32,

    sidebar: Option<std::sync::Arc<crate::app::sidebar_projection::SidebarSimInputs>>,

    sidebar_types: crate::app::sidebar_projection::SidebarTypes,

    cameo_draw: std::collections::HashMap<
        crate::sim::intern::InternedId,
        crate::sim::production::CameoDrawState,
    >,

    bomb_ticks: Vec<BombTick>,

    sound_owner_coords: std::collections::HashMap<u64, crate::sim::anim_class::AnimWorldCoord>,

    standing_terrain_objects: std::collections::HashSet<u64>,
}

#[derive(Clone, Debug)]
pub(crate) struct BombTick {

    pub(crate) owner: u64,

    pub(crate) sound: Option<String>,

    pub(crate) coord: Option<crate::sim::anim_class::AnimWorldCoord>,
}

impl UiFrame {
    pub(crate) fn capture(at: &crate::app::presentation::frame::Capture<'_>) -> Self {
        use crate::map::entities::EntityCategory::Structure;
        let (sim, rules) = (at.sim, at.rules());
        let sidebar = at.observer.map(|owner| {
            std::sync::Arc::new(crate::app::sidebar_projection::SidebarSimInputs::derive(
                sim,
                rules,
                owner,
                at.sidebar_types,
            ))
        });
        let cameo_draw = match (&sidebar, at.observer_id) {
            (Some(inputs), Some(owner)) => inputs
                .build_options
                .iter()
                .filter_map(|option| {
                    let object = rules.object(sim.interner().resolve(option.type_id))?;
                    Some((
                        option.type_id,
                        production::cameo_draw_state(sim, rules, owner, object),
                    ))
                })
                .collect(),
            _ => Default::default(),
        };
        let bomb_ticks: Vec<BombTick> = sim
            .bomb_carriers()
            .iter()
            .map(|&carrier| BombTick {
                owner: crate::sim::bomb::ticking_sound_owner(carrier),
                sound: sim.bomb_ticking_sound(carrier).map(str::to_owned),
                coord: sim.bomb_ticking_coord(carrier),
            })
            .collect();

        let object_coords = (0..sim.entities().building_registry_len()).filter_map(|index| {
            let id = sim.entities().building_registry_at(index)?;
            if sim.entities().get(id)?.category() != Structure {
                return None;
            }
            Some((id, sim.looping_sound_owner_coord(id)?))
        });
        let sound_owner_coords = bomb_ticks
            .iter()
            .filter_map(|tick| Some((tick.owner, sim.looping_sound_owner_coord(tick.owner)?)))
            .chain(object_coords)
            .collect();
        let standing_terrain_objects = sim
            .terrain_objects()
            .objects()
            .keys()
            .copied()
            .filter(|&object| {
                sim.object_sound_owner_alive(crate::sim::world::ambient_sound_owner(object))
                    == Some(true)
            })
            .collect();
        Self {
            theoretical_power: at
                .observer
                .map_or(0, |owner| sim.theoretical_power_for_owner(rules, owner)),
            sidebar,
            sidebar_types: at.sidebar_types.clone(),
            cameo_draw,
            bomb_ticks,
            sound_owner_coords,
            standing_terrain_objects,
        }
    }

    pub(crate) fn theoretical_power(&self) -> i32 {
        self.theoretical_power
    }

    pub(crate) fn sidebar(
        &self,
    ) -> Option<&std::sync::Arc<crate::app::sidebar_projection::SidebarSimInputs>> {
        self.sidebar.as_ref()
    }

    pub(crate) fn sidebar_types(&self) -> &crate::app::sidebar_projection::SidebarTypes {
        &self.sidebar_types
    }

    pub(crate) fn cameo_draw_state(
        &self,
        type_id: crate::sim::intern::InternedId,
    ) -> crate::sim::production::CameoDrawState {
        self.cameo_draw
            .get(&type_id)
            .copied()
            .unwrap_or(crate::sim::production::CameoDrawState {
                enabled: false,
                at_build_limit: false,
            })
    }

    pub(crate) fn bomb_ticks(&self) -> &[BombTick] {
        &self.bomb_ticks
    }

    pub(crate) fn sound_owner_coord(
        &self,
        owner: u64,
    ) -> Option<crate::sim::anim_class::AnimWorldCoord> {
        self.sound_owner_coords.get(&owner).copied()
    }

    pub(crate) fn terrain_object_stands(&self, object: u64) -> bool {
        self.standing_terrain_objects.contains(&object)
    }
}
