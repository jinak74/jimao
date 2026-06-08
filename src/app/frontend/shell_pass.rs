use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::render::batch::{BatchTexture, SpriteInstance};
use crate::render::shell_surface_present::SurfaceEffects;
use crate::render::shell_text::ShellTextDraw;
use crate::ui::shell::geom::RectPx;

pub(crate) fn owner_draw_button_label_rect(rect: RectPx, pressed: bool) -> RectPx {
    let (dx, dy) = if pressed { (2, 5) } else { (0, 1) };
    RectPx::new(
        rect.x + dx,
        rect.y + dy,
        (rect.w - 2 - dx).max(0),
        (rect.h - dy).max(0),
    )
}

pub(crate) fn software_cursor<'a>(
    platform: &mut PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &'a mut MatchState,
    persistence: &PersistenceState,
    depth: f32,
) -> Option<(&'a BatchTexture, SpriteInstance)> {
    use crate::app::input::precedence::{ModalPage, modal_page};
    if modal_page(platform, renderer, frontend, match_state, persistence)
        == Some(ModalPage::ShellMessageBox)
    {
        return None;
    }
    top_software_cursor(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
        depth,
    )
}

pub(crate) fn top_software_cursor<'a>(
    platform: &mut PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &'a mut MatchState,
    persistence: &PersistenceState,
    depth: f32,
) -> Option<(&'a BatchTexture, SpriteInstance)> {
    if !platform.owns_pointer() {
        return None;
    }
    let cursor = match_state.match_presentation.software_cursor.as_ref()?;

    let sequence = cursor.get(crate::app::types::CursorId::Default)?;
    let frame = sequence.frames.get(
        match_state
            .input
            .software_cursor_frame_index(crate::app::types::CursorId::Default, sequence)?,
    )?;
    if crate::app::input::hardware_cursor::takes_cursor(
        platform,
        renderer,
        &frontend.screen,
        &match_state.input,
        crate::app::types::CursorId::Default,
        0,
    ) {
        return None;
    }
    let texture = &sequence.frames.first()?.texture;
    let scale = crate::app::frontend::shell_layout::menu_cursor_scale(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
    );
    Some((
        texture,
        SpriteInstance {
            position: [
                match_state.input.cursor_x - sequence.hotspot[0] * scale,
                match_state.input.cursor_y - sequence.hotspot[1] * scale,
            ],
            size: [frame.width * scale, frame.height * scale],
            uv_origin: [0.0, 0.0],
            uv_size: [1.0, 1.0],
            depth,
            tint: [1.0, 1.0, 1.0],
            alpha: 1.0,
            ..Default::default()
        },
    ))
}

pub(crate) struct TexturedDraw<'a> {
    pub(crate) texture: &'a BatchTexture,
    pub(crate) instances: Vec<SpriteInstance>,
}

#[derive(Default)]
pub(crate) struct ShellComposition<'a> {
    pub(crate) draws: &'a [TexturedDraw<'a>],
    pub(crate) text: &'a [ShellTextDraw],
    pub(crate) cursor: Option<(&'a BatchTexture, SpriteInstance)>,
    pub(crate) effects: Option<SurfaceEffects>,

    pub(crate) smooth_art: bool,
}

pub(crate) fn encode_shell_pass(
    renderer: &RendererState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
    label: &str,
    composition: ShellComposition<'_>,
) {
    encode_composition(
        renderer,
        encoder,
        destination,
        label,
        composition,
        wgpu::LoadOp::Clear(crate::app::types::CLEAR_COLOR),
    );
}

pub(crate) fn encode_shell_pass_over_page(
    renderer: &RendererState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
    label: &str,
    composition: ShellComposition<'_>,
) {
    encode_composition(
        renderer,
        encoder,
        destination,
        label,
        composition,
        wgpu::LoadOp::Load,
    );
}

fn encode_composition(
    renderer: &RendererState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
    label: &str,
    composition: ShellComposition<'_>,
    color_load: wgpu::LoadOp<wgpu::Color>,
) {
    let ShellComposition {
        draws,
        text,
        cursor,
        effects,
        smooth_art,
    } = composition;
    let gpu = &renderer.gpu;
    let batch = &renderer.batch_renderer;
    batch.update_camera(
        gpu,
        gpu.config.width as f32,
        gpu.config.height as f32,
        0.0,
        0.0,
        1.0,
        crate::render::batch::DepthAxis::NONE,
    );
    let buffers: Vec<_> = draws
        .iter()
        .map(|draw| batch.create_instance_buffer(gpu, &draw.instances))
        .collect();
    let text_buffers: Vec<_> = text
        .iter()
        .map(|draw| batch.create_instance_buffer(gpu, &draw.instances))
        .collect();
    let cursor_buffer = cursor.as_ref().and_then(|(_, instance)| {
        batch.create_instance_buffer(gpu, std::slice::from_ref(instance))
    });
    let color = renderer.shell_surface_presenter.source_render_view();
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &color,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: color_load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: &renderer.depth_view,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    for (draw, buffer) in draws.iter().zip(&buffers) {
        if let Some((buffer, count)) = buffer.as_ref() {
            batch.draw_chrome(&mut pass, draw.texture, buffer, *count, smooth_art);
        }
    }
    crate::render::shell_text::draw_clipped(
        &mut pass,
        batch,
        renderer.bit_font.atlas(),
        text,
        &text_buffers,
        (gpu.config.width, gpu.config.height),
    );
    drop(pass);
    let presenter = &renderer.shell_surface_presenter;
    presenter.stage_cursor_free_composition(
        &renderer.retail_screenshot_frame_cache,
        &gpu.device,
        encoder,
        (gpu.config.width, gpu.config.height),
    );
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Shell cursor after retained composition"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &color,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: &renderer.depth_view,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Load,
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    if let (Some((texture, _)), Some((buffer, count))) = (cursor, cursor_buffer.as_ref()) {
        batch.draw_with_buffer_passthrough(&mut pass, texture, buffer, *count);
    }
    drop(pass);
    match effects {
        Some(effects) => {
            presenter.encode_present_with_effects(&gpu.queue, encoder, destination, effects)
        }
        None => presenter.encode_present(encoder, destination),
    }
}

pub(crate) fn encode_sprite_pass(
    gpu: &crate::render::gpu::GpuContext,
    batch: &crate::render::batch::BatchRenderer,
    encoder: &mut wgpu::CommandEncoder,
    targets: (&wgpu::TextureView, &wgpu::TextureView),
    label: &str,
    draws: &[TexturedDraw<'_>],
) {
    encode_sprite_layers(
        gpu,
        batch,
        encoder,
        targets,
        label,
        draws,
        wgpu::LoadOp::Clear(wgpu::Color::BLACK),
    );
}

pub(crate) fn encode_sprite_overlay(
    gpu: &crate::render::gpu::GpuContext,
    batch: &crate::render::batch::BatchRenderer,
    encoder: &mut wgpu::CommandEncoder,
    targets: (&wgpu::TextureView, &wgpu::TextureView),
    label: &str,
    draws: &[TexturedDraw<'_>],
) {
    encode_sprite_layers(
        gpu,
        batch,
        encoder,
        targets,
        label,
        draws,
        wgpu::LoadOp::Load,
    );
}

fn encode_sprite_layers(
    gpu: &crate::render::gpu::GpuContext,
    batch: &crate::render::batch::BatchRenderer,
    encoder: &mut wgpu::CommandEncoder,
    targets: (&wgpu::TextureView, &wgpu::TextureView),
    label: &str,
    draws: &[TexturedDraw<'_>],
    load: wgpu::LoadOp<wgpu::Color>,
) {
    let (width, height) = (gpu.config.width as f32, gpu.config.height as f32);
    let flat = crate::render::batch::DepthAxis::NONE;
    batch.update_camera(gpu, width, height, 0.0, 0.0, 1.0, flat);
    let buffers: Vec<_> = draws
        .iter()
        .map(|draw| batch.create_instance_buffer(gpu, &draw.instances))
        .collect();
    let (view, depth) = targets;
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            },
        })],

        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    for (draw, buffer) in draws.iter().zip(&buffers) {
        if let Some((buffer, count)) = buffer {
            batch.draw_with_buffer_passthrough(&mut pass, draw.texture, buffer, *count);
        }
    }
}

#[cfg(all(test, tests_app_frontend))]
mod tests {
    use super::*;

    #[test]
    fn owner_draw_label_clip_matches_native_up_and_pressed_rects() {
        let button = RectPx::new(644, 199, 156, 42);
        assert_eq!(
            owner_draw_button_label_rect(button, false),
            RectPx::new(644, 200, 154, 41)
        );
        assert_eq!(
            owner_draw_button_label_rect(button, true),
            RectPx::new(646, 204, 152, 37)
        );
    }
}
