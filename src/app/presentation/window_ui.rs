use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::render::batch::{BatchRenderer, BatchTexture, CameraUniform};
use crate::render::bit_font::TextRaster;
use crate::render::shell_text::{ScissorRect, TextRect};
use crate::ui::game_screen::GameScreen;

pub(crate) struct WindowUi {
    camera_buffer: wgpu::Buffer,
    camera: wgpu::BindGroup,

    drawn: Vec<WindowDraw>,
}

struct WindowDraw {
    texture: wgpu::BindGroup,
    buffer: wgpu::Buffer,
    count: u32,
    scissor: [u32; 4],
}

impl WindowUi {
    pub(crate) fn new(device: &wgpu::Device, batch: &BatchRenderer) -> Self {
        let (camera_buffer, camera) = batch.create_ui_camera(device);
        Self {
            camera_buffer,
            camera,
            drawn: Vec::new(),
        }
    }

    pub(crate) fn begin_frame(&mut self) {
        self.drawn.clear();
    }

    pub(crate) fn drew_text(&self) -> bool {
        !self.drawn.is_empty()
    }

    pub(crate) fn begin_pass<'a>(
        &'a self,
        renderer: &'a RendererState,
        encoder: &'a mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
    ) -> WindowPass<'a> {
        let gpu = &renderer.gpu;
        let window = (gpu.config.width, gpu.config.height);
        let camera = CameraUniform {
            screen_size: [window.0 as f32, window.1 as f32],
            camera_pos: [0.0; 2],
            zoom: 1.0,
            world_origin_y: 0.0,
            world_height: 1.0,
            _pad: 0.0,
            native_z_origin_y: 0.0,
            native_z_pan: 0.0,
        };
        gpu.queue
            .write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&camera));
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Window UI"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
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
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        WindowPass {
            pass,
            camera: &self.camera,
            batch: &renderer.batch_renderer,
            window,
            drawn: Vec::new(),
        }
    }

    pub(crate) fn keep(&mut self, draws: WindowDraws) {
        self.drawn.extend(draws.0);
    }

    pub(crate) fn draw_screenshot_text(
        &self,
        renderer: &RendererState,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
    ) {
        let view = target.create_view(&Default::default());
        let mut pass = self.begin_pass(renderer, encoder, &view);
        for draw in &self.drawn {
            pass.draw_group(&draw.texture, &draw.buffer, draw.count, draw.scissor);
        }
    }
}

pub(crate) struct WindowPass<'a> {
    pass: wgpu::RenderPass<'a>,
    camera: &'a wgpu::BindGroup,
    batch: &'a BatchRenderer,
    window: (u32, u32),

    drawn: Vec<WindowDraw>,
}

pub(crate) struct WindowDraws(Vec<WindowDraw>);

impl WindowPass<'_> {

    pub(crate) fn draw(
        &mut self,
        texture: &BatchTexture,
        buffer: &wgpu::Buffer,
        count: u32,
        scissor: ScissorRect,
    ) {
        let Some(scissor) = self.cut(scissor).filter(|_| count > 0) else {
            return;
        };
        self.draw_group(&texture.bind_group, buffer, count, scissor);
        self.drawn.push(WindowDraw {
            texture: texture.bind_group.clone(),
            buffer: buffer.clone(),
            count,
            scissor,
        });
    }

    pub(crate) fn draw_cursor(
        &mut self,
        texture: &BatchTexture,
        buffer: &wgpu::Buffer,
        count: u32,
        scissor: ScissorRect,
    ) {
        if let Some(scissor) = self.cut(scissor) {
            self.draw_group(&texture.bind_group, buffer, count, scissor);
        }
    }

    pub(crate) fn end(self) -> WindowDraws {
        WindowDraws(self.drawn)
    }

    fn cut(&self, rect: ScissorRect) -> Option<[u32; 4]> {
        let (width, height) = self.window;
        let rect = rect.within(width, height)?;
        Some([rect.x, rect.y, rect.w, rect.h])
    }

    fn draw_group(
        &mut self,
        texture: &wgpu::BindGroup,
        buffer: &wgpu::Buffer,
        count: u32,
        [x, y, w, h]: [u32; 4],
    ) {
        self.pass.set_scissor_rect(x, y, w, h);
        self.batch
            .draw_passthrough_group(&mut self.pass, texture, buffer, self.camera, 0..count);
    }
}

pub(crate) fn zoom_raster(
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
) -> Option<TextRaster> {
    let zoom = renderer.match_zoom_pass(screen)?.geometry();
    Some(TextRaster {
        scale: zoom.scale(),
        origin: [zoom.origin.0 as f32, zoom.origin.1 as f32],
        camera: [input.camera_x, input.camera_y],
    })
}

pub(crate) fn battlefield_raster(
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
) -> Option<TextRaster> {
    use crate::ui::pause_menu::InGameMenuState;
    if match_state.match_presentation.in_game_menu == InGameMenuState::Surrender {
        return None;
    }
    zoom_raster(renderer, screen, &match_state.input)
}

pub(crate) fn dialog_raster(
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
) -> Option<TextRaster> {
    zoom_raster(renderer, screen, input).map(|raster| TextRaster {
        camera: [0.0; 2],
        ..raster
    })
}

pub(crate) fn shell_raster(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    persistence: &PersistenceState,
    sidebar: bool,
) -> Option<TextRaster> {
    if *screen != crate::ui::game_screen::GameScreen::InGame {
        return None;
    }
    let ((left, top), scale) = if sidebar {
        let frame = crate::app::state::sidebar_frame(
            platform,
            persistence,
            renderer,
            screen,
            &presentation.sidebar_layout_spec,
        );
        (frame.layout_origin(), frame.scale())
    } else {
        ((0.0, 0.0), 1.0)
    };
    let (zoom, origin) = renderer
        .tactical_zoom(screen)
        .map_or((1.0, (0, 0)), |zoom| (zoom.scale(), zoom.origin));
    let raster = TextRaster {
        scale: scale * zoom,
        origin: [origin.0 as f32 + left * zoom, origin.1 as f32 + top * zoom],
        camera: [0.0; 2],
    };
    (raster != TextRaster::NATIVE).then_some(raster)
}

fn window_rect(raster: TextRaster, (x, y, width, height): (u32, u32, u32, u32)) -> ScissorRect {
    ScissorRect::of(
        TextRect {
            x: x as i32,
            y: y as i32,
            w: width,
            h: height,
        },
        raster,
    )
}

pub(crate) fn draw_battlefield(
    platform: &PlatformState,
    renderer: &mut RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
    encoder: &mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    software_cursor: Option<crate::app::presentation::ui_overlays::SoftwareCursorDraw>,
) {
    let Some(zoom) = zoom_raster(renderer, screen, &match_state.input) else {
        return;
    };
    let pool = &renderer.instance_pool;
    let white = match_state
        .match_presentation
        .selection_overlay
        .as_ref()
        .map(|overlay| overlay.white_texture());
    let atlas = renderer.bit_font.atlas();
    let frame = frame_rect(renderer, screen, &match_state.input);
    let layer = |pass: &mut WindowPass<'_>, texture: Option<&BatchTexture>, key, scissor| {
        if let (Some(texture), Some((buffer, count))) = (texture, pool.get(key)) {
            pass.draw(texture, buffer, count, scissor);
        }
    };
    let mut pass = renderer.window_ui.begin_pass(renderer, encoder, view);
    if battlefield_raster(renderer, screen, match_state).is_some() {
        use crate::app::presentation::sidebar_surface::{self, ColumnText};

        if let ColumnText::Window(_) =
            sidebar_surface::column_text(platform, renderer, screen, match_state, persistence)
        {
            let column = window_rect(
                zoom,
                crate::app::state::sidebar_frame(
                    platform,
                    persistence,
                    renderer,
                    screen,
                    &match_state.match_presentation.sidebar_layout_spec,
                )
                .column(),
            );
            for key in sidebar_surface::TEXT_LAYERS {
                layer(&mut pass, Some(atlas), key, column);
            }
        }

        let tactical = window_rect(
            zoom,
            crate::app::input::camera::tactical_viewport_px(
                platform,
                renderer,
                screen,
                &match_state.match_presentation,
                persistence,
            ),
        );
        layer(&mut pass, white, "super_timer_fill", tactical);
        layer(&mut pass, Some(atlas), "super_timer_text", tactical);
        for (texture, key) in [
            (Some(atlas), "outcome_text"),
            (white, "message_fill"),
            (Some(atlas), "message_text"),
            (white, "tooltip_fill"),
            (white, "tooltip_border"),
            (Some(atlas), "tooltip_text"),
            (white, "build_text_fill"),
            (Some(atlas), "build_text_text"),
        ] {
            layer(&mut pass, texture, key, frame);
        }
    }
    if let (Some(texture), Some((buffer, count))) = (
        software_cursor.and_then(|draw| {
            crate::app::presentation::ui_overlays::software_cursor_texture(
                &match_state.match_presentation,
                draw,
            )
        }),
        pool.get("software_cursor"),
    ) {
        pass.draw_cursor(texture, buffer, count, frame);
    }
    let draws = pass.end();
    renderer.window_ui.keep(draws);
}

pub(crate) fn frame_rect(
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
) -> ScissorRect {
    window_rect(
        dialog_raster(renderer, screen, input).unwrap_or(TextRaster::NATIVE),
        (
            0,
            0,
            renderer.render_width(screen),
            renderer.render_height(screen),
        ),
    )
}
