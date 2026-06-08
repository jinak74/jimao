use super::draw_plan_lowering::{FrameHealthBar, ObjectExtrasRun, ObjectLayerPass};
use crate::app::presentation::sidebar_render::begin_main_load_pass;
use crate::app::presentation::ui_overlays::StatusTextRun;
use crate::render::batch::{BatchRenderer, BatchTexture, SpriteInstance};
use crate::render::selection_overlay::SelectionOverlay;
use crate::render::tactical_draw_plan::RenderZPolicy;
use crate::render::terrain_draw::{PackedCompositePiece, PackedSpriteKind, TerrainDrawRenderer};

pub(super) fn defer_health_to_frame(layer: &mut ObjectLayerPass, camera: [f32; 2], zoom: f32) {
    if zoom == 1.0 {
        return;
    }
    for run in &mut layer.extras_runs {
        let ObjectExtrasRun::Status {
            background,
            shield_background,
            fills,
            ..
        } = run
        else {
            continue;
        };
        if background.is_none() && shield_background.is_none() && fills.start == fills.end {
            continue;
        }
        let health = FrameHealthBar {
            background: background.take(),
            shield_background: shield_background.take(),
            fills: std::mem::replace(fills, fills.start..fills.start),
        };
        let first = health
            .background
            .or(health.shield_background)
            .unwrap_or(health.fills.start);
        let origin = layer.extras_instances[first as usize].position;
        let frame_origin: [f32; 2] =
            std::array::from_fn(|axis| ((origin[axis] - camera[axis]) * zoom + 0.5).floor());
        for index in health
            .background
            .into_iter()
            .chain(health.shield_background)
            .chain(health.fills.clone())
        {
            let instance = &mut layer.extras_instances[index as usize];

            for axis in 0..2 {
                let offset = ((instance.position[axis] - origin[axis]) * zoom).round();
                instance.position[axis] = camera[axis] + (frame_origin[axis] + offset) / zoom;
                instance.size[axis] = (instance.size[axis] * zoom).round() / zoom;
            }
        }
        layer.frame_health.push(health);
    }
}

pub(super) fn draw_frame_health<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    overlay: Option<&'a SelectionOverlay>,
    buffer: Option<&'a wgpu::Buffer>,
    layer: &ObjectLayerPass,
    cameras: [&'a wgpu::BindGroup; 2],
) {
    let (Some(overlay), Some(buffer)) = (overlay, buffer) else {
        return;
    };
    for health in &layer.frame_health {
        draw_health_bar(
            pass,
            batch,
            overlay,
            buffer,
            [health.background, health.shield_background],
            health.fills.clone(),
            cameras,
            true,
        );
    }
}

pub(super) fn draw_object_extras(
    encoder: &mut wgpu::CommandEncoder,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    terrain: &mut TerrainDrawRenderer,
    clip: [u32; 4],
    batch: &BatchRenderer,
    overlay: Option<&SelectionOverlay>,
    buffer: Option<&wgpu::Buffer>,
    font: Option<&BatchTexture>,
    layer: &ObjectLayerPass,
) {
    let mut next = 0;
    while next < layer.extras_runs.len() {
        if let ObjectExtrasRun::Lines { batch, .. } = &layer.extras_runs[next] {
            terrain.draw_surface_lines(encoder, color, std::slice::from_ref(batch));
            next += 1;
            continue;
        }

        let start = next;
        while matches!(
            layer.extras_runs.get(next),
            Some(ObjectExtrasRun::Status { .. })
        ) {
            next += 1;
        }
        draw_status_runs(
            encoder,
            color,
            depth,
            terrain,
            clip,
            batch,
            overlay,
            buffer,
            &layer.extras_instances,
            font,
            &layer.extras_runs[start..next],
        );
    }
}

pub(super) fn draw_status_runs(
    encoder: &mut wgpu::CommandEncoder,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    terrain: &mut TerrainDrawRenderer,
    clip: [u32; 4],
    batch: &BatchRenderer,
    overlay: Option<&SelectionOverlay>,
    buffer: Option<&wgpu::Buffer>,
    instances: &[SpriteInstance],
    font: Option<&BatchTexture>,
    runs: &[ObjectExtrasRun],
) {
    let (Some(overlay), Some(buffer)) = (overlay, buffer) else {
        return;
    };
    let mut pass = begin_main_load_pass(encoder, color, depth);
    pass.set_scissor_rect(clip[0], clip[1], clip[2], clip[3]);
    let mut next = 0;
    let mut pieces = Vec::new();
    while next < runs.len() {
        if pulse_marker(&runs[next], instances).is_some() {

            let end = next
                + terrain.disjoint_sprite_prefix(
                    runs[next..]
                        .iter()
                        .take_while(|run| pulse_marker(run, instances).is_some())
                        .map(|run| status_instances(run, instances)),
                    clip,
                );
            debug_assert!(end > next);
            pieces.clear();
            for run in &runs[next..end] {
                draw_status_prefix(&mut pass, batch, overlay, buffer, run, 1);
                let (index, instance) = pulse_marker(run, instances).unwrap();
                pieces.push(PackedCompositePiece {
                    index,
                    instance,
                    source: &overlay.pips().unwrap().texture().bind_group,
                    material: batch.default_zshape_bind_group(),
                    kind: PackedSpriteKind::IndexMask,
                });
            }
            drop(pass);
            terrain.note_external_passes(encoder, 1);

            terrain.draw_packed_composite(
                encoder,
                color,
                depth,
                batch,
                buffer,
                &pieces,
                RenderZPolicy::None,
                Some(clip),
            );
            pass = begin_main_load_pass(encoder, color, depth);
            pass.set_scissor_rect(clip[0], clip[1], clip[2], clip[3]);
            for run in &runs[next..end] {
                draw_status_group(&mut pass, batch, overlay, buffer, font, run);
            }
            next = end;
            continue;
        }
        let end = rank_run_end(runs, next);
        draw_status_run(
            &mut pass,
            batch,
            overlay,
            buffer,
            font,
            instances,
            &runs[next],
            (end - next) as u32,
        );
        next = end;
    }
    drop(pass);
    terrain.note_external_passes(encoder, 1);
}

pub(super) fn draw_status_run<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    overlay: &'a SelectionOverlay,
    buffer: &'a wgpu::Buffer,
    font: Option<&'a BatchTexture>,
    instances: &[SpriteInstance],
    run: &ObjectExtrasRun,
    rank_count: u32,
) {
    draw_status_prefix(pass, batch, overlay, buffer, run, rank_count);
    let ObjectExtrasRun::Status { self_heal, .. } = run else {
        unreachable!("line parents fence status attachment passes");
    };
    if let (Some(index), Some(shape)) = (self_heal, overlay.pips()) {
        assert_eq!(
            instances[*index as usize].draw_state.native_selector_bits(),
            0
        );
        batch.draw_with_buffer_passthrough_range(pass, shape.texture(), buffer, *index, 1);
    }
    draw_status_group(pass, batch, overlay, buffer, font, run);
}

pub(super) fn has_pulse_marker(run: &ObjectExtrasRun, instances: &[SpriteInstance]) -> bool {
    pulse_marker(run, instances).is_some()
}

pub(super) fn status_footprint(
    terrain: &TerrainDrawRenderer,
    tactical: [u32; 4],
    run: &ObjectExtrasRun,
    instances: &[SpriteInstance],
) -> Option<[u32; 4]> {
    terrain.sprites_footprint(status_instances(run, instances), tactical)
}

fn pulse_marker<'a>(
    run: &ObjectExtrasRun,
    instances: &'a [SpriteInstance],
) -> Option<(u32, &'a SpriteInstance)> {
    let ObjectExtrasRun::Status {
        self_heal: Some(index),
        ..
    } = run
    else {
        return None;
    };
    let instance = &instances[*index as usize];
    (instance.draw_state.native_selector_bits() == 1).then_some((*index, instance))
}

fn status_instances<'a>(
    run: &ObjectExtrasRun,
    instances: &'a [SpriteInstance],
) -> &'a [SpriteInstance] {
    let ObjectExtrasRun::Status {
        bomb_clock,
        wrench,
        power_off,
        rank,
        background,
        shield_background,
        fills,
        scale,
        self_heal,
        group_rectangles,
        group_text,
        digital_text,
        digital_shapes,
        talk_bubble,
        ..
    } = run
    else {
        unreachable!("only a status run has status instances");
    };
    let mut first = u32::MAX;
    let mut last = 0;
    for index in [
        *bomb_clock,
        *wrench,
        *power_off,
        *rank,
        *background,
        *shield_background,
        *self_heal,
        *talk_bubble,
    ]
    .into_iter()
    .flatten()
    {
        first = first.min(index);
        last = last.max(index + 1);
    }
    for (_, index) in digital_shapes {
        first = first.min(*index);
        last = last.max(*index + 1);
    }
    for (rectangles, text) in digital_text {
        first = first.min(rectangles.start);
        last = last.max(text.end);
    }
    for range in [fills, scale, group_rectangles, group_text] {
        if !range.is_empty() {
            first = first.min(range.start);
            last = last.max(range.end);
        }
    }
    &instances[first.min(last) as usize..last as usize]
}

fn draw_status_prefix<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    overlay: &'a SelectionOverlay,
    buffer: &'a wgpu::Buffer,
    run: &ObjectExtrasRun,
    rank_count: u32,
) {
    let ObjectExtrasRun::Status {
        bomb_clock,
        bomb_image,
        wrench,
        power_off,
        rank,
        rank_insignia,
        background,
        shield_background,
        fills,
        scale,
        ..
    } = run
    else {
        unreachable!("line parents fence status attachment passes");
    };

    if let (Some(index), Some(shape)) = (bomb_clock, overlay.bomb_strip(*bomb_image)) {

        batch.draw_passthrough_range(pass, shape.texture(), buffer, *index, 1);
    }
    if let (Some(index), Some(shape)) = (wrench, overlay.repair_wrench()) {

        batch.draw_passthrough_range(pass, shape.texture(), buffer, *index, 1);
    }

    if let (Some(index), Some(shape)) = (power_off, overlay.power_off()) {
        batch.draw_passthrough_range(pass, shape.texture(), buffer, *index, 1);
    }

    let rank_shape = match rank_insignia {
        Some(name) => overlay.insignia_shape(name),
        None => overlay.pips(),
    };
    if let (Some(index), Some(shape)) = (rank, rank_shape) {
        batch.draw_passthrough_range(pass, shape.texture(), buffer, *index, rank_count);
    }
    draw_health_bar(
        pass,
        batch,
        overlay,
        buffer,
        [*background, *shield_background],
        fills.clone(),
        [batch.camera_bind_group(), batch.surface_camera_bind_group()],
        false,
    );
    if let Some(shape) = overlay.scale_pips() {

        batch.draw_with_buffer_passthrough_range(
            pass,
            shape.texture(),
            buffer,
            scale.start,
            scale.end - scale.start,
        );
    }
}

fn draw_health_bar<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    overlay: &'a SelectionOverlay,
    buffer: &'a wgpu::Buffer,
    backgrounds: [Option<u32>; 2],
    fills: std::ops::Range<u32>,
    cameras: [&'a wgpu::BindGroup; 2],
    on_frame: bool,
) {
    let draw = |pass: &mut wgpu::RenderPass<'a>,
                texture: &'a BatchTexture,
                camera: &'a wgpu::BindGroup,
                instances: std::ops::Range<u32>| {
        if on_frame {
            batch.draw_frame_passthrough_range(pass, texture, buffer, camera, instances);
        } else {
            batch.draw_passthrough_range_bound(
                pass,
                texture,
                buffer,
                camera,
                instances.start,
                instances.end - instances.start,
            );
        }
    };
    if let Some(shape) = overlay.pipbrd() {

        for index in backgrounds.into_iter().flatten() {
            draw(&mut *pass, shape.texture(), cameras[0], index..index + 1);
        }
    }
    if let Some(shape) = overlay.pips() {
        draw(&mut *pass, shape.texture(), cameras[1], fills);
    }
}

fn draw_status_group<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    overlay: &'a SelectionOverlay,
    buffer: &'a wgpu::Buffer,
    font: Option<&'a BatchTexture>,
    run: &ObjectExtrasRun,
) {
    let ObjectExtrasRun::Status {
        group_rectangles,
        group_text,
        digital_text,
        digital_shapes,
        talk_bubble,
        ..
    } = run
    else {
        unreachable!("line parents fence status attachment passes");
    };

    draw_status_text_material(
        pass,
        batch,
        overlay.white_texture(),
        font,
        buffer,
        group_rectangles.clone(),
        group_text.clone(),
        batch.surface_camera_bind_group(),
    );

    for (rectangles, text) in digital_text {
        draw_status_text_material(
            pass,
            batch,
            overlay.white_texture(),
            font,
            buffer,
            rectangles.clone(),
            text.clone(),
            batch.surface_camera_bind_group(),
        );
    }
    #[cfg(feature = "phobos")]
    for (catalog, index) in digital_shapes {
        if let Some(shape) = overlay.digital_shape(*catalog as usize) {
            batch.draw_with_buffer_passthrough_range(pass, shape.texture(), buffer, *index, 1);
        }
    }
    if let (Some(index), Some(shape)) = (talk_bubble, overlay.talk_bubble()) {

        batch.draw_with_buffer_passthrough_range(pass, shape.texture(), buffer, *index, 1);
    }
}

pub(super) fn draw_building_status_text(
    encoder: &mut wgpu::CommandEncoder,
    color: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    terrain: &mut TerrainDrawRenderer,
    clip: [u32; 4],
    batch: &BatchRenderer,
    overlay: Option<&SelectionOverlay>,
    buffer: Option<&wgpu::Buffer>,
    font: Option<&BatchTexture>,
    runs: &[StatusTextRun],
    camera: &wgpu::BindGroup,
) {
    let (Some(overlay), Some(buffer)) = (overlay, buffer) else {
        return;
    };
    if runs.is_empty() {
        return;
    }
    let mut pass = begin_main_load_pass(encoder, color, depth);
    pass.set_scissor_rect(clip[0], clip[1], clip[2], clip[3]);
    for run in runs {
        draw_status_text_material(
            &mut pass,
            batch,
            overlay.white_texture(),
            font,
            buffer,
            run.rectangles.clone(),
            run.text.clone(),
            camera,
        );
    }
    drop(pass);
    terrain.note_external_passes(encoder, 1);
}

fn draw_status_text_material<'a>(
    pass: &mut wgpu::RenderPass<'a>,
    batch: &'a BatchRenderer,
    white: &'a BatchTexture,
    font: Option<&'a BatchTexture>,
    buffer: &'a wgpu::Buffer,
    rectangles: std::ops::Range<u32>,
    text: std::ops::Range<u32>,
    camera: &'a wgpu::BindGroup,
) {
    batch.draw_passthrough_range_bound(
        pass,
        white,
        buffer,
        camera,
        rectangles.start,
        rectangles.end - rectangles.start,
    );
    if let Some(font) = font {
        batch.draw_passthrough_range_bound(
            pass,
            font,
            buffer,
            camera,
            text.start,
            text.end - text.start,
        );
    }
}

fn rank_run_end(runs: &[ObjectExtrasRun], start: usize) -> usize {
    let ObjectExtrasRun::Status {
        bomb_clock: None,
        wrench: None,
        power_off: None,
        rank: Some(first),
        rank_insignia: first_insignia,
        background: None,
        shield_background: None,
        fills,
        scale,
        self_heal: None,
        talk_bubble: None,
        group_rectangles,
        group_text,
        ..
    } = &runs[start]
    else {
        return start + 1;
    };
    if !fills.is_empty()
        || !scale.is_empty()
        || !group_rectangles.is_empty()
        || !group_text.is_empty()
    {
        return start + 1;
    }
    let mut end = start + 1;
    while let Some(ObjectExtrasRun::Status {
        bomb_clock: None,
        wrench: None,
        power_off: None,
        rank: Some(index),
        rank_insignia,
        background: None,
        shield_background: None,
        fills,
        scale,
        self_heal: None,
        talk_bubble: None,
        group_rectangles,
        group_text,
        ..
    }) = runs.get(end)
    {
        if !fills.is_empty()
            || !scale.is_empty()
            || !group_rectangles.is_empty()
            || !group_text.is_empty()
            || *index != *first + (end - start) as u32
            || rank_insignia != first_insignia
        {
            break;
        }
        end += 1;
    }
    end
}

#[cfg(all(test, tests_app_presentation_render))]
#[path = "object_extras_tests.rs"]
mod tests;
