use super::gpu::GpuContext;
use super::scaled_copy::{ScaledSurface, create_depth_target};
use crate::ui::main_menu_dialogs::options::ZoomGeometry;

pub struct UpscalePass {

    surface: ScaledSurface,

    shrink: ScaledSurface,

    _composition_depth_texture: wgpu::Texture,
    composition_depth: wgpu::TextureView,
    geometry: ZoomGeometry,
}

impl UpscalePass {

    pub fn new(gpu: &GpuContext, geometry: ZoomGeometry) -> Self {
        let surface = ScaledSurface::new(
            &gpu.device,
            "Zoom",
            gpu.surface_format,
            (geometry.src_width, geometry.src_height),
            None,
        );
        let shrink =
            ScaledSurface::new(&gpu.device, "Zoom shrink", gpu.surface_format, (1, 1), None);
        let (_composition_depth_texture, composition_depth) =
            create_depth_target(&gpu.device, "Match composition", geometry.frame_size());
        let pass = Self {
            surface,
            shrink,
            _composition_depth_texture,
            composition_depth,
            geometry,
        };
        pass.place(gpu);
        pass
    }

    pub fn geometry(&self) -> ZoomGeometry {
        self.geometry
    }

    pub fn set_geometry(&mut self, gpu: &GpuContext, geometry: ZoomGeometry) {
        if geometry == self.geometry {
            return;
        }
        self.surface
            .resize(&gpu.device, (geometry.src_width, geometry.src_height));
        if geometry.frame_size() != self.geometry.frame_size() {
            (self._composition_depth_texture, self.composition_depth) =
                create_depth_target(&gpu.device, "Match composition", geometry.frame_size());
        }
        self.geometry = geometry;
        self.place(gpu);
    }

    pub fn color_texture(&self) -> &wgpu::Texture {
        self.surface.color_texture()
    }

    pub fn depth_view(&self) -> &wgpu::TextureView {
        &self.composition_depth
    }

    pub fn src_width(&self) -> u32 {
        self.geometry.src_width
    }

    pub fn src_height(&self) -> u32 {
        self.geometry.src_height
    }

    pub fn draw(&self, encoder: &mut wgpu::CommandEncoder, target_view: &wgpu::TextureView) {
        self.draw_from(encoder, target_view, None);
    }

    pub(crate) fn draw_texture(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::Texture,
        target_view: &wgpu::TextureView,
    ) {
        let bind_group = self.surface.bind_group_for(device, source);
        self.draw_from(encoder, target_view, Some(&bind_group));
    }

    pub(crate) fn present(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::Texture,
        destination: &wgpu::Texture,
    ) {
        let view = destination.create_view(&Default::default());
        drop(clear_pass(encoder, &view, "Zoom bars"));
        let (x, y) = self.geometry.origin;
        let width = source.width().min(destination.width().saturating_sub(x));
        let height = source.height().min(destination.height().saturating_sub(y));
        if width == 0 || height == 0 {
            return;
        }
        encoder.copy_texture_to_texture(
            source.as_image_copy(),
            wgpu::TexelCopyTextureInfo {
                origin: wgpu::Origin3d { x, y, z: 0 },
                ..destination.as_image_copy()
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
    }

    pub(crate) fn shrink(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::Texture,
        destination: &wgpu::Texture,
    ) {
        let bind_group = self.shrink.bind_group_for(device, source);
        let view = destination.create_view(&Default::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Zoom shrink"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let width = self.geometry.src_width.min(destination.width());
        let height = self.geometry.src_height.min(destination.height());
        self.shrink
            .draw(&mut pass, Some(&bind_group), [0, 0, width, height]);
    }

    fn draw_from(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target_view: &wgpu::TextureView,
        source: Option<&wgpu::BindGroup>,
    ) {

        let mut pass = clear_pass(encoder, target_view, "Zoom Pass");
        let (x, y) = self.geometry.origin;
        let (width, height) = self.geometry.frame_size();
        self.surface.draw(&mut pass, source, [x, y, width, height]);
    }

    fn place(&self, gpu: &GpuContext) {
        let geometry = self.geometry;
        self.surface.place(
            &gpu.queue,
            (geometry.origin.0 as f32, geometry.origin.1 as f32),
            geometry.scale(),
            geometry.is_sharp(),
        );

        self.shrink.place(
            &gpu.queue,
            (0.0, 0.0),
            1.0 / geometry.scale(),
            geometry.percent == 100,
        );
    }
}

fn clear_pass<'e>(
    encoder: &'e mut wgpu::CommandEncoder,
    view: &wgpu::TextureView,
    label: &'static str,
) -> wgpu::RenderPass<'e> {
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(label),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view,
            resolve_target: None,
            depth_slice: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: None,
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}
