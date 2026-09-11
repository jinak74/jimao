use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::presentation::instances::{CellBodyAtlas, CellBodyDraw};
use crate::app::presentation::sidebar_render::{begin_main_load_pass, begin_main_pass};
use crate::app::presentation::sidebar_surface::{
    SIDEBAR_STREAMS, SidebarPart, SidebarPicture, SidebarRedraw, TEXT_LAYERS, VIEWPORT_OUTLINE,
};
use crate::app::presentation::state::MatchPresentationState;
use crate::app::presentation::ui_overlays::software_cursor_texture;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::render::batch::{BatchRenderer, BatchTexture, InstanceBufferPool, SpriteInstance};
use crate::render::bridge_atlas::BridgeAtlas;
use crate::render::overlay_atlas::OverlayAtlas;
use crate::render::tactical_draw_plan::RenderZPolicy;
use crate::ui::game_screen::GameScreen;

use super::merge_passes;
use super::terrain_picture::{
    GroundFrame, TERRAIN_STREAMS, TerrainDraws, TerrainInputs, TerrainStep,
};

#[cfg(feature = "phobos")]
fn draw_placement_ghost_pass(
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    clip: [u32; 4],
    batch: &BatchRenderer,
    texture: &BatchTexture,
    buffer: &wgpu::Buffer,
    count: u32,
) {
    let mut pass = begin_main_load_pass(encoder, view, depth);
    pass.set_scissor_rect(clip[0], clip[1], clip[2], clip[3]);
    batch.draw_with_buffer_passthrough(&mut pass, texture, buffer, count);
}

pub(super) struct DrawPassData<'a> {
    pub cell_body_draws: &'a [CellBodyDraw],

    pub terrain: &'a [SpriteInstance],
    pub smudge: &'a [SpriteInstance],

    pub smudge_cuts: &'a [u32],
    pub bridge_shadows: &'a [SpriteInstance],
    pub object_layers: &'a [super::draw_plan_lowering::ObjectLayerPass; 5],
    pub fogged_objects: &'a super::draw_plan_lowering::ObjectLayerPass,
    pub building_status_text:
        &'a crate::app::presentation::ui_overlays::BuildingStatusTextInstances,
    pub surface_effects: crate::render::terrain_draw::SurfaceLineBatch,
    pub tactical_lines: crate::render::terrain_draw::SurfaceLineBatch,
    pub persistent_lights: std::ops::Range<usize>,
    pub sidebar_unavailable: &'a [SpriteInstance],
    pub sidebar_flash: &'a [SpriteInstance],
    pub sidebar_gclock: &'a [SpriteInstance],

    pub minimap: &'a [SpriteInstance],

    pub viewport_rect: &'a [SpriteInstance],

    pub modern_hud: bool,
    pub smooth_chrome: bool,
    pub smooth_command_bar: bool,
}

fn draw_sidebar_surface(
    platform: &PlatformState,
    renderer: &mut RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    encoder: &mut wgpu::CommandEncoder,
    data: &DrawPassData<'_>,
) {
    encode_radar_pictures(renderer, &mut match_state.match_presentation, encoder);

    let text_in_surface = matches!(
        crate::app::presentation::sidebar_surface::column_text(
            platform,
            renderer,
            &frontend.screen,
            match_state,
            persistence
        ),
        crate::app::presentation::sidebar_surface::ColumnText::Surface(_)
    );
    let side_index =
        crate::app::presentation::sidebar_render::current_sidebar_side(frontend, match_state);
    let presentation = &match_state.match_presentation;
    let chrome = presentation
        .sidebar_chrome
        .as_ref()
        .and_then(|set| set.resolve_side(side_index))
        .map(|resolved| resolved.atlas);

    let authored = data.modern_hud.then(|| {
        &renderer.battle_hud_custom_art.as_ref()
            .and_then(|(_, art)| art.as_ref())
            .unwrap_or(&renderer.battle_hud_art)
            .texture
    });
    let chrome_texture = |smooth: bool| {
        if let Some(texture) = authored {
            return Some(texture);
        }
        chrome.and_then(|atlas| {
            if smooth {
                atlas.smooth_texture()
            } else {
                Some(&atlas.texture)
            }
        })
    };
    let cameo_overlay_tex = renderer.bit_font.darken_texture().or_else(|| {
        presentation
            .selection_overlay
            .as_ref()
            .map(|o| o.white_texture())
    });
    let Some(surface) = renderer.sidebar_surface.as_mut() else {
        return;
    };
    let batch = &renderer.batch_renderer;
    let pool = &renderer.instance_pool;
    let minimap = presentation.minimap.as_ref();
    let radar_anim = presentation.radar_anim.as_ref();
    let legacy_atlas = !data.modern_hud;
    let darken = chrome.filter(|_| legacy_atlas).and_then(|atlas| atlas.darken.as_ref());
    let outline_on_minimap = data
        .minimap
        .first()
        .and_then(|quad| surface.column_area(quad))
        .is_some_and(|area| surface.quads_within(area, data.viewport_rect));
    let redraw = surface.redraw_for(SidebarPicture {
        streams: SIDEBAR_STREAMS
            .iter()
            .filter(|stream| text_in_surface || !TEXT_LAYERS.contains(stream))
            .map(|stream| pool.generation(stream))
            .collect(),
        textures: [
            chrome_texture(data.smooth_chrome),
            chrome_texture(data.smooth_command_bar),
            presentation
                .sidebar_cameo_atlas
                .as_ref()
                .map(|atlas| atlas.sidebar_texture()),
            presentation
                .selection_overlay
                .as_ref()
                .map(|overlay| overlay.white_texture()),
            darken.map(|mask| &mask.texture),
            cameo_overlay_tex,
            chrome.and_then(|atlas| atlas.gclock_texture.as_ref()),
            Some(renderer.bit_font.atlas()),
            radar_anim.map(|ra| ra.texture()),
            minimap.map(|m| m.map_texture()),
            minimap.map(|m| m.white_texture()),
        ]
        .iter()
        .map(|texture| texture.map(|texture| texture.bind_group.clone()))
        .collect(),
        radar: [
            minimap.map_or(0, |m| m.picture_generation()),
            radar_anim.map_or(0, |ra| ra.picture_generation()),
        ],
        outline: pool.generation(VIEWPORT_OUTLINE),
        outline_on_minimap,
        text_in_surface,
    });
    let surface = &*surface;
    let minimap_area = match redraw {
        SidebarRedraw::Nothing => return,
        SidebarRedraw::Minimap => {
            let area = data.minimap.first().and_then(|q| surface.column_area(q));
            let Some(area) = area else { return };
            Some(area)
        }
        SidebarRedraw::Whole => None,
    };

    let whole = minimap_area.is_none();
    let camera = surface.camera(SidebarPart::Column);
    let text_camera = surface.text_camera();
    let mut pass = match minimap_area {
        Some(area) => surface.begin_area_pass(encoder, area),
        None => surface.begin_pass(SidebarPart::Column, encoder, super::CLEAR_COLOR),
    };
    let mut draw = |tex: Option<&BatchTexture>, key: &'static str| {
        draw_pooled_with_camera(&mut pass, batch, camera, pool, tex, key);
    };
    draw(chrome_texture(data.smooth_chrome), "sidebar_chrome");
    draw(
        presentation
            .sidebar_cameo_atlas
            .as_ref()
            .map(|atlas| atlas.sidebar_texture()),
        "sidebar_cameo",
    );

    draw(
        presentation
            .selection_overlay
            .as_ref()
            .map(|overlay| overlay.white_texture()),
        "sidebar_cameo_hover",
    );
    drop(pass);

    for (key, instances, texture, kind) in [
        (
            "sidebar_unavailable",
            data.sidebar_unavailable,
            darken.map(|mask| &mask.texture),
            crate::render::terrain_draw::PackedSpriteKind::IndexMask,
        ),
        (
            "sidebar_flash",
            data.sidebar_flash,
            darken.map(|mask| &mask.texture),
            crate::render::terrain_draw::PackedSpriteKind::UiPalette,
        ),
    ] {
        if whole
            && let (Some((buffer, count)), Some(texture)) = (pool.get(key), texture)
            && count > 0
        {
            assert_eq!(count as usize, instances.len());
            surface.draw_packed_layer(
                &mut renderer.terrain_draw_renderer,
                encoder,
                batch,
                buffer,
                instances,
                texture,
                kind,
            );
        }
    }

    if whole {

        let mut pass = surface.begin_load_pass(SidebarPart::Column, encoder);
        let text = |pass: &mut wgpu::RenderPass<'_>, key| {
            if text_in_surface {
                let atlas = Some(renderer.bit_font.atlas());
                draw_pooled_with_camera(pass, batch, text_camera, pool, atlas, key);
            }
        };
        draw_pooled_with_camera(
            &mut pass,
            batch,
            camera,
            pool,
            cameo_overlay_tex,
            "sidebar_queue_overlay",
        );
        text(&mut pass, "sidebar_queue_text");

        draw_pooled_with_camera(
            &mut pass,
            batch,
            camera,
            pool,
            cameo_overlay_tex,
            "sidebar_label_overlay",
        );
        text(&mut pass, "sidebar_label_text");
    }
    if whole
        && let (Some((buffer, count)), Some(texture)) = (
            pool.get("sidebar_gclock"),
            chrome.and_then(|atlas| atlas.gclock_texture.as_ref()),
        )
        && count > 0
    {
        assert_eq!(count as usize, data.sidebar_gclock.len());
        surface.draw_packed_layer(
            &mut renderer.terrain_draw_renderer,
            encoder,
            batch,
            buffer,
            data.sidebar_gclock,
            texture,
            crate::render::terrain_draw::PackedSpriteKind::UiPalette,
        );
    }

    let mut pass = surface.begin_load_pass(SidebarPart::Column, encoder);
    if let Some([x, y, width, height]) = minimap_area {
        pass.set_scissor_rect(x, y, width, height);
    }
    let mut draw = |camera, tex: Option<&BatchTexture>, key: &'static str| {
        draw_pooled_with_camera(&mut pass, batch, camera, pool, tex, key);
    };
    draw(camera, cameo_overlay_tex, "sidebar_cameo_overlay");
    draw(camera, authored, "battle_hud_foreground");
    if text_in_surface {
        draw(text_camera, Some(renderer.bit_font.atlas()), "sidebar_text");
    }
    draw(camera, radar_anim.map(|ra| ra.texture()), "radar_anim");
    draw(camera, minimap.map(|m| m.map_texture()), "minimap");
    draw(camera, minimap.map(|m| m.white_texture()), "viewport_rect");
    draw(
        camera,
        minimap.map(|m| m.white_texture()),
        "radar_content_boundary",
    );
    drop(pass);
    if !whole {
        return;
    }

    let mut pass = surface.begin_pass(SidebarPart::Bar, encoder, super::CLEAR_COLOR);
    draw_pooled_with_camera(
        &mut pass,
        batch,
        surface.camera(SidebarPart::Bar),
        pool,
        chrome_texture(data.smooth_command_bar),
        "command_bar",
    );
    draw_pooled_with_camera(
        &mut pass,
        batch,
        surface.camera(SidebarPart::Bar),
        pool,
        Some(renderer.bit_font.atlas()),
        "command_bar_text",
    );
}

fn encode_radar_pictures(
    renderer: &RendererState,
    presentation: &mut MatchPresentationState,
    encoder: &mut wgpu::CommandEncoder,
) {
    if let Some(minimap) = presentation.minimap.as_mut() {
        minimap.encode_composition(&renderer.gpu.device, encoder);
    }
    if let Some(radar) = presentation.radar_anim.as_mut() {
        radar.encode_paints(
            &renderer.gpu.device,
            &renderer.gpu.queue,
            &renderer.batch_renderer,
            encoder,
        );
    }
}

pub(super) fn dispatch_draw_passes(
    platform: &PlatformState,
    renderer: &mut RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    data: &DrawPassData<'_>,
) {

    if let Some(atlas) = match_state.match_presentation.unit_atlas.as_mut() {
        atlas.upload(
            &renderer.gpu.device,
            &renderer.gpu.queue,
            &renderer.batch_renderer,
        );
    }
    renderer.vxl_pose_frame_cache.borrow_mut().encode(
        &renderer.gpu.device,
        &renderer.gpu.queue,
        &renderer.batch_renderer,
        encoder,
    );

    renderer.model_frame.borrow_mut().encode(
        &renderer.gpu.device,
        &renderer.gpu.queue,
        process_assets.manager(),
        encoder,
    );

    draw_sidebar_surface(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
        encoder,
        data,
    );

    crate::app::input::surrender::sync(
        renderer,
        &frontend.screen,
        &mut match_state.match_presentation,
    );
    let pool: &InstanceBufferPool = &renderer.instance_pool;
    let pose_cache = renderer.vxl_pose_frame_cache.borrow();
    let world_depth = renderer.depth_view.clone();

    let [tac_x, tac_y, tac_w, tac_h] = renderer.frame_to_composition(
        &frontend.screen,
        crate::app::input::camera::tactical_viewport_px(
            platform,
            renderer,
            &frontend.screen,
            &match_state.match_presentation,
            persistence,
        ),
    );
    let ground = GroundFrame {
        terrain: data.terrain,
        smudge: data.smudge,
        a_plane: match_state.match_presentation.shroud_buffer.as_ref(),
    };
    let terrain_step = {
        let presentation = &match_state.match_presentation;
        let batch = &renderer.batch_renderer;
        let overlay_atlas = presentation.overlay_atlas.as_ref();
        let inputs = TerrainInputs {
            streams: TERRAIN_STREAMS.map(|stream| pool.generation(stream)),
            camera: batch.camera_uniform(),
            camera_group: batch.camera_bind_group().clone(),
            a_plane: presentation
                .shroud_buffer
                .as_ref()
                .map_or(0, |shroud| shroud.generation()),
            tactical: [tac_x, tac_y, tac_w, tac_h],
            fogged_sources: fogged_sources(presentation, batch, &data.fogged_objects.runs),
            atlases: [
                presentation
                    .tile_atlas
                    .as_ref()
                    .map(|atlas| atlas.zdepth_bind_group.clone()),
                overlay_atlas.map(|atlas| atlas.texture.bind_group.clone()),
                overlay_atlas.and_then(|atlas| atlas.zshape_bind_group().cloned()),
                presentation
                    .bridge_atlas
                    .as_ref()
                    .map(|atlas| atlas.texture.bind_group.clone()),
            ],
            targets: [view.texture().clone(), world_depth.texture().clone()],
        };
        let draws = TerrainDraws {
            cell_bodies: data.cell_body_draws,
            fogged_runs: &data.fogged_objects.runs,
        };
        renderer
            .terrain_picture
            .step(&renderer.gpu.device, inputs, draws, ground)
    };
    let mut pass = match terrain_step {
        TerrainStep::Restore => {
            renderer.terrain_picture.restore(encoder);
            begin_main_load_pass(encoder, view, &world_depth)
        }
        TerrainStep::Shift(shift) => {

            drop(begin_main_pass(encoder, view, &world_depth));
            renderer
                .terrain_picture
                .shift(&renderer.gpu.queue, encoder, &world_depth, shift);
            begin_main_load_pass(encoder, view, &world_depth)
        }
        TerrainStep::Draw { .. } => begin_main_pass(encoder, view, &world_depth),
    };
    pass.set_scissor_rect(tac_x, tac_y, tac_w, tac_h);

    for [x, y, width, height] in terrain_step.ground_areas([tac_x, tac_y, tac_w, tac_h]) {
        if width == 0 || height == 0 {
            continue;
        }
        pass.set_scissor_rect(x, y, width, height);

        draw_tiles_and_smudges(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            &match_state.match_presentation,
            data.smudge_cuts,
        );
    }
    if terrain_step != TerrainStep::Restore {
        pass.set_scissor_rect(tac_x, tac_y, tac_w, tac_h);
        if let TerrainStep::Draw {
            keep_ground: true, ..
        } = terrain_step
        {
            drop(pass);
            renderer
                .terrain_picture
                .keep_ground(&renderer.gpu.device, encoder, ground);
            pass = begin_main_load_pass(encoder, view, &world_depth);
            pass.set_scissor_rect(tac_x, tac_y, tac_w, tac_h);
        }

        if !data.fogged_objects.runs.is_empty() {
            drop(pass);
            renderer
                .terrain_draw_renderer
                .note_external_passes(encoder, 1);
            merge_passes::draw_native_object_pass(
                encoder,
                super::merge_passes::ObjectDrawPhase::Display,
                view,
                &world_depth,
                &mut renderer.terrain_draw_renderer,
                [tac_x, tac_y, tac_w, tac_h],
                &renderer.batch_renderer,
                pool.get("fogged_objects"),
                data.fogged_objects,
                match_state.match_presentation.overlay_atlas.as_ref(),
                match_state.match_presentation.unit_atlas.as_ref(),
                Some(&pose_cache),
                match_state.match_presentation.sprite_atlas.as_ref(),
                match_state.match_presentation.palette_set.as_ref(),
                match_state
                    .match_presentation
                    .building_zshape
                    .as_ref()
                    .map_or(renderer.batch_renderer.default_zshape_bind_group(), |z| {
                        &z.bind_group
                    }),
                None,
                None,
            );
            pass = begin_main_load_pass(encoder, view, &world_depth);
            pass.set_scissor_rect(tac_x, tac_y, tac_w, tac_h);
        }

        draw_pooled_cell_bodies(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            match_state.match_presentation.overlay_atlas.as_ref(),
            match_state.match_presentation.bridge_atlas.as_ref(),
            "cell_body",
            data.cell_body_draws,
        );
    }
    if let TerrainStep::Draw {
        keep_whole: true, ..
    } = terrain_step
    {
        drop(pass);
        renderer.terrain_picture.keep(&renderer.gpu.device, encoder);
        pass = begin_main_load_pass(encoder, view, &world_depth);
        pass.set_scissor_rect(tac_x, tac_y, tac_w, tac_h);
    }

    let bracket_tex = match_state
        .match_presentation
        .selection_overlay
        .as_ref()
        .map(|o| o.white_texture());

    draw_pooled_surface_lines(
        &mut pass,
        &renderer.batch_renderer,
        pool,
        bracket_tex,
        "ground_marks",
    );
    draw_pooled_surface_strokes(&mut pass, &renderer.batch_renderer, pool, "ground_strokes");

    if !data.bridge_shadows.is_empty() {
        drop(pass);
        renderer
            .terrain_draw_renderer
            .note_external_passes(encoder, 1);
        draw_bridge_shadows(
            encoder,
            view,
            &world_depth,
            &mut renderer.terrain_draw_renderer,
            [tac_x, tac_y, tac_w, tac_h],
            &renderer.batch_renderer,
            pool.get("overlay_bridge_body_shadow"),
            data.bridge_shadows,
            match_state
                .match_presentation
                .bridge_atlas
                .as_ref()
                .map(|atlas| &atlas.texture),
        );
        pass = begin_main_load_pass(encoder, view, &world_depth);
        pass.set_scissor_rect(tac_x, tac_y, tac_w, tac_h);
    }

    for (phase, runs) in [
        (
            merge_passes::ObjectDrawPhase::StaticTree,
            &data.object_layers[2].static_tree_runs,
        ),
        (
            merge_passes::ObjectDrawPhase::BuildingBase,
            &data.object_layers[2].building_base_runs,
        ),
    ] {
        if runs.is_empty() {
            continue;
        }
        drop(pass);
        renderer
            .terrain_draw_renderer
            .note_external_passes(encoder, 1);
        merge_passes::draw_native_object_pass(
            encoder,
            phase,
            view,
            &world_depth,
            &mut renderer.terrain_draw_renderer,
            [tac_x, tac_y, tac_w, tac_h],
            &renderer.batch_renderer,
            pool.get_page("object_layer", 2),
            &data.object_layers[2],
            match_state.match_presentation.overlay_atlas.as_ref(),
            match_state.match_presentation.unit_atlas.as_ref(),
            Some(&pose_cache),
            match_state.match_presentation.sprite_atlas.as_ref(),
            match_state.match_presentation.palette_set.as_ref(),
            match_state
                .match_presentation
                .building_zshape
                .as_ref()
                .map_or(renderer.batch_renderer.default_zshape_bind_group(), |z| {
                    &z.bind_group
                }),
            None,
            None,
        );
        pass = begin_main_load_pass(encoder, view, &world_depth);
        pass.set_scissor_rect(tac_x, tac_y, tac_w, tac_h);
    }

    draw_pooled_surface_strokes(
        &mut pass,
        &renderer.batch_renderer,
        pool,
        "factory_rally_first",
    );

    if renderer.terrain_draw_renderer.has_ion_blasts() {
        drop(pass);
        renderer
            .terrain_draw_renderer
            .note_external_passes(encoder, 1);
        renderer
            .terrain_draw_renderer
            .draw_ion_blasts(encoder, view);
        pass = begin_main_load_pass(encoder, view, &world_depth);
        pass.set_scissor_rect(tac_x, tac_y, tac_w, tac_h);
    }

    drop(pass);
    renderer
        .terrain_draw_renderer
        .note_external_passes(encoder, 1);
    for layer in 0..=3 {
        merge_passes::draw_native_object_pass(
            encoder,
            super::merge_passes::ObjectDrawPhase::Display,
            view,
            &world_depth,
            &mut renderer.terrain_draw_renderer,
            [tac_x, tac_y, tac_w, tac_h],
            &renderer.batch_renderer,
            pool.get_page("object_layer", layer),
            &data.object_layers[layer],
            match_state.match_presentation.overlay_atlas.as_ref(),
            match_state.match_presentation.unit_atlas.as_ref(),
            Some(&pose_cache),
            match_state.match_presentation.sprite_atlas.as_ref(),
            match_state.match_presentation.palette_set.as_ref(),
            match_state
                .match_presentation
                .building_zshape
                .as_ref()
                .map_or(renderer.batch_renderer.default_zshape_bind_group(), |z| {
                    &z.bind_group
                }),
            match_state
                .match_presentation
                .selection_overlay
                .as_ref()
                .zip(
                    pool.get_page("object_extras", layer)
                        .map(|(buffer, _)| buffer),
                )
                .map(|(overlay, buffer)| (overlay, buffer, Some(renderer.bit_font.atlas()))),
            Some(&renderer.combat_light_renderer),
        );
        if layer == 2 {

            super::object_extras::draw_building_status_text(
                encoder,
                view,
                &world_depth,
                &mut renderer.terrain_draw_renderer,
                [tac_x, tac_y, tac_w, tac_h],
                &renderer.batch_renderer,
                match_state.match_presentation.selection_overlay.as_ref(),
                pool.get("building_status_text").map(|(buffer, _)| buffer),
                Some(renderer.bit_font.atlas()),
                &data.building_status_text.runs,
                if renderer.batch_renderer.camera_uniform().zoom == 1.0 {
                    renderer.batch_renderer.surface_camera_bind_group()
                } else {
                    renderer.batch_renderer.ui_camera_bind_group()
                },
            );
        }
    }

    let layer = 4;
    merge_passes::draw_native_object_pass(
        encoder,
        super::merge_passes::ObjectDrawPhase::Display,
        view,
        &world_depth,
        &mut renderer.terrain_draw_renderer,
        [tac_x, tac_y, tac_w, tac_h],
        &renderer.batch_renderer,
        pool.get_page("object_layer", layer),
        &data.object_layers[layer],
        match_state.match_presentation.overlay_atlas.as_ref(),
        match_state.match_presentation.unit_atlas.as_ref(),
        Some(&pose_cache),
        match_state.match_presentation.sprite_atlas.as_ref(),
        match_state.match_presentation.palette_set.as_ref(),
        match_state
            .match_presentation
            .building_zshape
            .as_ref()
            .map_or(renderer.batch_renderer.default_zshape_bind_group(), |z| {
                &z.bind_group
            }),
        match_state
            .match_presentation
            .selection_overlay
            .as_ref()
            .zip(
                pool.get_page("object_extras", layer)
                    .map(|(buffer, _)| buffer),
            )
            .map(|(overlay, buffer)| (overlay, buffer, Some(renderer.bit_font.atlas()))),
        Some(&renderer.combat_light_renderer),
    );

    const DEBUG_OVERLAYS: [&str; 7] = [
        "debug_pathgrid",
        "debug_cell_grid",
        "debug_path",
        "debug_foot_stroke",
        "debug_foot_nodes",
        "debug_foot_text",
        "debug_heightmap",
    ];
    if DEBUG_OVERLAYS.iter().any(|&key| pool.get(key).is_some()) {
        let mut pass = begin_main_load_pass(encoder, view, &world_depth);
        pass.set_scissor_rect(tac_x, tac_y, tac_w, tac_h);

        let debug_diamond_tex = match_state
            .match_presentation
            .selection_overlay
            .as_ref()
            .map(|o| o.diamond_filled_texture());
        draw_pooled_no_depth(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            debug_diamond_tex,
            "debug_pathgrid",
        );
        let grid_tex = match_state
            .match_presentation
            .selection_overlay
            .as_ref()
            .map(|o| o.diamond_outline_texture());
        draw_pooled_no_depth(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            grid_tex,
            "debug_cell_grid",
        );
        draw_pooled_no_depth(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            debug_diamond_tex,
            "debug_path",
        );

        let white_tex = match_state
            .match_presentation
            .selection_overlay
            .as_ref()
            .map(|o| o.white_texture());
        draw_pooled_no_depth(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            white_tex,
            "debug_foot_stroke",
        );
        draw_pooled_no_depth(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            debug_diamond_tex,
            "debug_foot_nodes",
        );
        draw_pooled_no_depth(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            Some(renderer.bit_font.atlas()),
            "debug_foot_text",
        );
        draw_pooled_no_depth(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            debug_diamond_tex,
            "debug_heightmap",
        );
    }

    for (layer, objects) in data.object_layers.iter().enumerate() {
        super::object_extras::draw_object_extras(
            encoder,
            view,
            &world_depth,
            &mut renderer.terrain_draw_renderer,
            [tac_x, tac_y, tac_w, tac_h],
            &renderer.batch_renderer,
            match_state.match_presentation.selection_overlay.as_ref(),
            pool.get_page("object_extras", layer)
                .map(|(buffer, _)| buffer),
            Some(renderer.bit_font.atlas()),
            objects,
        );
    }

    let records: Vec<_> = data.persistent_lights.clone().collect();
    let passes = renderer.combat_light_renderer.draw_records(
        encoder,
        [tac_x, tac_y, tac_w, tac_h],
        &records,
    );
    renderer
        .terrain_draw_renderer
        .note_external_passes(encoder, passes);

    renderer
        .terrain_draw_renderer
        .draw_surface_lines(encoder, view, &[data.surface_effects]);
    let mut pass = begin_main_load_pass(encoder, view, &world_depth);
    pass.set_scissor_rect(tac_x, tac_y, tac_w, tac_h);

    if crate::app::state::active_rules(frontend, match_state).is_some_and(|rules| rules.ares()) {
        draw_pooled_ui_passthrough(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            Some(renderer.bit_font.atlas()),
            "bounty_text",
        );
    }

    if let Some(art) = match_state.match_presentation.beacon_art.as_ref() {
        for house in 0..art.house_count() {
            if let (Some(strip), Some((buffer, count))) =
                (art.tactical_strip(house), pool.get_page("beacons", house))
            {
                renderer.batch_renderer.draw_with_buffer_passthrough(
                    &mut pass,
                    strip.texture(),
                    buffer,
                    count,
                );
            }
        }
    }

    let beacon_label_solid = match_state
        .match_presentation
        .selection_overlay
        .as_ref()
        .map(|overlay| overlay.white_texture());
    for (texture, key) in [
        (beacon_label_solid, "beacon_label_fill"),
        (beacon_label_solid, "beacon_label_outline"),
        (Some(renderer.bit_font.atlas()), "beacon_label_text"),
    ] {
        draw_pooled_ui_passthrough(&mut pass, &renderer.batch_renderer, pool, texture, key);
    }

    let drag_tex = match_state
        .match_presentation
        .selection_overlay
        .as_ref()
        .map(|o| o.drag_texture());
    draw_pooled_ui_passthrough(&mut pass, &renderer.batch_renderer, pool, drag_tex, "drag");

    draw_pooled_surface_strokes(
        &mut pass,
        &renderer.batch_renderer,
        pool,
        "factory_rally_second",
    );

    if let (Some(shape), Some((buffer, count))) = (
        match_state
            .match_presentation
            .selection_overlay
            .as_ref()
            .and_then(|overlay| overlay.placement_shape()),
        pool.get("placement"),
    ) {
        renderer.batch_renderer.draw_with_buffer_passthrough(
            &mut pass,
            shape.texture(),
            buffer,
            count,
        );
    }

    #[cfg(feature = "phobos")]
    if let Some((buffer, count)) = pool.get("placement_ghost")
        && count > 0
    {
        {
            let art = match_state
                .match_presentation
                .placement_preview_art
                .borrow();
            if let Some(texture) = art.current_texture() {
                drop(pass);
                draw_placement_ghost_pass(
                    encoder,
                    view,
                    &world_depth,
                    [tac_x, tac_y, tac_w, tac_h],
                    &renderer.batch_renderer,
                    texture,
                    buffer,
                    count,
                );
                pass = begin_main_load_pass(encoder, view, &world_depth);
                pass.set_scissor_rect(tac_x, tac_y, tac_w, tac_h);
            }
        }
    }

    draw_pooled_surface_strokes(&mut pass, &renderer.batch_renderer, pool, "target_lines");

    if !data.tactical_lines.is_empty() {
        drop(pass);
        renderer
            .terrain_draw_renderer
            .draw_surface_lines(encoder, view, &[data.tactical_lines]);
        pass = begin_main_load_pass(encoder, view, &world_depth);
        pass.set_scissor_rect(tac_x, tac_y, tac_w, tac_h);
    }

    if let (Some(overlay), Some((buf, count))) = (
        match_state.match_presentation.selection_overlay.as_ref(),
        pool.get("cell_sparkles"),
    ) {
        renderer.batch_renderer.draw_with_buffer_passthrough(
            &mut pass,
            overlay.white_texture(),
            buf,
            count,
        );
    }

    drop(pass);
    let frame_depth = &renderer.depth_view;
    let health_cameras = data
        .object_layers
        .iter()
        .any(|layer| !layer.frame_health.is_empty())
        .then(|| {
            renderer.batch_renderer.create_frame_world_cameras(
                &renderer.gpu.device,
                renderer.batch_renderer.camera_uniform().zoom,
                (!match_state.sandbox_full_visibility)
                    .then_some(match_state.match_presentation.shroud_buffer.as_ref())
                    .flatten(),
            )
        });
    let mut pass = begin_main_load_pass(encoder, view, frame_depth);
    pass.set_scissor_rect(tac_x, tac_y, tac_w, tac_h);
    if let Some(cameras) = &health_cameras {
        for (layer, objects) in data.object_layers.iter().enumerate() {
            super::object_extras::draw_frame_health(
                &mut pass,
                &renderer.batch_renderer,
                match_state.match_presentation.selection_overlay.as_ref(),
                pool.get_page("object_extras", layer)
                    .map(|(buffer, _)| buffer),
                objects,
                [&cameras[0], &cameras[1]],
            );
        }
    }

    let text_in_frame = crate::app::presentation::window_ui::battlefield_raster(
        renderer,
        &frontend.screen,
        match_state,
    )
    .is_none();

    if text_in_frame {
        draw_pooled_ui_passthrough(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            match_state
                .match_presentation
                .selection_overlay
                .as_ref()
                .map(|o| o.white_texture()),
            "super_timer_fill",
        );
        draw_pooled_ui_passthrough(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            Some(renderer.bit_font.atlas()),
            "super_timer_text",
        );
    }

    draw_pooled_ui(
        &mut pass,
        &renderer.batch_renderer,
        pool,
        crate::app::presentation::outcome_banner::texture(
            &renderer.outcome_banner_art,
            match_state,
            &persistence.options_profile,
        ),
        "outcome_shape",
    );
    if text_in_frame {
        draw_pooled_ui(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            Some(renderer.bit_font.atlas()),
            "outcome_text",
        );
    }

    draw_pooled_ui_passthrough(
        &mut pass,
        &renderer.batch_renderer,
        pool,
        crate::app::presentation::sidebar_render::current_sidebar_chrome(frontend, match_state)
            .map(|atlas| &atlas.texture),
        "layout_field_art",
    );

    drop(pass);
    let bar_under = crate::app::state::sidebar_frame(
        platform,
        persistence,
        renderer,
        &frontend.screen,
        &match_state.match_presentation.sidebar_layout_spec,
    )
    .places()
    .bar == Some(crate::ui::sidebar::Edge::Bottom);

    match_state.match_presentation.chrono_screen.draw_tactical(
        &renderer.gpu,
        encoder,
        renderer.game_frame_texture(),
        [tac_x, tac_y, tac_w, tac_h],
        bar_under.then(|| {
            (crate::ui::sidebar::BOTTOM_STRIP_HEIGHT_PX as f32
                * renderer.frame_scale(&frontend.screen))
            .round() as u32
        }),
    );
    let surrender_draw = renderer.headquarters_art.as_ref().and_then(|art| {
        crate::app::frontend::skirmish_shell_render::surrender_draw(
            renderer, art, &frontend.screen, match_state, process_assets,
        )
    });
    let mut pass = begin_main_load_pass(encoder, view, frame_depth);

    let (target_width, target_height) = renderer.composition_size(&frontend.screen);
    if let Some(surface) = renderer.sidebar_surface.as_ref() {

        #[cfg(any(
            target_os = "android",
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
        ))]
        let hud_area = crate::app::mobile_hud::column_copy_area(match_state, surface.frame());
        #[cfg(not(any(
            target_os = "android",
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
        )))]
        let hud_area: Option<(u32, u32, u32, u32)> = None;
        match hud_area {
            #[cfg(any(
                target_os = "android",
                all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
            ))]
            Some(area) => surface.composite_area(
                &mut pass,
                renderer.frame_scale(&frontend.screen),
                (target_width, target_height),
                area,
            ),
            _ => surface.composite(
                &mut pass,
                renderer.frame_scale(&frontend.screen),
                (target_width, target_height),
            ),
        }
    }

    if let crate::app::presentation::sidebar_surface::ColumnText::Frame(_) =
        crate::app::presentation::sidebar_surface::column_text(
            platform,
            renderer,
            &frontend.screen,
            match_state,
            persistence,
        )
    {
        let [x, y, width, height] = renderer.frame_to_composition(
            &frontend.screen,
            crate::app::state::sidebar_frame(
                platform,
                persistence,
                renderer,
                &frontend.screen,
                &match_state.match_presentation.sidebar_layout_spec,
            )
            .column(),
        );
        pass.set_scissor_rect(x, y, width, height);
        for key in crate::app::presentation::sidebar_surface::TEXT_LAYERS {
            draw_pooled_ui_passthrough(
                &mut pass,
                &renderer.batch_renderer,
                pool,
                Some(renderer.bit_font.atlas()),
                key,
            );
        }
    }
    pass.set_scissor_rect(0, 0, target_width, target_height);

    #[cfg(feature = "phobos")]
    {
        let presentation = &match_state.match_presentation;
        let chrome =
            crate::app::presentation::sidebar_render::current_sidebar_chrome(frontend, match_state);
        draw_pooled_ui(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            presentation.sw_sidebar_art.as_ref().map(|art| &art.texture),
            "sw_sidebar_chrome",
        );
        draw_pooled_ui(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            presentation
                .sidebar_cameo_atlas
                .as_ref()
                .map(|atlas| &atlas.texture),
            "sw_sidebar_cameo",
        );
        draw_pooled_ui(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            presentation
                .selection_overlay
                .as_ref()
                .map(|overlay| overlay.white_texture()),
            "sw_sidebar_hover",
        );
        draw_pooled_ui(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            chrome.and_then(|atlas| atlas.gclock_texture.as_ref()),
            "sw_sidebar_gclock",
        );
        draw_pooled_ui(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            renderer.bit_font.darken_texture(),
            "sw_sidebar_overlay",
        );
        draw_pooled_ui(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            Some(renderer.bit_font.atlas()),
            "sw_sidebar_text",
        );
    }

    let solid = match_state
        .match_presentation
        .selection_overlay
        .as_ref()
        .map(|o| o.white_texture());

    let font = Some(renderer.bit_font.atlas());
    if text_in_frame {
        for (texture, key) in [(solid, "message_fill"), (font, "message_text")] {
            draw_pooled_ui(&mut pass, &renderer.batch_renderer, pool, texture, key);
        }
    }

    if text_in_frame {
        for (texture, key) in [
            (solid, "tooltip_fill"),
            (solid, "tooltip_border"),
            (font, "tooltip_text"),
        ] {
            draw_pooled_ui(&mut pass, &renderer.batch_renderer, pool, texture, key);
        }
    }

    if let Some(dialog) = surrender_draw.as_ref() {
        dialog.draw(&mut pass, renderer);
        pass.set_scissor_rect(0, 0, target_width, target_height);
    }

    if text_in_frame {
        draw_pooled_ui_passthrough(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            solid,
            "build_text_fill",
        );
        draw_pooled_ui_passthrough(
            &mut pass,
            &renderer.batch_renderer,
            pool,
            Some(renderer.bit_font.atlas()),
            "build_text_text",
        );
    }

    drop(pass);
    renderer
        .retail_screenshot_frame_cache
        .stage_in_place_composition(
            renderer.game_frame_texture(),
            renderer.gpu.config.format,
            target_width,
            target_height,
            renderer.gpu.config.width,
            renderer.gpu.config.height,
        );
}

pub(crate) fn draw_software_cursor(
    renderer: &RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    cursor: Option<crate::app::presentation::ui_overlays::SoftwareCursorDraw>,
) {
    let Some(texture) = cursor.and_then(|draw| software_cursor_texture(presentation, draw)) else {
        return;
    };
    let mut pass = begin_main_load_pass(encoder, view, &renderer.depth_view);
    pass.set_scissor_rect(
        0,
        0,
        renderer.render_width(screen),
        renderer.render_height(screen),
    );
    draw_pooled_ui(
        &mut pass,
        &renderer.batch_renderer,
        &renderer.instance_pool,
        Some(texture),
        "software_cursor",
    );
}

fn fogged_sources(
    presentation: &crate::app::presentation::state::MatchPresentationState,
    batch: &BatchRenderer,
    runs: &[super::draw_plan_lowering::ObjectDrawRun],
) -> Vec<wgpu::BindGroup> {
    use super::draw_plan_lowering::ObjectTexture;
    let zshape = presentation
        .building_zshape
        .as_ref()
        .map_or(batch.default_zshape_bind_group(), |z| &z.bind_group);
    let pages = runs.iter().filter_map(|run| match run.target {
        ObjectTexture::ShpPage(page) | ObjectTexture::SpriteAtlasEdit(page, _) => {
            presentation.sprite_atlas.as_ref()?.page(page)
        }
        _ => None,
    });
    std::iter::once(zshape)
        .chain(pages.map(|page| &page.texture.bind_group))
        .cloned()
        .collect()
}

fn draw_tiles_and_smudges<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    pool: &'a InstanceBufferPool,
    presentation: &'a crate::app::presentation::state::MatchPresentationState,
    cuts: &[u32],
) {
    let tiles = presentation.tile_atlas.as_ref().zip(pool.get("terrain"));
    let smudges = presentation.overlay_atlas.as_ref().zip(pool.get("smudge"));
    let draw_tiles = |pass: &mut wgpu::RenderPass<'a>, range: std::ops::Range<u32>| {
        if let Some((atlas, (buffer, count))) = tiles {
            let range = range.start.min(count)..range.end.min(count);
            batch.draw_zdepth_range(pass, &atlas.zdepth_bind_group, buffer, range);
        }
    };
    let mut drawn = 0;
    let mut smudge = 0;
    if let Some((atlas, (buffer, count))) = smudges {
        let count = count.min(cuts.len() as u32);
        while smudge < count {
            let cut = cuts[smudge as usize];
            let run = cuts[smudge as usize..count as usize]
                .iter()
                .take_while(|&&next| next == cut)
                .count() as u32;
            draw_tiles(pass, drawn..cut.max(drawn));
            drawn = cut.max(drawn);
            batch.draw_passthrough_range(pass, &atlas.texture, buffer, smudge, run);
            smudge += run;
        }
    }
    draw_tiles(pass, drawn..u32::MAX);
}

fn draw_pooled_no_depth<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    pool: &'a InstanceBufferPool,
    tex: Option<&'a BatchTexture>,
    key: &'static str,
) {
    if let (Some(t), Some((buf, count))) = (tex, pool.get(key)) {
        batch.draw_with_buffer_no_depth(pass, t, buf, count);
    }
}

fn draw_pooled_ui<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    pool: &'a InstanceBufferPool,
    tex: Option<&'a BatchTexture>,
    key: &'static str,
) {
    draw_pooled_with_camera(pass, batch, batch.ui_camera_bind_group(), pool, tex, key);
}

fn draw_pooled_with_camera(
    pass: &mut wgpu::RenderPass<'_>,
    batch: &BatchRenderer,
    camera: &wgpu::BindGroup,
    pool: &InstanceBufferPool,
    tex: Option<&BatchTexture>,
    key: &'static str,
) {
    if let (Some(t), Some((buf, count))) = (tex, pool.get(key)) {
        if count == 0 {
            return;
        }
        pass.set_pipeline(batch.overlay_pipeline());
        pass.set_bind_group(0, camera, &[]);
        pass.set_bind_group(1, &t.bind_group, &[]);
        pass.set_vertex_buffer(0, buf.slice(..));
        pass.draw(0..6, 0..count);
    }
}

pub(super) fn draw_pooled_surface_lines<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    pool: &'a InstanceBufferPool,
    tex: Option<&'a BatchTexture>,
    key: &'static str,
) {
    if let (Some(t), Some((buf, count))) = (tex, pool.get(key)) {
        batch.draw_surface_stores(pass, t, buf, count);
    }
}

pub(super) fn draw_pooled_surface_strokes<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    pool: &'a InstanceBufferPool,
    key: &'static str,
) {
    if let Some((buf, count)) = pool.get(key) {
        batch.draw_surface_strokes(pass, buf, count);
    }
}

fn draw_pooled_ui_passthrough<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    pool: &'a InstanceBufferPool,
    tex: Option<&'a BatchTexture>,
    key: &'static str,
) {
    if let (Some(t), Some((buf, count))) = (tex, pool.get(key)) {
        batch.draw_with_buffer_ui_passthrough(pass, t, buf, count);
    }
}

fn cell_body_runs(draws: &[CellBodyDraw]) -> Vec<(u32, u32, CellBodyDraw)> {
    // Worst case every draw is its own run; reserve that ceiling once.
    let mut runs = Vec::with_capacity(draws.len());
    let mut start = 0;
    while start < draws.len() {
        let draw = draws[start];
        let mut end = start + 1;
        while end < draws.len() && draws[end] == draw {
            end += 1;
        }
        runs.push((start as u32, (end - start) as u32, draw));
        start = end;
    }
    runs
}

pub(crate) fn draw_pooled_cell_bodies<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    pool: &'a InstanceBufferPool,
    overlay_atlas: Option<&'a OverlayAtlas>,
    bridge_atlas: Option<&'a BridgeAtlas>,
    key: &'static str,
    draws: &[CellBodyDraw],
) {
    let Some((buf, count)) = pool.get(key) else {
        return;
    };
    assert_eq!(
        count as usize,
        draws.len(),
        "cell body draws must describe the uploaded buffer"
    );
    for (start, count, draw) in cell_body_runs(draws) {
        let texture = match draw.atlas {
            CellBodyAtlas::Overlay => overlay_atlas.map(|atlas| {
                (
                    &atlas.texture,
                    atlas
                        .zshape_bind_group()
                        .unwrap_or_else(|| batch.default_zshape_bind_group()),
                )
            }),
            CellBodyAtlas::Bridge => {
                bridge_atlas.map(|atlas| (&atlas.texture, batch.default_zshape_bind_group()))
            }
        };
        let Some((texture, zshape)) = texture else {
            continue;
        };
        if draw.render_z == RenderZPolicy::None {
            batch.draw_passthrough_range(pass, texture, buf, start, count);
        } else {
            batch.draw_zsprite_range(
                pass,
                texture,
                zshape,
                buf,
                start,
                count,
                matches!(
                    draw.render_z,
                    RenderZPolicy::ReadWrite | RenderZPolicy::AlphaReadWrite
                ),
            );
        }
    }
}

pub(crate) fn draw_bridge_shadows(
    encoder: &mut wgpu::CommandEncoder,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    terrain: &mut crate::render::terrain_draw::TerrainDrawRenderer,
    tactical: [u32; 4],
    batch: &BatchRenderer,
    buffer: Option<(&wgpu::Buffer, u32)>,
    instances: &[SpriteInstance],
    texture: Option<&BatchTexture>,
) -> crate::render::terrain_draw::TerrainBatchStats {
    let (Some((buffer, count)), Some(texture)) = (buffer, texture) else {
        return Default::default();
    };
    assert_eq!(count as usize, instances.len());
    terrain.draw_span(
        encoder,
        color,
        depth,
        batch,
        |_| Some(texture),
        buffer,
        instances,
        (0..count).map(
            |index| crate::render::terrain_draw::DestinationEditCommand {
                index,
                piece: crate::render::terrain_draw::TerrainPiece::Shadow,
                render_z: RenderZPolicy::ReadWrite,
                atlas_slot: 0,
            },
        ),
        tactical,
    )
}

#[cfg(all(test, tests_app_presentation_render))]
mod tests {
    use super::{CellBodyAtlas, CellBodyDraw, RenderZPolicy, cell_body_runs};

    static PRODUCTION: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        include_str!("draw_passes.rs")
            .split_once("\nmod tests {")
            .expect("production source before tests")
            .0
            .replace("\r\n", "\n")
    });

    #[test]
    fn cell_body_runs_keep_the_sweep_across_atlases_and_policies() {
        use RenderZPolicy::{None, ReadWrite};
        let draw = |atlas, render_z| CellBodyDraw { atlas, render_z };
        let wall = draw(CellBodyAtlas::Overlay, ReadWrite);
        let ore = draw(CellBodyAtlas::Overlay, None);
        let bridge = draw(CellBodyAtlas::Bridge, ReadWrite);
        assert_eq!(
            cell_body_runs(&[ore, wall, wall, bridge, wall]),
            [(0, 1, ore), (1, 2, wall), (3, 1, bridge), (4, 1, wall)]
        );
        assert!(cell_body_runs(&[]).is_empty());
    }

    fn source_offset(needle: &str) -> usize {
        PRODUCTION
            .find(needle)
            .unwrap_or_else(|| panic!("missing production draw anchor {needle:?}"))
    }

    #[test]
    fn ground_marks_follow_the_kept_ground_and_precede_buildings_and_objects() {
        let kept = source_offset(".keep(&renderer.gpu.device, encoder)");
        let marks = source_offset("\"ground_marks\"");
        let rings = source_offset("\"ground_strokes\"");
        let building_bases = source_offset("ObjectDrawPhase::BuildingBase");
        let objects = source_offset("for layer in 0..=3 {");
        assert!(kept < marks, "the kept ground must not store the marks");
        assert!(
            marks < rings,
            "the ferry's circles follow the formation dots"
        );
        assert!(rings < building_bases && rings < objects);
    }

    #[test]
    fn fogged_snapshots_draw_between_the_ground_and_the_cell_bodies() {
        let ground = source_offset(".keep_ground(&renderer.gpu.device, encoder, ground)");
        let fogged = source_offset("pool.get(\"fogged_objects\")");
        let cell_bodies = source_offset("\"cell_body\",");
        let bridge_shadows = source_offset("pool.get(\"overlay_bridge_body_shadow\")");
        assert!(ground < fogged && fogged < cell_bodies && cell_bodies < bridge_shadows);
    }

    #[test]
    fn gsi_13_01_pixel_fx_and_timers_precede_native_outcome_and_chrono_capture() {
        let first_rally = source_offset("\"factory_rally_first\"");
        let ion_blasts = source_offset(".draw_ion_blasts(encoder, view)");
        let building_bases = source_offset("ObjectDrawPhase::BuildingBase");
        let objects = source_offset("for layer in 0..=3 {");
        let combat_lights = source_offset("data.persistent_lights.clone().collect()");
        let second_rally = source_offset("\"factory_rally_second\"");
        let target_lines = source_offset("\"target_lines\"");
        let tactical_lines = source_offset("&[data.tactical_lines]");
        let status = source_offset("super::object_extras::draw_object_extras(");
        let placement = source_offset("pool.get(\"placement\")");
        let sparkle = source_offset("pool.get(\"cell_sparkles\")");
        let timer_fill = source_offset("\"super_timer_fill\"");
        let timer_text = source_offset("\"super_timer_text\"");
        let outcome_start = source_offset("// TacticalDraw6D4B25->6D4E20");
        let outcome_shape = source_offset("\"outcome_shape\"");
        let outcome_text = source_offset("\"outcome_text\"");
        let chrono_capture = source_offset(".draw_tactical(");
        let screen_fixed = source_offset("// --- Screen-fixed UI:");
        let sidebar_blit = source_offset("surface.composite(");
        let full_window_scissor =
            source_offset("pass.set_scissor_rect(0, 0, target_width, target_height);");
        let first_screen_submission = source_offset("\"message_text\"");
        let tooltip_text = source_offset("\"tooltip_text\"");
        let build_fill = source_offset("\"build_text_fill\"");
        let build_text = source_offset("\"build_text_text\"");
        let pre_cursor_capture = source_offset(".stage_in_place_composition(");
        let cursor = source_offset("\"software_cursor\"");

        assert!(building_bases < first_rally);
        assert!(first_rally < ion_blasts);
        assert!(ion_blasts < objects);

        assert!(first_rally < combat_lights);
        assert!(combat_lights < second_rally);

        assert!(second_rally < placement);
        assert!(placement < target_lines);
        assert!(target_lines < tactical_lines);

        assert!(status < combat_lights);
        assert!(status < placement);
        assert!(placement < sparkle);

        assert!(sparkle < timer_fill);
        assert!(timer_fill < timer_text);
        assert!(timer_text < outcome_start);
        assert!(outcome_start < outcome_shape);
        assert!(outcome_shape < outcome_text);
        assert!(outcome_text < chrono_capture);
        assert!(chrono_capture < screen_fixed);

        assert!(screen_fixed < sidebar_blit);
        assert!(sidebar_blit < full_window_scissor);
        assert!(full_window_scissor < first_screen_submission);

        assert!(full_window_scissor < build_fill);

        assert!(tooltip_text < build_fill);

        assert!(build_fill < build_text);

        assert!(build_text < pre_cursor_capture);

        assert!(pre_cursor_capture < cursor);

        let timer_tail = &PRODUCTION[sparkle..outcome_start];
        assert_eq!(
            timer_tail.matches(".draw").count() + timer_tail.matches("draw_pooled").count(),
            3,
            "PixelFX and the two timer submissions precede the native result draw; \
             the Phobos build description draws \
             at the RenderFrame_main tail"
        );

        let tail = &PRODUCTION[tooltip_text..cursor];
        assert_eq!(
            tail.matches("\"build_text_fill\"").count(),
            1,
            "the Phobos build description draws exactly once, at the frame tail"
        );
    }

    #[test]
    fn gsi_04_01_retained_sidebar_radar_subpass_ends_with_content_boundary() {
        let chrome = source_offset("\"sidebar_chrome\"");
        let cameo = source_offset("\"sidebar_cameo\"");
        let cameo_hover = source_offset("\"sidebar_cameo_hover\"");
        let gclock = source_offset("\"sidebar_gclock\"");
        let unavailable = source_offset("\"sidebar_unavailable\"");
        let flash = source_offset("\"sidebar_flash\"");
        let queue_fill = source_offset("\"sidebar_queue_overlay\"");
        let queue_text = source_offset("\"sidebar_queue_text\"");
        let label_overlay = source_offset("\"sidebar_label_overlay\"");
        let label_text = source_offset("\"sidebar_label_text\"");
        let cameo_overlay = source_offset("\"sidebar_cameo_overlay\"");
        let sidebar_text = source_offset("\"sidebar_text\"");
        let radar_anim = source_offset("\"radar_anim\"");
        let minimap = source_offset("\"minimap\"");
        let viewport = source_offset("\"viewport_rect\"");
        let boundary = source_offset("\"radar_content_boundary\"");
        let message = source_offset("\"message_text\"");

        assert!(chrome < cameo);
        assert!(cameo < cameo_hover);
        assert!(cameo_hover < unavailable);
        assert!(unavailable < flash);
        assert!(flash < queue_fill);
        assert!(queue_fill < queue_text);
        assert!(queue_text < label_overlay);
        assert!(label_overlay < label_text);
        assert!(label_text < gclock);
        assert!(gclock < cameo_overlay);
        assert!(cameo_overlay < sidebar_text);
        assert!(sidebar_text < radar_anim);
        assert!(radar_anim < minimap);
        assert!(minimap < viewport);
        assert!(viewport < boundary);
        assert!(boundary < message);

        let retained_tail = &PRODUCTION[boundary..message];
        for later_retained_batch in [
            "\"sidebar_chrome\"",
            "\"sidebar_cameo\"",
            "\"sidebar_gclock\"",
            "\"sidebar_unavailable\"",
            "\"sidebar_flash\"",
            "\"sidebar_queue_overlay\"",
            "\"sidebar_queue_text\"",
            "\"sidebar_label_overlay\"",
            "\"sidebar_label_text\"",
            "\"sidebar_cameo_overlay\"",
            "\"sidebar_text\"",
            "\"radar_anim\"",
            "\"minimap\"",
            "\"viewport_rect\"",
        ] {
            assert!(
                !retained_tail.contains(later_retained_batch),
                "{later_retained_batch} must not overwrite the final radar outline"
            );
        }
    }

    #[test]
    fn gsi_04_01_sidebar_surface_is_finished_before_its_blit() {
        let surface_pass = source_offset("draw_sidebar_surface(\n        platform,");
        let frame_pass = source_offset("begin_main_pass(encoder, view, &world_depth)");
        let timer_text = source_offset("\"super_timer_text\"");
        let blit = source_offset("surface.composite(");
        let message = source_offset("\"message_text\"");

        assert!(surface_pass < frame_pass);
        assert!(timer_text < blit);
        assert!(blit < message);

        for layer in [
            "\"sidebar_chrome\"",
            "\"sidebar_cameo\"",
            "\"sidebar_gclock\"",
            "\"sidebar_cameo_overlay\"",
            "\"sidebar_text\"",
            "\"radar_anim\"",
            "\"minimap\"",
            "\"viewport_rect\"",
            "\"radar_content_boundary\"",
            "\"command_bar\"",
        ] {
            assert!(source_offset(layer) < frame_pass, "{layer}");
            assert!(!PRODUCTION[frame_pass..].contains(layer), "{layer}");
        }
    }

    #[test]
    fn tooltip_fill_binds_the_solid_texel_not_the_darken_strip() {
        let binding = source_offset("let solid = match_state");
        let fill = source_offset("\"tooltip_fill\"");
        let border = source_offset("\"tooltip_border\"");
        assert!(binding < fill);
        let slice = &PRODUCTION[binding..border];
        assert!(
            !slice.contains("darken_texture"),
            "tooltip lanes must not draw with the translucent darken strip"
        );
        assert!(fill < border);
    }
}

#[cfg(all(test, tests_app_presentation_render))]
#[path = "tmp_clear_gpu_tests.rs"]
mod tmp_clear_gpu_tests;
