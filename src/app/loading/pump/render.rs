use super::{LoadingProgressState, NativeLoadingScreenState};
use crate::app::loading::campaign_presentation::{
    CampaignLoadingLayout, CampaignLoadingPresentation,
};
use crate::app::loading::composition::{
    LoadingCompositionSnapshot, MmpbRegionRect, loading_authored_size, loading_base_origin,
};
use crate::app::loading::progress_row::{
    LoadingProgressRowLayout, LoadingProgressRowPlacement, LoadingProgressRowSnapshot,
    PROGRESS_ROW_MEASURE_TEXT, layout_loading_progress_row,
};
use crate::app::renderer_state::RendererState;
use crate::render::batch::{BatchRenderer, SpriteInstance};
use crate::render::bit_font::BitFont;
use crate::render::draw_state::DrawState;
use crate::render::gpu::GpuContext;
use crate::render::loading_screen_chrome::{LoadingScreenAtlas, LoadingScreenEntry};
use crate::render::shell_surface_present::ShellSurfacePresenter;
use crate::render::shell_text::{ScissorRect, ShellTextDraw, TextRect, draw_in_rect_scaled};
use crate::ui::shell::geom::{ShellAlign, ShellScale};

const BACKGROUND_DEPTH: f32 = 0.90;
const PREVIEW_DEPTH: f32 = 0.80;
const MARKER_DEPTH: f32 = 0.70;

const CAMPAIGN_TITLE_TEXT_DEPTH: f32 = 0.70;
const TEXT_BACKING_DEPTH: f32 = 0.60;
const TEXT_DEPTH: f32 = 0.50;
const TEXT_BACKING_ALPHA: f32 = 159.0 / 255.0;
const TEXT_BACKING_PADDING: f32 = 2.0;

const PROGRESS_FRAME_DEPTH: f32 = 0.20;
const PROGRESS_DEPTH: f32 = 0.10;

const SIDE_ICON_DEPTH: f32 = 0.10;

const ROW_LABEL_DEPTH: f32 = 0.05;

fn encode_blank(
    presenter: &ShellSurfacePresenter,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) {
    let target = presenter.source_render_view();
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Loading Blank"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &target,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(crate::app::types::CLEAR_COLOR),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    presenter.encode_present(encoder, destination);
}

pub(super) fn encode_blank_loading_frame(
    renderer: &RendererState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) {
    encode_blank(&renderer.shell_surface_presenter, encoder, destination);
}

pub(super) fn present_blank(
    gpu: &GpuContext,
    presenter: &ShellSurfacePresenter,
    batch: &BatchRenderer,
    performance_overlay: &crate::app::diagnostics::performance_overlay::PerformanceOverlay,
    font: &BitFont,
) -> anyhow::Result<()> {
    let Some(output) = gpu
        .acquire_frame()
        .map_err(|e| anyhow::anyhow!("blank frame surface texture: {e}"))?
    else {
        return Ok(());
    };
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Game Mode Blank"),
        });
    encode_blank(presenter, &mut encoder, &output.texture);
    performance_overlay.encode(gpu, batch, &mut encoder, &output.texture, font, None);

    gpu.encode_color_vision(&mut encoder, &output.texture);
    gpu.queue.submit(std::iter::once(encoder.finish()));
    output.present(&gpu.queue);
    Ok(())
}

pub(super) fn encode_native_loading_frame(
    renderer: &RendererState,
    native: &NativeLoadingScreenState,
    scale: ShellScale,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> anyhow::Result<()> {
    let Some(atlas) = native.atlas.as_ref() else {
        return Err(anyhow::anyhow!(
            "native loading atlas was not available for render"
        ));
    };
    let frame_plan = build_native_loading_frame_plan(
        &renderer.bit_font,
        atlas,
        native.composition.as_ref(),
        native.campaign_presentation.as_ref(),
        &native.progress_row,
        &native.progress,
        native.backing_rgb,
        native.text_rgb,
        [renderer.gpu.config.width, renderer.gpu.config.height],
        scale,
    );
    encode_native_loading_plan(
        &renderer.gpu,
        &renderer.shell_surface_presenter,
        &renderer.depth_view,
        &renderer.batch_renderer,
        &renderer.bit_font,
        atlas,
        frame_plan,
        encoder,
        destination,
    )
}

struct NativeLoadingTextDraw {
    backing: Vec<SpriteInstance>,
    text: ShellTextDraw,
}

struct NativeLoadingFramePlan {

    wide: Vec<SpriteInstance>,
    instances: Vec<SpriteInstance>,
    text_draws: Vec<NativeLoadingTextDraw>,
}

fn native_loading_row_layout(
    font: &BitFont,
    progress_frame: LoadingScreenEntry,
    insignia_measure_size: Option<[i32; 2]>,
    progress: &LoadingProgressState,
    render_size: [u32; 2],
    campaign: Option<&CampaignLoadingPresentation>,
    scale: ShellScale,
    source_index: usize,
    participant_count: usize,
) -> Option<LoadingProgressRowLayout> {
    if progress.current_value() == 0.0 {
        return None;
    }
    let placement = campaign.map_or(
        LoadingProgressRowPlacement::StandardSkirmish {
            render_size,
            participants: participant_count,
        },
        |campaign| LoadingProgressRowPlacement::Campaign(campaign.layout.progress_point),
    );
    Some(layout_loading_progress_row(
        placement,
        [
            progress_frame.pixel_size[0] as i32,
            progress_frame.pixel_size[1] as i32,
        ],
        insignia_measure_size.filter(|_| campaign.is_none()),
        [
            font.text_width(PROGRESS_ROW_MEASURE_TEXT) as i32,
            font.cell_height() as i32,
        ],
        scale,
        source_index,
    ))
}

fn build_native_loading_text_draws(
    font: &BitFont,
    solid_texel: LoadingScreenEntry,
    composition: Option<&LoadingCompositionSnapshot>,
    campaign: Option<&CampaignLoadingPresentation>,
    row_label: &str,
    row_layout: Option<&LoadingProgressRowLayout>,
    text_rgb: [f32; 3],
    row_rgb: [f32; 3],
    render_size: [u32; 2],
    scale: ShellScale,
) -> Vec<NativeLoadingTextDraw> {
    let mut draws = Vec::with_capacity(5);
    if let Some(campaign) = campaign {

        if let Some(text) = campaign.title.as_deref() {
            let mut draw = build_native_loading_text_draw(
                font,
                solid_texel,
                text,
                crate::ui::shell::geom::RectPx::new(
                    campaign.title_origin[0],
                    campaign.title_origin[1],
                    0,
                    0,
                ),
                text_rgb,
                ShellAlign::NONE,
                None,
                CAMPAIGN_TITLE_TEXT_DEPTH,
                scale.factor(),
            );
            draw.text.scissor = ScissorRect {
                x: 0,
                y: 0,
                w: render_size[0],
                h: render_size[1],
            };
            draws.push(draw);
        }
        if let Some(text) = campaign.briefing.as_deref() {

            let measured = font.wrap_layout(
                text,
                CampaignLoadingPresentation::BRIEFING_WRAP_WIDTH as u32,
            );

            let grow = |px: i32| (px as f32 * scale.factor()).round() as i32;
            draws.push(build_native_loading_text_draw(
                font,
                solid_texel,
                text,
                crate::ui::shell::geom::RectPx::new(
                    campaign.briefing_origin[0],
                    campaign.briefing_origin[1],
                    grow(measured.width as i32),
                    grow(measured.height as i32),
                ),
                text_rgb,
                ShellAlign::V_CENTER,
                Some(CampaignLoadingPresentation::BRIEFING_BACKING_PADDING as f32),
                TEXT_DEPTH,
                scale.factor(),
            ));
        }
        return draws;
    }
    if let Some(composition) = composition {
        if let Some(text) = composition.text.country_name.as_deref() {
            draws.push(build_native_loading_text_draw(
                font,
                solid_texel,
                text,
                composition.text_rects.country_name,
                text_rgb,
                ShellAlign::H_RIGHT,
                Some(TEXT_BACKING_PADDING),
                TEXT_DEPTH,
                scale.factor(),
            ));
        }
        if let Some(text) = composition.text.special_unit.as_deref() {
            draws.push(build_native_loading_text_draw(
                font,
                solid_texel,
                text,
                composition.text_rects.special_unit,
                [0.0, 0.0, 0.0],
                ShellAlign::NONE,
                None,
                TEXT_DEPTH,
                scale.factor(),
            ));
        }
        if let Some(text) = composition.text.load_brief.as_deref() {
            draws.push(build_native_loading_text_draw(
                font,
                solid_texel,
                text,
                composition.text_rects.load_brief,
                text_rgb,
                ShellAlign::NONE,
                Some(TEXT_BACKING_PADDING),
                TEXT_DEPTH,
                scale.factor(),
            ));
        }
        if let Some(text) = composition.text.loading.as_deref() {
            draws.push(build_native_loading_text_draw(
                font,
                solid_texel,
                text,
                composition.text_rects.loading,
                text_rgb,
                ShellAlign::NONE,
                Some(TEXT_BACKING_PADDING),
                TEXT_DEPTH,
                scale.factor(),
            ));
        }
    }
    if let Some(layout) = row_layout
        && !row_label.is_empty()
        && layout.label_rect.w > 0
        && layout.label_rect.h > 0
    {
        draws.push(build_native_loading_text_draw(
            font,
            solid_texel,
            row_label,
            layout.label_rect,
            row_rgb,
            ShellAlign::NONE,
            None,
            ROW_LABEL_DEPTH,
            scale.factor(),
        ));
    }
    draws
}

fn build_native_loading_text_draw(
    font: &BitFont,
    solid_texel: LoadingScreenEntry,
    text: &str,
    rect: crate::ui::shell::geom::RectPx,
    color: [f32; 3],
    align: ShellAlign,
    backing_padding: Option<f32>,
    depth: f32,
    glyph_scale: f32,
) -> NativeLoadingTextDraw {
    let width = rect.w.max(0) as u32;
    let height = rect.h.max(0) as u32;
    let text_rect = TextRect {
        x: rect.x,
        y: rect.y,
        w: width,
        h: height,
    };
    let text_draw = draw_in_rect_scaled(
        font,
        text,
        text_rect,
        color,
        align,
        [0.0, 0.0],
        depth,
        glyph_scale,
    );
    let mut backing = Vec::new();

    if let Some(padding) = backing_padding
        && !text_draw.instances.is_empty()
    {

        let authored = (width as f32 / glyph_scale).round().max(0.0) as u32;
        let authored_height = (height as f32 / glyph_scale).round().max(0.0) as u32;
        let layout = font.wrap_layout(text, authored);
        let aligned_x = if align.contains(ShellAlign::H_RIGHT) && layout.width < authored {
            rect.x + ((authored - layout.width) as f32 * glyph_scale) as i32
        } else if align.contains(ShellAlign::H_CENTER) && layout.width < authored {
            rect.x + (((authored - layout.width) as f32 * glyph_scale) / 2.0) as i32
        } else {
            rect.x
        };
        push_entry_tinted(
            &mut backing,
            solid_texel,
            [aligned_x as f32 - padding, rect.y as f32 - padding],
            [
                (layout.width as f32 + padding * 2.0) * glyph_scale,
                ((layout.height.min(authored_height) as f32 + padding * 2.0) * glyph_scale),
            ],
            TEXT_BACKING_DEPTH,
            [0.0, 0.0, 0.0],
        );
        if let Some(instance) = backing.last_mut() {
            instance.alpha = TEXT_BACKING_ALPHA;
        }
    }
    NativeLoadingTextDraw {
        backing,
        text: text_draw,
    }
}

pub(super) fn is_wide(scale: ShellScale) -> bool {
    !scale.is_unscaled() && scale.dialog_rect().x > 0
}

fn wide_quads(atlas: &LoadingScreenAtlas, scale: ShellScale) -> Option<Vec<SpriteInstance>> {
    let picture = atlas.wide_picture.as_ref().filter(|_| is_wide(scale))?;
    Some(picture.around_dialog(scale.window(), scale.dialog_rect(), BACKGROUND_DEPTH))
}

fn build_native_loading_instances(
    atlas: &LoadingScreenAtlas,
    composition: Option<&LoadingCompositionSnapshot>,
    campaign: Option<&CampaignLoadingPresentation>,
    base_origin: [i32; 2],
    scale: ShellScale,
    skirmish_colors: crate::rules::skirmish_colors::SkirmishColorMode,
) -> Vec<SpriteInstance> {
    let mut instances = Vec::with_capacity(12);
    let pictured = atlas.wide_picture.is_some() && is_wide(scale);
    if let Some(campaign) = campaign {
        push_campaign_loading_chrome(
            &mut instances,
            &campaign.layout,
            atlas
                .background
                .expect("campaign atlas has its required background"),
            atlas.title_bar,
            atlas.progress_background,
            atlas.solid_texel,
            scale,
        );
    } else if let Some(background) = atlas.background.filter(|_| !pictured) {

        let [x, y] = scale.scale_point(base_origin);
        push_entry_scaled(
            &mut instances,
            background,
            [x as f32, y as f32],
            scale.art_size(background.pixel_size[0], background.pixel_size[1]),
            BACKGROUND_DEPTH,
            [1.0; 3],
        );
    }

    if campaign.is_none()
        && let Some(composition) = composition
    {
        if let (Some(prepared), Some(preview_entry)) = (composition.preview.as_ref(), atlas.preview)
        {

            push_entry_scaled(
                &mut instances,
                preview_entry,
                [
                    (prepared.region.x + prepared.fit.pad_x) as f32,
                    (prepared.region.y + prepared.fit.pad_y) as f32,
                ],
                [prepared.fit.width as f32, prepared.fit.height as f32],
                PREVIEW_DEPTH,
                [1.0; 3],
            );
        }

        if let Some(prepared) = composition.preview.as_ref() {
            for marker in &composition.markers {
                let color_key =
                    skirmish_colors.entry_for_priority(i32::from(marker.color_priority)) as u8;
                let Some(entry) = atlas.mmpb_markers.get(&color_key).copied() else {
                    continue;
                };
                push_entry_clipped(
                    &mut instances,
                    entry,
                    [marker.anchor.screen_x, marker.anchor.screen_y],
                    MARKER_DEPTH,
                    prepared.region,
                    scale,
                );
            }
        }
    }

    instances
}

fn push_loading_participant_row(
    instances: &mut Vec<SpriteInstance>,
    progress_frame: LoadingScreenEntry,
    side_icon: Option<LoadingScreenEntry>,
    solid_texel: LoadingScreenEntry,
    progress: &LoadingProgressState,
    backing_rgb: Option<[f32; 3]>,
    layout: &LoadingProgressRowLayout,
    scale: ShellScale,
) {
    let bar_origin = [layout.bar_origin[0] as f32, layout.bar_origin[1] as f32];
    push_progress_meter(
        instances,
        progress_frame,
        solid_texel,
        progress,
        bar_origin,
        backing_rgb,
        scale,
        [PROGRESS_FRAME_DEPTH, PROGRESS_DEPTH],
    );
    if let (Some(icon), Some(origin)) = (side_icon, layout.icon_origin) {
        push_entry_scaled(
            instances,
            icon,
            [origin[0] as f32, origin[1] as f32],
            scale.art_size(icon.pixel_size[0], icon.pixel_size[1]),
            SIDE_ICON_DEPTH,
            [1.0; 3],
        );
    }
}

fn push_campaign_loading_chrome(
    out: &mut Vec<SpriteInstance>,
    layout: &CampaignLoadingLayout,
    background: LoadingScreenEntry,
    title_bar: Option<LoadingScreenEntry>,
    progress_background: Option<LoadingScreenEntry>,
    solid_texel: LoadingScreenEntry,
    scale: ShellScale,
) {
    for (entry, rect) in [
        (title_bar, layout.title),
        (Some(background), layout.body),
        (progress_background, layout.bar),
    ] {
        if let Some(entry) = entry {
            push_entry_scaled(
                out,
                entry,
                [rect.x as f32, rect.y as f32],
                scale.art_size(entry.pixel_size[0], entry.pixel_size[1]),
                BACKGROUND_DEPTH,
                [1.0; 3],
            );
        } else {
            push_entry_tinted(
                out,
                solid_texel,
                [rect.x as f32, rect.y as f32],
                [rect.w as f32, rect.h as f32],
                BACKGROUND_DEPTH,
                [0.0; 3],
            );
        }
    }
}

pub(crate) fn push_progress_meter(
    out: &mut Vec<SpriteInstance>,
    frame: LoadingScreenEntry,
    solid_texel: LoadingScreenEntry,
    progress: &LoadingProgressState,
    bar_origin: [f32; 2],
    backing_rgb: Option<[f32; 3]>,
    scale: ShellScale,
    [outline_depth, fill_depth]: [f32; 2],
) {
    let bar_size = scale.art_size(frame.pixel_size[0], frame.pixel_size[1]);

    let ring = (3.0 * scale.factor()).round();
    let frame_origin = [bar_origin[0] - ring, bar_origin[1] - ring];
    let frame_size = [bar_size[0] + 2.0 * ring, bar_size[1] + 2.0 * ring];
    if let Some(frame_rgb) = backing_rgb {
        let stroke = scale.factor().round().max(1.0);
        let [frame_w, frame_h] = frame_size;
        let [frame_x, frame_y] = frame_origin;
        for (origin, size) in [
            ([frame_x, frame_y], [frame_w, stroke]),
            ([frame_x, frame_y + frame_h - stroke], [frame_w, stroke]),
            ([frame_x, frame_y], [stroke, frame_h]),
            ([frame_x + frame_w - stroke, frame_y], [stroke, frame_h]),
        ] {
            push_entry_tinted(
                out,
                solid_texel,
                origin,
                size,
                outline_depth,
                frame_rgb,
            );
        }
    }
    let full_width = frame.pixel_size[0].max(1.0);
    let progress_width = progress.fill_width_gamemd_ftol_positive_domain(full_width as u32);
    if progress_width > 0 {

        push_progress_fill(
            out,
            frame,
            bar_origin,
            progress_width,
            scale,
            fill_depth,
        );
    }
}

fn build_native_loading_frame_plan(
    font: &BitFont,
    atlas: &LoadingScreenAtlas,
    composition: Option<&LoadingCompositionSnapshot>,
    campaign: Option<&CampaignLoadingPresentation>,
    progress_row: &LoadingProgressRowSnapshot,
    progress: &LoadingProgressState,
    backing_rgb: [f32; 3],
    text_rgb: [f32; 3],
    render_size: [u32; 2],
    scale: ShellScale,
) -> NativeLoadingFramePlan {
    let authored = loading_authored_size(render_size, scale);
    let mut instances = build_native_loading_instances(
        atlas,
        composition,
        campaign,
        loading_base_origin(authored),
        scale,
        progress_row.skirmish_colors,
    );
    let mut text_draws = build_native_loading_text_draws(
        font,
        atlas.solid_texel,
        composition,
        campaign,
        "",
        None,
        text_rgb,
        backing_rgb,
        render_size,
        scale,
    );
    if campaign.is_some() {

        if let Some(layout) = native_loading_row_layout(
            font,
            atlas.progress_frame0,
            None,
            progress,
            render_size,
            campaign,
            scale,
            0,
            1,
        ) {
            push_loading_participant_row(
                &mut instances,
                atlas.progress_frame0,
                None,
                atlas.solid_texel,
                progress,
                None,
                &layout,
                scale,
            );
        }
    } else {

        for (index, row) in progress_row.participants.iter().enumerate() {
            let art = atlas.participants.get(index).copied().unwrap_or(
                crate::render::loading_screen_chrome::LoadingParticipantArt {
                    progress_frame: atlas.progress_frame0,
                    side_icon: atlas.side_icon,
                },
            );
            let Some(layout) = native_loading_row_layout(
                font,
                art.progress_frame,
                atlas.insignia_measure_size,
                progress,
                render_size,
                None,
                scale,
                index,
                progress_row.participants.len(),
            ) else {
                continue;
            };
            let row_progress = row.remote_progress.as_ref().unwrap_or(progress);
            push_loading_participant_row(
                &mut instances,
                art.progress_frame,
                art.side_icon,
                atlas.solid_texel,
                row_progress,
                Some(row.backing_rgb),
                &layout,
                scale,
            );
            text_draws.extend(build_native_loading_text_draws(
                font,
                atlas.solid_texel,
                None,
                None,
                &row.label,
                Some(&layout),
                text_rgb,
                row.backing_rgb,
                render_size,
                scale,
            ));
        }
    }
    NativeLoadingFramePlan {
        wide: wide_quads(atlas, scale).unwrap_or_default(),
        instances,
        text_draws,
    }
}

pub(super) fn present_native_loading(
    gpu: &GpuContext,
    presenter: &ShellSurfacePresenter,
    depth_view: &wgpu::TextureView,
    batch: &BatchRenderer,
    font: &BitFont,
    performance_overlay: &crate::app::diagnostics::performance_overlay::PerformanceOverlay,
    atlas: &LoadingScreenAtlas,
    composition: Option<&LoadingCompositionSnapshot>,
    campaign: Option<&CampaignLoadingPresentation>,
    progress_row: &LoadingProgressRowSnapshot,
    progress: &LoadingProgressState,
    backing_rgb: [f32; 3],
    text_rgb: [f32; 3],
    render_size: [u32; 2],
    scale: ShellScale,
) -> anyhow::Result<()> {
    let Some(output) = gpu
        .acquire_frame()
        .map_err(|e| anyhow::anyhow!("loading repaint surface texture: {e}"))?
    else {
        return Ok(());
    };
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("Native Loading Repaint"),
        });

    let frame_plan = build_native_loading_frame_plan(
        font,
        atlas,
        composition,
        campaign,
        progress_row,
        progress,
        backing_rgb,
        text_rgb,
        render_size,
        scale,
    );
    encode_native_loading_plan(
        gpu,
        presenter,
        depth_view,
        batch,
        font,
        atlas,
        frame_plan,
        &mut encoder,
        &output.texture,
    )?;
    performance_overlay.encode(gpu, batch, &mut encoder, &output.texture, font, None);

    gpu.encode_color_vision(&mut encoder, &output.texture);
    gpu.queue.submit(std::iter::once(encoder.finish()));
    output.present(&gpu.queue);
    Ok(())
}

fn encode_native_loading_plan(
    gpu: &GpuContext,
    presenter: &ShellSurfacePresenter,
    depth_view: &wgpu::TextureView,
    batch: &BatchRenderer,
    font: &BitFont,
    atlas: &LoadingScreenAtlas,
    frame_plan: NativeLoadingFramePlan,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> anyhow::Result<()> {
    let view = presenter.source_render_view();
    let wide_buffer = batch.create_instance_buffer(gpu, &frame_plan.wide);
    let instances = frame_plan.instances;
    let text_draws = frame_plan.text_draws;
    batch.update_camera(
        gpu,
        gpu.config.width as f32,
        gpu.config.height as f32,
        0.0,
        0.0,
        1.0,
        crate::render::batch::DepthAxis::NONE,
    );
    let Some((buffer, count)) = batch.create_instance_buffer(gpu, &instances) else {
        return Err(anyhow::anyhow!(
            "loading repaint instances could not be uploaded"
        ));
    };
    let backing_buffers = text_draws
        .iter()
        .map(|draw| batch.create_instance_buffer(gpu, &draw.backing))
        .collect::<Vec<_>>();
    let text_buffers = text_draws
        .iter()
        .map(|draw| batch.create_instance_buffer(gpu, &draw.text.instances))
        .collect::<Vec<_>>();

    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Native Loading Repaint"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(crate::app::types::CLEAR_COLOR),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth_view,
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
        if let (Some(picture), Some((buffer, count))) =
            (atlas.wide_picture.as_ref(), wide_buffer.as_ref())
        {
            let texture = picture.batch_texture();
            batch.draw_with_buffer_passthrough(&mut pass, texture, buffer, *count);
        }
        batch.draw_with_buffer_passthrough(&mut pass, &atlas.texture, &buffer, count);
        for ((draw, backing_buffer), text_buffer) in text_draws
            .iter()
            .zip(backing_buffers.iter())
            .zip(text_buffers.iter())
        {

            pass.set_scissor_rect(0, 0, gpu.config.width, gpu.config.height);
            if let Some((buffer, count)) = backing_buffer.as_ref() {
                batch.draw_with_buffer_passthrough(&mut pass, &atlas.texture, buffer, *count);
            }
            let Some((buffer, count)) = text_buffer.as_ref() else {
                continue;
            };
            let Some(scissor) = draw
                .text
                .scissor
                .within(gpu.config.width, gpu.config.height)
            else {
                continue;
            };
            pass.set_scissor_rect(scissor.x, scissor.y, scissor.w, scissor.h);
            batch.draw_with_buffer_passthrough(&mut pass, font.atlas(), buffer, *count);
        }
        pass.set_scissor_rect(0, 0, gpu.config.width, gpu.config.height);
    }

    presenter.encode_present(encoder, destination);
    Ok(())
}

fn push_entry_scaled(
    out: &mut Vec<SpriteInstance>,
    entry: LoadingScreenEntry,
    position: [f32; 2],
    size: [f32; 2],
    depth: f32,
    tint: [f32; 3],
) {
    out.push(SpriteInstance {
        position,
        size,
        uv_origin: entry.uv_origin,
        uv_size: entry.uv_size,
        depth,
        tint,
        alpha: 1.0,
        draw_state: DrawState::default(),
        ..Default::default()
    });
}

fn push_entry_clipped(
    out: &mut Vec<SpriteInstance>,
    entry: LoadingScreenEntry,
    position: [i32; 2],
    depth: f32,
    clip: MmpbRegionRect,
    scale: ShellScale,
) {
    let [art_w, art_h] = scale.art_size(entry.pixel_size[0], entry.pixel_size[1]);
    let (width, height) = (art_w.round() as i32, art_h.round() as i32);
    if width <= 0 || height <= 0 {
        return;
    }
    let left = position[0].max(clip.x);
    let top = position[1].max(clip.y);
    let right = (position[0] + width).min(clip.x + clip.width);
    let bottom = (position[1] + height).min(clip.y + clip.height);
    if right <= left || bottom <= top {
        return;
    }

    let visible = [(right - left) as f32, (bottom - top) as f32];
    let cropped = [(left - position[0]) as f32, (top - position[1]) as f32];
    out.push(SpriteInstance {
        position: [left as f32, top as f32],
        size: visible,
        uv_origin: [
            entry.uv_origin[0] + entry.uv_size[0] * cropped[0] / art_w.max(1.0),
            entry.uv_origin[1] + entry.uv_size[1] * cropped[1] / art_h.max(1.0),
        ],
        uv_size: [
            entry.uv_size[0] * visible[0] / art_w.max(1.0),
            entry.uv_size[1] * visible[1] / art_h.max(1.0),
        ],
        depth,
        tint: [1.0, 1.0, 1.0],
        alpha: 1.0,
        draw_state: DrawState::default(),
        ..Default::default()
    });
}

fn push_entry_tinted(
    out: &mut Vec<SpriteInstance>,
    entry: LoadingScreenEntry,
    position: [f32; 2],
    size: [f32; 2],
    depth: f32,
    tint: [f32; 3],
) {
    push_entry_scaled(out, entry, position, size, depth, tint);
}

fn push_progress_fill(
    out: &mut Vec<SpriteInstance>,
    entry: LoadingScreenEntry,
    position: [f32; 2],
    source_width: u32,
    scale: ShellScale,
    depth: f32,
) {
    let full_width = entry.pixel_size[0].max(1.0);
    let width = (source_width as f32).min(full_width);
    let fraction = width / full_width;
    out.push(SpriteInstance {
        position,
        size: scale.art_size(width, entry.pixel_size[1]),
        uv_origin: entry.uv_origin,
        uv_size: [entry.uv_size[0] * fraction, entry.uv_size[1]],
        depth,
        tint: [1.0, 1.0, 1.0],
        alpha: 1.0,
        draw_state: DrawState::default(),
        ..Default::default()
    });
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use serde_json::Value;

    fn retail_shape_entry(
        assets: &crate::assets::asset_manager::AssetManager,
        name: &str,
        uv_origin: [f32; 2],
    ) -> LoadingScreenEntry {
        let shape = crate::assets::shp_file::ShpFile::from_bytes(
            assets.get_ref(name).expect("retail loading SHP"),
        )
        .expect("retail loading SHP parses");
        LoadingScreenEntry {
            uv_origin,
            uv_size: [0.25, 0.125],
            pixel_size: [f32::from(shape.width), f32::from(shape.height)],
        }
    }

    fn marker_entry() -> LoadingScreenEntry {
        LoadingScreenEntry {
            uv_origin: [0.25, 0.5],
            uv_size: [0.1, 0.2],
            pixel_size: [12.0, 12.0],
        }
    }

    #[test]
    fn a_preview_wider_than_its_region_is_squashed_whole_not_cropped() {
        use crate::app::loading::composition::{aspect_fit_preview, mmpb_region_rect};

        let region = mmpb_region_rect(800);
        let fit = aspect_fit_preview(region, 400, 200).expect("valid fit");
        assert!(fit.width < 400, "fixture must exercise a downscale");

        let entry = LoadingScreenEntry {
            uv_origin: [0.5, 0.25],
            uv_size: [0.4, 0.2],
            pixel_size: [400.0, 200.0],
        };
        let mut instances = Vec::new();
        push_entry_scaled(
            &mut instances,
            entry,
            [(region.x + fit.pad_x) as f32, (region.y + fit.pad_y) as f32],
            [fit.width as f32, fit.height as f32],
            PREVIEW_DEPTH,
            [1.0; 3],
        );

        assert_eq!(instances.len(), 1);
        assert_eq!(instances[0].size, [fit.width as f32, fit.height as f32]);

        assert_eq!(instances[0].uv_origin, entry.uv_origin);
        assert_eq!(instances[0].uv_size, entry.uv_size);
    }

    #[test]
    fn the_progress_bar_is_the_only_layer_revealed_by_clipping_u() {
        let entry = LoadingScreenEntry {
            uv_origin: [0.0, 0.0],
            uv_size: [0.4, 0.05],
            pixel_size: [400.0, 10.0],
        };
        let mut instances = Vec::new();

        push_progress_fill(
            &mut instances,
            entry,
            [24.0, 332.0],
            100,
            crate::ui::shell::geom::RETAIL_SCALE,
            PROGRESS_DEPTH,
        );

        assert_eq!(instances.len(), 1);

        assert_eq!(instances[0].size, [100.0, 10.0]);
        assert_eq!(instances[0].uv_size, [0.4_f32 * 0.25, 0.05]);
    }

    #[test]
    fn markers_overhanging_the_preview_region_are_cut_off_at_its_edge() {
        let clip = MmpbRegionRect::new(499, 379, 216, 166);
        let mut instances = Vec::new();

        push_entry_clipped(
            &mut instances,
            marker_entry(),
            [707, 376],
            MARKER_DEPTH,
            clip,
            crate::ui::shell::geom::RETAIL_SCALE,
        );

        assert_eq!(instances.len(), 1);
        let instance = instances[0];
        assert_eq!(instance.position, [707.0, 379.0]);
        assert_eq!(instance.size, [8.0, 9.0]);

        assert_eq!(instance.uv_origin, [0.25_f32, 0.5 + 0.2 * 3.0 / 12.0]);
        assert_eq!(instance.uv_size, [0.1_f32 * 8.0 / 12.0, 0.2 * 9.0 / 12.0]);
    }

    #[test]
    fn markers_entirely_outside_the_preview_region_are_dropped() {
        let clip = MmpbRegionRect::new(499, 379, 216, 166);
        let mut instances = Vec::new();

        push_entry_clipped(
            &mut instances,
            marker_entry(),
            [715, 400],
            MARKER_DEPTH,
            clip,
            crate::ui::shell::geom::RETAIL_SCALE,
        );
        push_entry_clipped(
            &mut instances,
            marker_entry(),
            [520, 367],
            MARKER_DEPTH,
            clip,
            crate::ui::shell::geom::RETAIL_SCALE,
        );

        assert!(instances.is_empty());
    }
}
