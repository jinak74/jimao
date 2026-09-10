use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::render::batch::{BatchRenderer, CameraUniform};
use crate::render::bit_font::TextRaster;
use crate::render::scaled_copy::ScaledSurface;
use crate::render::terrain_draw::{
    PackedCompositePiece, PackedSpriteKind, PackedSurface, TerrainDrawRenderer,
};
use crate::ui::game_screen::GameScreen;
use crate::ui::sidebar::SidebarFrame;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SidebarPart {

    Column,

    Bar,
}

pub(crate) struct SidebarSurface {
    column: PartSurface,
    bar: PartSurface,
    frame: SidebarFrame,
    packed: Option<PackedSurface>,
    column_camera: CameraUniform,

    text_camera_buffer: wgpu::Buffer,
    text_camera: wgpu::BindGroup,

    written_ui: Option<CameraUniform>,

    drawn: Option<(SidebarPicture, SidebarFrame, CameraUniform)>,
}

pub(crate) const SIDEBAR_STREAMS: [&str; 18] = [
    "sidebar_chrome",
    "sidebar_cameo",
    "sidebar_cameo_hover",
    "sidebar_unavailable",
    "sidebar_flash",
    "sidebar_queue_overlay",
    "sidebar_queue_text",
    "sidebar_label_overlay",
    "sidebar_label_text",
    "sidebar_gclock",
    "sidebar_cameo_overlay",
    "sidebar_text",
    "radar_anim",
    "minimap",
    "radar_content_boundary",
    "command_bar",
    "command_bar_text",
    "battle_hud_foreground",
];

pub(crate) const VIEWPORT_OUTLINE: &str = "viewport_rect";

#[derive(PartialEq)]
pub(crate) struct SidebarPicture {

    pub(crate) streams: Vec<u64>,

    pub(crate) textures: Vec<Option<wgpu::BindGroup>>,

    pub(crate) radar: [u64; 2],

    pub(crate) outline: u64,
    pub(crate) outline_on_minimap: bool,
    pub(crate) text_in_surface: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SidebarRedraw {

    Nothing,

    Minimap,
    Whole,
}

struct PartSurface {
    surface: ScaledSurface,
    camera_buffer: wgpu::Buffer,
    camera: wgpu::BindGroup,
}

impl SidebarSurface {

    pub(crate) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        format: wgpu::TextureFormat,
        batch: &BatchRenderer,
        frame: SidebarFrame,
    ) -> Self {
        let part = |label, size| {
            let (camera_buffer, camera) = batch.create_ui_camera(device);
            PartSurface {
                surface: ScaledSurface::new(
                    device,
                    label,
                    format,
                    size,
                    Some(wgpu::TextureFormat::Depth32Float),
                ),
                camera_buffer,
                camera,
            }
        };
        let (text_camera_buffer, text_camera) = batch.create_ui_camera(device);
        let surface = Self {
            column: part("Sidebar Surface", frame.surface_draw_size()),
            bar: part("Command Bar Surface", frame.bar_draw_size()),
            frame,
            packed: None,
            column_camera: sidebar_ui(batch.ui_camera_uniform()),
            text_camera_buffer,
            text_camera,
            written_ui: None,
            drawn: None,
        };
        surface.place(queue);
        surface
    }

    pub(crate) fn set_frame(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: SidebarFrame,
    ) {
        if frame == self.frame {
            return;
        }
        if frame.surface_draw_size() != self.frame.surface_draw_size() {
            self.packed = None;
        }
        self.column
            .surface
            .resize(device, frame.surface_draw_size());
        self.bar.surface.resize(device, frame.bar_draw_size());
        self.frame = frame;
        self.written_ui = None;
        self.place(queue);
    }

    pub(crate) fn redraw_for(&mut self, picture: SidebarPicture) -> SidebarRedraw {

        let camera = CameraUniform {
            camera_pos: [0.0; 2],
            ..self.column_camera
        };
        let inputs = (picture, self.frame, camera);
        let redraw = match self.drawn.as_mut() {
            Some(drawn) if *drawn == inputs => SidebarRedraw::Nothing,
            Some(drawn) => {
                drawn.0.radar[0] = inputs.0.radar[0];

                if drawn.0.outline_on_minimap && inputs.0.outline_on_minimap {
                    drawn.0.outline = inputs.0.outline;
                }
                if *drawn == inputs {
                    SidebarRedraw::Minimap
                } else {
                    SidebarRedraw::Whole
                }
            }
            None => SidebarRedraw::Whole,
        };
        self.drawn = Some(inputs);
        redraw
    }

    pub(crate) fn column_area(
        &self,
        quad: &crate::render::batch::SpriteInstance,
    ) -> Option<[u32; 4]> {
        let origin = self.column_camera.camera_pos;
        let scale = self.frame.draw_scale();
        let left = (quad.position[0] - origin[0]) * scale;
        let top = (quad.position[1] - origin[1]) * scale;
        let (width, height) = self.frame.surface_draw_size();

        let right = ((left + quad.size[0] * scale).ceil() as u32).min(width);
        let bottom = ((top + quad.size[1] * scale).ceil() as u32).min(height);
        let (left, top) = (
            (left.floor() as u32).min(width),
            (top.floor() as u32).min(height),
        );
        (right > left && bottom > top).then_some([left, top, right - left, bottom - top])
    }

    pub(crate) fn quads_within(
        &self,
        area: [u32; 4],
        quads: &[crate::render::batch::SpriteInstance],
    ) -> bool {
        quads.iter().all(|quad| {
            self.column_area(quad).is_some_and(|[x, y, width, height]| {
                x >= area[0]
                    && y >= area[1]
                    && x + width <= area[0] + area[2]
                    && y + height <= area[1] + area[3]
            })
        })
    }

    fn place(&self, queue: &wgpu::Queue) {
        let frame = self.frame;
        let (scale, sharp) = (frame.window_copy_scale(), frame.window_copy_is_sharp());
        let window = window_scale(frame);
        let at = |(x, y): (f32, f32)| (x * window, y * window);
        self.column
            .surface
            .place(queue, at(frame.side_origin()), scale, sharp);
        self.bar
            .surface
            .place(queue, at(frame.bar_origin()), scale, sharp);
    }

    pub(crate) fn write_cameras(&mut self, queue: &wgpu::Queue, ui: CameraUniform) {
        let ui = sidebar_ui(ui);
        if self.written_ui == Some(ui) {
            return;
        }
        self.written_ui = Some(ui);
        let frame = self.frame;
        for (part, size, corner) in [
            (
                &self.column,
                frame.surface_size(),
                [frame.layout_left(), 0.0],
            ),
            (
                &self.bar,
                frame.bar_surface_size(),
                [frame.bar_layout_left(), frame.strip_layout_top()],
            ),
        ] {
            let uniform = CameraUniform {
                screen_size: [size.0 as f32, size.1 as f32],
                camera_pos: [ui.camera_pos[0] + corner[0], ui.camera_pos[1] + corner[1]],
                ..ui
            };
            queue.write_buffer(&part.camera_buffer, 0, bytemuck::bytes_of(&uniform));
        }
        let (width, height) = frame.surface_size();
        self.column_camera = CameraUniform {
            screen_size: [width as f32, height as f32],
            camera_pos: [ui.camera_pos[0] + frame.layout_left(), ui.camera_pos[1]],
            ..ui
        };

        let (width, height) = frame.surface_draw_size();
        let text = CameraUniform {
            screen_size: [width as f32, height as f32],
            camera_pos: [0.0; 2],
            native_z_origin_y: self.column_camera.camera_pos[1]
                + self.column_camera.native_z_origin_y,
            ..self.column_camera
        };
        queue.write_buffer(&self.text_camera_buffer, 0, bytemuck::bytes_of(&text));
    }

    pub(crate) fn text_camera(&self) -> &wgpu::BindGroup {
        if self.frame.draw_scale() > 1.0 {
            &self.text_camera
        } else {
            &self.column.camera
        }
    }

    pub(crate) fn prepare_packed(&mut self, device: &wgpu::Device, renderer: &TerrainDrawRenderer) {
        self.packed.get_or_insert_with(|| {
            renderer.create_packed_surface(
                device,
                self.column.surface.color_texture(),
                self.column.surface.depth_view(),
                self.frame.draw_scale(),
            )
        });
    }

    pub(crate) fn draw_packed_layer(
        &self,
        renderer: &mut TerrainDrawRenderer,
        encoder: &mut wgpu::CommandEncoder,
        batch: &BatchRenderer,
        buffer: &wgpu::Buffer,
        instances: &[crate::render::batch::SpriteInstance],
        mask: &crate::render::batch::BatchTexture,
        kind: PackedSpriteKind,
    ) {
        let pieces: Vec<_> = instances
            .iter()
            .enumerate()
            .map(|(index, instance)| PackedCompositePiece {
                index: index as u32,
                instance,
                source: &mask.bind_group,
                material: batch.default_zshape_bind_group(),
                kind,
            })
            .collect();
        renderer.draw_packed_surface(
            encoder,
            self.column.surface.color_view(),
            self.column.surface.depth_view(),
            self.packed
                .as_ref()
                .expect("sidebar packed scratch prepared"),
            self.column_camera,
            &self.column.camera,
            buffer,
            &pieces,
        );
    }

    fn part(&self, part: SidebarPart) -> &PartSurface {
        match part {
            SidebarPart::Column => &self.column,
            SidebarPart::Bar => &self.bar,
        }
    }

    pub(crate) fn camera(&self, part: SidebarPart) -> &wgpu::BindGroup {
        &self.part(part).camera
    }

    pub(crate) fn begin_pass<'e>(
        &self,
        part: SidebarPart,
        encoder: &'e mut wgpu::CommandEncoder,
        clear: wgpu::Color,
    ) -> wgpu::RenderPass<'e> {
        self.begin_surface_pass(
            part,
            encoder,
            wgpu::LoadOp::Clear(clear),
            wgpu::LoadOp::Clear(crate::render::native_z::STORED_DEPTH_CLEAR),
        )
    }

    pub(crate) fn begin_load_pass<'e>(
        &self,
        part: SidebarPart,
        encoder: &'e mut wgpu::CommandEncoder,
    ) -> wgpu::RenderPass<'e> {
        self.begin_surface_pass(part, encoder, wgpu::LoadOp::Load, wgpu::LoadOp::Load)
    }

    pub(crate) fn begin_area_pass<'e>(
        &self,
        encoder: &'e mut wgpu::CommandEncoder,
        [x, y, width, height]: [u32; 4],
    ) -> wgpu::RenderPass<'e> {
        let mut pass = self.begin_surface_pass(
            SidebarPart::Column,
            encoder,
            wgpu::LoadOp::Load,
            wgpu::LoadOp::Clear(crate::render::native_z::STORED_DEPTH_CLEAR),
        );
        pass.set_scissor_rect(x, y, width, height);
        pass
    }

    fn begin_surface_pass<'e>(
        &self,
        part: SidebarPart,
        encoder: &'e mut wgpu::CommandEncoder,
        color: wgpu::LoadOp<wgpu::Color>,
        depth: wgpu::LoadOp<f32>,
    ) -> wgpu::RenderPass<'e> {
        let surface = &self.part(part).surface;
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Sidebar Surface Pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: surface.color_view(),
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: color,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: surface.depth_view(),
                depth_ops: Some(wgpu::Operations {
                    load: depth,

                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        })
    }

    pub(crate) fn composite(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        scale: f32,
        target: (u32, u32),
    ) {
        let rect = |rect| crate::app::renderer_state::scale_frame_rect(scale, target, rect);
        self.column
            .surface
            .draw(pass, None, rect(self.frame.column()));

        if self.frame.has_bar() {
            self.bar.surface.draw(pass, None, rect(self.frame.strip()));
        }
    }

    #[cfg(any(
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    pub(crate) fn composite_area(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        scale: f32,
        target: (u32, u32),
        area: (u32, u32, u32, u32),
    ) {
        let rect = crate::app::renderer_state::scale_frame_rect(scale, target, area);
        self.column.surface.draw(pass, None, rect);
    }

    #[cfg(any(
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    pub(crate) fn frame(&self) -> SidebarFrame {
        self.frame
    }
}

fn sidebar_ui(ui: CameraUniform) -> CameraUniform {
    CameraUniform { zoom: 1.0, ..ui }
}

fn window_scale(frame: SidebarFrame) -> f32 {
    frame.window_copy_scale() / frame.copy_scale()
}

pub(crate) const TEXT_LAYERS: [&str; 3] =
    ["sidebar_queue_text", "sidebar_label_text", "sidebar_text"];

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ColumnText {

    Surface(Option<TextRaster>),

    Frame(TextRaster),

    Window(TextRaster),
}

impl ColumnText {

    pub(crate) fn raster(self) -> Option<TextRaster> {
        match self {
            Self::Surface(raster) => raster,
            Self::Frame(raster) | Self::Window(raster) => Some(raster),
        }
    }
}

pub(crate) fn column_text(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> ColumnText {
    let input = &match_state.input;
    place_column_text(
        crate::app::state::sidebar_frame(
            platform,
            persistence,
            renderer,
            screen,
            &match_state.match_presentation.sidebar_layout_spec,
        ),
        [input.camera_x, input.camera_y],
        crate::app::presentation::window_ui::battlefield_raster(renderer, screen, match_state),
    )
}

fn place_column_text(
    frame: SidebarFrame,
    [camera_x, camera_y]: [f32; 2],
    window: Option<TextRaster>,
) -> ColumnText {
    let camera = [camera_x + frame.layout_left(), camera_y];
    if frame.draws_window_pixels() {
        let scale = frame.draw_scale();
        return ColumnText::Surface((scale > 1.0).then_some(TextRaster {
            scale,
            origin: [0.0; 2],
            camera,
        }));
    }
    match window {
        Some(window) => ColumnText::Window(TextRaster {
            scale: frame.scale() * window.scale,
            origin: [
                window.origin[0] + frame.frame_left() * window.scale,
                window.origin[1] + frame.frame_top() * window.scale,
            ],
            camera,
        }),
        None => ColumnText::Frame(TextRaster {
            scale: frame.scale(),
            origin: [camera_x + frame.frame_left(), camera_y + frame.frame_top()],
            camera,
        }),
    }
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;
    use crate::render::gpu::block_on;
    use std::time::Duration;
    use wgpu::util::DeviceExt;

    struct Gpu {
        device: wgpu::Device,
        queue: wgpu::Queue,
    }

    fn gpu() -> Gpu {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .expect("explicit sidebar surface GPU test requires adapter");
        let (device, queue) =
            block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();
        Gpu { device, queue }
    }

    fn extent((width, height): (u32, u32)) -> wgpu::Extent3d {
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        }
    }

    fn fill(
        gpu: &Gpu,
        surface: &SidebarSurface,
        part: SidebarPart,
        texel: impl Fn(u32, u32) -> [u8; 4],
    ) {
        let (width, height) = match part {
            SidebarPart::Column => surface.frame.surface_draw_size(),
            SidebarPart::Bar => surface.frame.bar_draw_size(),
        };
        let texels: Vec<u8> = (0..height)
            .flat_map(|y| (0..width).map(move |x| (x, y)))
            .flat_map(|(x, y)| texel(x, y))
            .collect();
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: surface.part(part).surface.color_texture(),
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &texels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            extent((width, height)),
        );
    }

    fn composite(
        gpu: &Gpu,
        surface: &SidebarSurface,
        format: wgpu::TextureFormat,
        frame_size: (u32, u32),
        draw: impl FnOnce(&mut wgpu::CommandEncoder),
    ) -> Vec<u8> {
        let scale = window_scale(surface.frame);
        let frame_size = (
            (frame_size.0 as f32 * scale).round() as u32,
            (frame_size.1 as f32 * scale).round() as u32,
        );
        let target = |format: wgpu::TextureFormat, usage: wgpu::TextureUsages| {
            gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: extent(frame_size),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
                view_formats: &[],
            })
        };
        let color = target(format, wgpu::TextureUsages::COPY_SRC);
        let depth = target(
            wgpu::TextureFormat::Depth32Float,
            wgpu::TextureUsages::empty(),
        );
        let color_view = color.create_view(&Default::default());
        let depth_view = depth.create_view(&Default::default());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        draw(&mut encoder);
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 9.0 / 255.0,
                            g: 9.0 / 255.0,
                            b: 9.0 / 255.0,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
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
            surface.composite(&mut pass, scale, frame_size);
        }
        let readback = crate::render::frame_readback::PendingTextureReadback::encode(
            &gpu.device,
            &mut encoder,
            &color,
            format,
            frame_size.0,
            frame_size.1,
        )
        .unwrap();
        let submission = gpu.queue.submit([encoder.finish()]);
        readback
            .finish(&gpu.device, submission, Duration::from_secs(20))
            .unwrap()
    }

    fn pixel(pixels: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * width + x) * 4) as usize;
        pixels[at..at + 4].try_into().unwrap()
    }

    fn frame_pixel(pixels: &[u8], width: u32, scale: f32, x: u32, y: u32) -> [u8; 4] {
        let scale = scale as u32;
        pixel(pixels, width * scale, x * scale, y * scale)
    }

    #[test]
    fn column_text_goes_where_its_pixels_are_shown() {
        let camera = [64.0, 32.0];

        let large = SidebarFrame::new(1920, 1080, 150).in_window(100, true);
        let ColumnText::Surface(Some(raster)) = place_column_text(large, camera, None) else {
            panic!("Large's 1:1 copy keeps its text in the surface");
        };
        assert_eq!(raster.scale, 1.5);
        let corner = [camera[0] + large.layout_left(), camera[1]];
        assert_eq!(raster.point(corner), [0.0, 0.0]);
        assert_eq!(raster.point([corner[0] + 10.0, 36.0]), [15.0, 6.0]);

        let window = TextRaster {
            scale: 1.5,
            origin: [10.0, 0.0],
            camera,
        };
        let normal = SidebarFrame::new(1280, 720, 100).in_window(150, false);
        let ColumnText::Window(raster) = place_column_text(normal, camera, Some(window)) else {
            panic!("a 150% zoom keeps the text in the surface");
        };
        let corner = [camera[0] + normal.layout_left(), camera[1] + 2.0];
        assert_eq!(raster.point(corner), [10.0 + 1112.0 * 1.5, 3.0]);

        let xl = SidebarFrame::new(1920, 1080, 200).in_window(100, false);
        let surface = TextRaster {
            scale: 2.0,
            origin: [0.0; 2],
            camera: [64.0 + 792.0, 32.0],
        };
        assert_eq!(
            place_column_text(xl, camera, None),
            ColumnText::Surface(Some(surface))
        );
        let native = SidebarFrame::native(800, 600);
        assert_eq!(
            place_column_text(native, camera, Some(window)),
            ColumnText::Surface(None)
        );
    }

    #[test]
    #[ignore = "requires a wgpu adapter; executes the production scaled copy"]
    fn normal_copies_every_byte_unchanged() {
        const SRGB: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;
        let gpu = gpu();
        let frame = SidebarFrame::native(400, 300);
        let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, SRGB);
        let surface = SidebarSurface::new(&gpu.device, &gpu.queue, SRGB, &batch, frame);

        let texel = |x: u32, y: u32| {
            let i = x + y * 168;
            [i as u8, (i * 7 + 3) as u8, (255 - i % 256) as u8, 255]
        };
        fill(&gpu, &surface, SidebarPart::Column, texel);
        fill(&gpu, &surface, SidebarPart::Bar, |x, y| texel(x % 168, y));
        let pixels = composite(&gpu, &surface, SRGB, (400, 300), |_| {});
        for y in 0..300 {
            for x in 0..168 {
                assert_eq!(pixel(&pixels, 400, 232 + x, y), texel(x, y), "({x}, {y})");
            }
        }
        for y in 0..32 {
            for x in 0..232 {
                assert_eq!(pixel(&pixels, 400, x, 268 + y), texel(x % 168, y));
            }
        }
    }

    #[test]
    #[ignore = "requires a wgpu adapter; executes the production sidebar copies"]
    fn zoomed_copy_shows_every_surface_pixel() {
        const SRGB: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;
        let gpu = gpu();
        let frame = SidebarFrame::native(400, 300).in_window(300, false);
        let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, SRGB);
        let surface = SidebarSurface::new(&gpu.device, &gpu.queue, SRGB, &batch, frame);

        let column = |x: u32, y: u32| [x as u8, (y * 7) as u8, (x + y) as u8 | 1, 255];
        let bar = |x: u32, y: u32| [(x / 3) as u8, (y * 5) as u8, (x + 2 * y) as u8 | 1, 255];
        fill(&gpu, &surface, SidebarPart::Column, column);
        fill(&gpu, &surface, SidebarPart::Bar, bar);
        let pixels = composite(&gpu, &surface, SRGB, (400, 300), |_| {});
        for y in 0..900 {
            for x in 0..504 {
                assert_eq!(pixel(&pixels, 1200, 696 + x, y), column(x, y), "({x}, {y})");
            }
        }
        for y in 0..96 {
            for x in 0..696 {
                assert_eq!(
                    pixel(&pixels, 1200, x, 804 + y),
                    bar(x, y),
                    "bar ({x}, {y})"
                );
            }
        }
    }

    #[test]
    #[ignore = "requires a wgpu adapter; executes the production sidebar packed drawing at Large"]
    fn a_large_packed_mask_covers_its_shown_cell() {
        use crate::app::presentation::sidebar_build::build_darken_instance;
        use crate::render::sidebar_chrome::SidebarDarkenMask;
        use crate::ui::sidebar::Rect;
        const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;
        let gpu = gpu();
        let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, FORMAT);
        let frame = SidebarFrame::new(400, 300, 150).in_window(100, false);
        assert_eq!(frame.surface_draw_size(), (252, 300));
        let mut renderer = TerrainDrawRenderer::new(&gpu.device, &gpu.queue, FORMAT, &batch);
        let mut surface = SidebarSurface::new(&gpu.device, &gpu.queue, FORMAT, &batch, frame);
        surface.write_cameras(&gpu.queue, batch.ui_camera_uniform());
        surface.prepare_packed(&gpu.device, &renderer);
        let indices = vec![3u8; 60 * 48];
        let mask = SidebarDarkenMask {
            texture: batch.create_texture_on_device(
                &gpu.device,
                &gpu.queue,
                &vec![255; 60 * 48 * 4],
                60,
                48,
                Some(&indices),
            ),
            frame_origin: [0.0; 2],
        };
        let slot = Rect {
            x: frame.layout_left() + 24.0,
            y: 100.0,
            w: 60.0,
            h: 48.0,
        };
        let instance = build_darken_instance(&mask, slot, [0.0; 2], 1).unwrap();
        let buffer = gpu
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::bytes_of(&instance),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let pixels = composite(&gpu, &surface, FORMAT, (400, 300), |encoder| {
            drop(surface.begin_pass(SidebarPart::Column, encoder, wgpu::Color::WHITE));
            surface.draw_packed_layer(
                &mut renderer,
                encoder,
                &batch,
                &buffer,
                &[instance],
                &mask.texture,
                PackedSpriteKind::IndexMask,
            );
        });

        let column_x = frame.column().0;
        let white = [255u8; 4];
        assert_ne!(
            pixel(&pixels, 400, column_x + 36 + 45, 150 + 36),
            white,
            "the cell's middle is masked"
        );
        for (x, y) in [
            (column_x + 35, 150 + 36),
            (column_x + 36 + 90, 150 + 36),
            (column_x + 36 + 45, 149),
            (column_x + 36 + 45, 150 + 72),
        ] {
            assert_eq!(pixel(&pixels, 400, x, y), white, "({x}, {y}) is outside");
        }
    }

    #[test]
    #[ignore = "requires a wgpu adapter; makes the production sidebar surface"]
    fn a_minimap_composition_change_redraws_only_its_quad() {
        const SRGB: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8UnormSrgb;
        let gpu = gpu();
        let batch = BatchRenderer::new_with_device(&gpu.device, &gpu.queue, SRGB);
        let frame = SidebarFrame::native(400, 300);
        let mut surface = SidebarSurface::new(&gpu.device, &gpu.queue, SRGB, &batch, frame);
        let picture = |stream, minimap, housing, outline, outline_on_minimap| SidebarPicture {
            streams: vec![stream],
            textures: Vec::new(),
            radar: [minimap, housing],
            outline,
            outline_on_minimap,
            text_in_surface: true,
        };
        surface.write_cameras(&gpu.queue, batch.ui_camera_uniform());
        for (stream, minimap, housing, outline, on_minimap, redraw) in [
            (1, 1, 1, 1, true, SidebarRedraw::Whole),
            (1, 1, 1, 1, true, SidebarRedraw::Nothing),
            (1, 2, 1, 1, true, SidebarRedraw::Minimap),
            (1, 2, 1, 2, true, SidebarRedraw::Minimap),
            (1, 2, 1, 3, false, SidebarRedraw::Whole),
            (1, 2, 1, 4, false, SidebarRedraw::Whole),
            (1, 2, 2, 4, false, SidebarRedraw::Whole),
            (2, 3, 2, 4, false, SidebarRedraw::Whole),
        ] {
            assert_eq!(
                surface.redraw_for(picture(stream, minimap, housing, outline, on_minimap)),
                redraw
            );
        }

        let scrolled = CameraUniform {
            camera_pos: [50.0, 25.0],
            ..batch.ui_camera_uniform()
        };
        surface.write_cameras(&gpu.queue, scrolled);
        assert_eq!(
            surface.redraw_for(picture(2, 3, 2, 4, false)),
            SidebarRedraw::Nothing
        );

        let origin = surface.column_camera.camera_pos;
        let quad = |x, y| crate::render::batch::SpriteInstance {
            position: [origin[0] + x, origin[1] + y],
            size: [140.0, 108.0],
            ..Default::default()
        };
        assert_eq!(
            surface.column_area(&quad(16.0, 49.0)),
            Some([16, 49, 140, 108])
        );
        assert_eq!(
            surface.column_area(&quad(16.0, 250.0)),
            Some([16, 250, 140, 50])
        );
        assert_eq!(surface.column_area(&quad(16.0, 300.0)), None);
        surface.set_frame(&gpu.device, &gpu.queue, frame.in_window(300, false));
        assert_eq!(
            surface.column_area(&quad(16.0, 49.0)),
            Some([48, 147, 420, 324])
        );
    }
}
