use std::collections::HashMap;

use wgpu::util::DeviceExt;

use crate::render::draw_state::DrawState;
use crate::render::gpu::GpuContext;
use crate::render::surface_line::SurfaceStroke;

pub(crate) const BATCH_SHADER: &str = include_str!("batch_shader.wgsl");

pub(crate) const ZDEPTH_SHADER: &str = include_str!("zdepth_shader.wgsl");

pub(crate) const ZSPRITE_SHADER: &str = include_str!("zsprite_shader.wgsl");

pub(crate) const SHADOW_COUNT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

pub(crate) const VOXEL_SPRITE_SHADER: &str = include_str!("sprite_voxel_shader.wgsl");

#[repr(C)]
#[derive(Debug, Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SpriteInstance {

    pub position: [f32; 2],

    pub size: [f32; 2],

    pub uv_origin: [f32; 2],

    pub uv_size: [f32; 2],

    pub depth: f32,

    pub tint: [f32; 3],

    pub alpha: f32,

    pub draw_state: DrawState,

    pub z_adjust: f32,

    pub z_gradient: u32,

    pub zshape_origin: [f32; 2],

    pub palette_light: crate::render::palette_light::PaletteLight,

    pub source_palette: u32,
}

const INSTANCE_ATTRIBUTE_COUNT: usize = 16;

macro_rules! instance_attribute {
    ($location:expr, $format:ident, $($field:tt)+) => {
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::$format,
            offset: std::mem::offset_of!(SpriteInstance, $($field)+) as u64,
            shader_location: $location,
        }
    };
}

pub(crate) const SPRITE_INSTANCE_ATTRIBUTES: [wgpu::VertexAttribute; INSTANCE_ATTRIBUTE_COUNT] = [
    instance_attribute!(0, Float32x2, position),
    instance_attribute!(1, Float32x2, size),
    instance_attribute!(2, Float32x2, uv_origin),
    instance_attribute!(3, Float32x2, uv_size),
    instance_attribute!(4, Float32, depth),
    instance_attribute!(5, Float32x3, tint),
    instance_attribute!(6, Float32, alpha),
    instance_attribute!(7, Uint32, draw_state.remap_row),
    instance_attribute!(8, Uint32, draw_state.fx_flags),
    instance_attribute!(9, Float32x4, draw_state.fx_params),
    instance_attribute!(10, Float32, draw_state.sinking_row),
    instance_attribute!(11, Float32, z_adjust),
    instance_attribute!(12, Uint32, z_gradient),
    instance_attribute!(13, Float32x2, zshape_origin),
    instance_attribute!(14, Uint32x4, palette_light),
    instance_attribute!(15, Uint32, source_palette),
];

const INSTANCE_STRIDE: u64 = std::mem::size_of::<SpriteInstance>() as u64;

pub(crate) const SURFACE_STROKE_SHADER: &str = include_str!("surface_strokes.wgsl");

const STROKE_PIECE_PIXELS: u32 = 64;

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct StrokePiece {
    stroke: SurfaceStroke,
    first: u32,
}

const STROKE_PIECE_ATTRIBUTES: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![
    0 => Sint32x2, 1 => Sint32x2, 2 => Uint32, 3 => Uint32, 4 => Uint32
];

pub(crate) fn stroke_pieces(strokes: &[SurfaceStroke], pieces: &mut Vec<StrokePiece>) {
    pieces.clear();
    for &stroke in strokes {
        let count = stroke.pixel_count();
        pieces.extend(
            (0..count)
                .step_by(STROKE_PIECE_PIXELS as usize)
                .map(|first| StrokePiece { stroke, first }),
        );
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct CameraUniform {

    pub screen_size: [f32; 2],

    pub camera_pos: [f32; 2],

    pub zoom: f32,

    pub world_origin_y: f32,

    pub world_height: f32,

    pub _pad: f32,

    pub native_z_origin_y: f32,

    pub native_z_pan: f32,
}

impl CameraUniform {

    pub fn view_top_row(&self) -> i32 {
        (self.camera_pos[1] + self.native_z_origin_y).round_ties_even() as i32
    }

    pub fn view_rows(&self, view_height: f32) -> [i32; 2] {
        let top = self.view_top_row();
        let height = if view_height > 0.0 {
            view_height
        } else {
            self.screen_size[1] / self.zoom
        };
        [top, top.saturating_add(height.round_ties_even() as i32)]
    }

    pub fn native_z_origin_row(&self) -> i32 {
        self.view_top_row().wrapping_sub(self.native_z_pan as i32)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DepthAxis {
    pub origin_y: f32,
    pub world_height: f32,
}

impl DepthAxis {
    pub const NONE: Self = Self {
        origin_y: 0.0,
        world_height: 1.0,
    };
}

pub fn create_r8_texture_view(
    gpu: &GpuContext,
    label: &str,
    bytes: &[u8],
    width: u32,
    height: u32,
) -> wgpu::TextureView {
    create_r8_texture_view_on_device(&gpu.device, &gpu.queue, label, bytes, width, height)
}

fn create_r8_texture_view_on_device(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    bytes: &[u8],
    width: u32,
    height: u32,
) -> wgpu::TextureView {
    create_unorm_texture_view_on_device(
        device,
        queue,
        label,
        bytes,
        width,
        height,
        wgpu::TextureFormat::R8Unorm,
    )
}

pub(crate) fn create_unorm_texture_view_on_device(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    bytes: &[u8],
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
) -> wgpu::TextureView {
    let texture: wgpu::Texture = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        bytes,
    );
    texture.create_view(&Default::default())
}

fn page_texture_on_device(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    rgba_data: &[u8],
    [width, height]: [u32; 2],
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some("Batch Texture"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        rgba_data,
    )
}

fn source_index_texture_on_device(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    bytes: &[u8],
    width: u32,
    height: u32,
) -> wgpu::TextureView {
    assert_eq!(bytes.len(), (width * height) as usize);
    device
        .create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("SHP source palette indices"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::R8Uint,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            bytes,
        )
        .create_view(&Default::default())
}

#[derive(Clone)]
pub struct BatchTexture {

    pub bind_group: wgpu::BindGroup,

    pub view: wgpu::TextureView,

    pub source_indices: wgpu::TextureView,

    pub width: u32,

    pub height: u32,
}

struct PooledBuffer {

    buffer: wgpu::Buffer,

    capacity: usize,

    contents: Vec<u8>,

    camera: [f32; 2],

    generation: u64,
}

fn followed_camera(
    old: &[u8],
    old_camera: [f32; 2],
    new: &[SpriteInstance],
    camera: [f32; 2],
) -> bool {
    old.len() == std::mem::size_of_val(new)
        && old
            .chunks_exact(std::mem::size_of::<SpriteInstance>())
            .zip(new)
            .all(|(old, new)| {
                let old: SpriteInstance = bytemuck::pod_read_unaligned(old);
                let moved = SpriteInstance {
                    position: [
                        old.position[0] - old_camera[0] + camera[0],
                        old.position[1] - old_camera[1] + camera[1],
                    ],
                    ..old
                };
                bytemuck::bytes_of(&moved) == bytemuck::bytes_of(new)
            })
}

pub struct InstanceBufferPool {

    buffers: HashMap<(&'static str, usize), PooledBuffer>,

    counts: HashMap<(&'static str, usize), u32>,

    belt: Option<wgpu::util::StagingBelt>,

    stroke_pieces: Vec<StrokePiece>,
}

const MIN_POOL_BYTES: usize = 64 * std::mem::size_of::<SpriteInstance>();

const UPLOAD_CHUNK_BYTES: u64 = 1 << 20;

enum UploadPath<'a> {

    Queue(&'a wgpu::Queue),

    Recorded(&'a mut wgpu::CommandEncoder),
}

pub(crate) struct RecordedUploads<'a> {
    pool: &'a mut InstanceBufferPool,
    device: &'a wgpu::Device,
    encoder: &'a mut wgpu::CommandEncoder,
}

impl RecordedUploads<'_> {
    pub(crate) fn upload(&mut self, key: &'static str, instances: &[SpriteInstance]) {
        self.upload_page(key, 0, instances);
    }

    pub(crate) fn upload_following(
        &mut self,
        key: &'static str,
        instances: &[SpriteInstance],
        camera: [f32; 2],
    ) {
        self.pool.upload_keyed(
            self.device,
            UploadPath::Recorded(self.encoder),
            (key, 0),
            instances,
            camera,
        );
    }

    pub(crate) fn upload_page(
        &mut self,
        key: &'static str,
        page: usize,
        instances: &[SpriteInstance],
    ) {
        self.pool.upload_keyed(
            self.device,
            UploadPath::Recorded(self.encoder),
            (key, page),
            instances,
            [0.0; 2],
        );
    }

    pub(crate) fn upload_strokes(&mut self, key: &'static str, strokes: &[SurfaceStroke]) {
        let mut pieces = std::mem::take(&mut self.pool.stroke_pieces);
        stroke_pieces(strokes, &mut pieces);
        self.pool.upload_records(
            self.device,
            UploadPath::Recorded(self.encoder),
            (key, 0),
            &pieces,
            [0.0; 2],
            |_, _| false,
        );
        self.pool.stroke_pieces = pieces;
    }
}

impl Drop for RecordedUploads<'_> {
    fn drop(&mut self) {
        if let Some(belt) = self.pool.belt.as_mut() {
            belt.finish_and_recall_on_submit(self.encoder);
        }
    }
}

impl Default for InstanceBufferPool {
    fn default() -> Self {
        Self::new()
    }
}

impl InstanceBufferPool {

    pub fn new() -> Self {
        Self {
            buffers: HashMap::new(),
            counts: HashMap::new(),
            belt: None,
            stroke_pieces: Vec::new(),
        }
    }

    pub(crate) fn record_uploads<'a>(
        &'a mut self,
        device: &'a wgpu::Device,
        encoder: &'a mut wgpu::CommandEncoder,
    ) -> RecordedUploads<'a> {
        RecordedUploads {
            pool: self,
            device,
            encoder,
        }
    }

    pub fn upload(&mut self, gpu: &GpuContext, key: &'static str, instances: &[SpriteInstance]) {
        self.upload_on_device(&gpu.device, &gpu.queue, key, instances);
    }

    pub fn upload_page(
        &mut self,
        gpu: &GpuContext,
        key: &'static str,
        page: usize,
        instances: &[SpriteInstance],
    ) {
        self.upload_keyed(
            &gpu.device,
            UploadPath::Queue(&gpu.queue),
            (key, page),
            instances,
            [0.0; 2],
        );
    }

    pub(crate) fn upload_on_device(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        key: &'static str,
        instances: &[SpriteInstance],
    ) {
        self.upload_keyed(
            device,
            UploadPath::Queue(queue),
            (key, 0),
            instances,
            [0.0; 2],
        );
    }

    fn upload_keyed(
        &mut self,
        device: &wgpu::Device,
        path: UploadPath<'_>,
        key: (&'static str, usize),
        instances: &[SpriteInstance],
        camera: [f32; 2],
    ) {
        self.upload_records(device, path, key, instances, camera, |old, old_camera| {
            followed_camera(old, old_camera, instances, camera)
        });
    }

    fn upload_records<T: bytemuck::Pod>(
        &mut self,
        device: &wgpu::Device,
        path: UploadPath<'_>,
        key: (&'static str, usize),
        records: &[T],
        camera: [f32; 2],
        followed: impl FnOnce(&[u8], [f32; 2]) -> bool,
    ) {
        let needed: usize = records.len();
        let previous_count = self.counts.insert(key, needed as u32);
        if needed == 0 {
            if let Some(entry) = self.buffers.get_mut(&key)
                && previous_count != Some(0)
            {
                entry.generation += 1;
            }
            return;
        }

        let byte_data: &[u8] = bytemuck::cast_slice(records);
        let entry: &mut PooledBuffer = self.buffers.entry(key).or_insert_with(|| {
            let cap: usize = byte_data.len().max(MIN_POOL_BYTES);
            PooledBuffer {
                buffer: Self::alloc_buffer(device, key.0, cap),
                capacity: cap,
                contents: Vec::new(),
                camera,
                generation: 0,
            }
        });
        let unchanged = entry.contents == byte_data;
        let same_picture = previous_count == Some(needed as u32)
            && if camera == entry.camera {
                unchanged
            } else {
                followed(&entry.contents, entry.camera)
            };
        if !same_picture {
            entry.generation += 1;
        }
        entry.camera = camera;
        if unchanged {
            return;
        }
        entry.contents.clear();
        entry.contents.extend_from_slice(byte_data);

        if byte_data.len() > entry.capacity {
            let new_cap: usize = (entry.capacity * 2).max(byte_data.len());
            entry.buffer = Self::alloc_buffer(device, key.0, new_cap);
            entry.capacity = new_cap;
        }

        match path {
            UploadPath::Queue(queue) => queue.write_buffer(&entry.buffer, 0, byte_data),
            UploadPath::Recorded(encoder) => {
                let belt = self.belt.get_or_insert_with(|| {
                    wgpu::util::StagingBelt::new(device.clone(), UPLOAD_CHUNK_BYTES)
                });
                let size = wgpu::BufferSize::new(byte_data.len() as u64).expect("instances");

                let alignment = wgpu::BufferSize::new(wgpu::COPY_BUFFER_ALIGNMENT).expect("4");
                let slice = belt.allocate(size, alignment);
                encoder.copy_buffer_to_buffer(
                    slice.buffer(),
                    slice.offset(),
                    &entry.buffer,
                    0,
                    size.get(),
                );
                if let Ok(mut view) = slice.get_mapped_range_mut() {
                    view.copy_from_slice(byte_data);
                }
            }
        }
    }

    pub(crate) fn generation(&self, key: &'static str) -> u64 {
        self.buffers
            .get(&(key, 0))
            .map_or(0, |entry| entry.generation)
    }

    pub fn get(&self, key: &'static str) -> Option<(&wgpu::Buffer, u32)> {
        self.get_page(key, 0)
    }

    pub fn get_page(&self, key: &'static str, page: usize) -> Option<(&wgpu::Buffer, u32)> {
        let count: u32 = *self.counts.get(&(key, page))?;
        if count == 0 {
            return None;
        }
        let entry: &PooledBuffer = self.buffers.get(&(key, page))?;
        Some((&entry.buffer, count))
    }

    fn alloc_buffer(device: &wgpu::Device, label: &str, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: capacity as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }
}

#[derive(Clone, Copy)]
struct UploadedCameras {
    world: CameraUniform,
    ui: CameraUniform,
}

pub struct BatchRenderer {

    overlay_pipeline: wgpu::RenderPipeline,

    zsprite_read_pipeline: wgpu::RenderPipeline,

    zsprite_write_pipeline: wgpu::RenderPipeline,

    zsprite_counted_pipelines: Option<[wgpu::RenderPipeline; 2]>,

    zshape_bind_group_layout: wgpu::BindGroupLayout,

    default_zshape_bind_group: wgpu::BindGroup,

    zshape_skips: wgpu::Texture,
    zshape_skips_view: wgpu::TextureView,

    zdepth_pipeline: wgpu::RenderPipeline,

    overlay_passthrough_pipeline: wgpu::RenderPipeline,

    frame_passthrough_pipeline: wgpu::RenderPipeline,

    smooth_chrome_pipeline: wgpu::RenderPipeline,
    surface_store_pipeline: wgpu::RenderPipeline,

    stroke_pipeline: wgpu::RenderPipeline,

    stroke_block_pipeline: wgpu::RenderPipeline,

    #[cfg(test)]
    depth_stamp_pipeline: wgpu::RenderPipeline,

    depth_test_pipeline: wgpu::RenderPipeline,

    texture_bind_group_layout: wgpu::BindGroupLayout,
    default_source_indices: wgpu::TextureView,

    default_source_house: wgpu::TextureView,
    default_source_ramps: wgpu::TextureView,

    picture_ramps: wgpu::Texture,
    picture_ramps_view: wgpu::TextureView,

    zdepth_texture_bind_group_layout: wgpu::BindGroupLayout,

    pub unit_atlas_bind_group_layout: wgpu::BindGroupLayout,

    pub voxel_palette_bind_group_layout: wgpu::BindGroupLayout,

    pub voxel_sprite_pipeline: wgpu::RenderPipeline,
    voxel_passthrough_pipeline: wgpu::RenderPipeline,

    camera_bind_group_layout: wgpu::BindGroupLayout,

    uploaded_camera: std::cell::Cell<UploadedCameras>,
    camera_buffer: wgpu::Buffer,

    camera_bind_group: wgpu::BindGroup,

    surface_camera_bind_group: wgpu::BindGroup,

    bound_shroud_view: Option<wgpu::TextureView>,

    ui_camera_buffer: wgpu::Buffer,

    ui_camera_bind_group: wgpu::BindGroup,

    neutral_a: (wgpu::TextureView, wgpu::Buffer),

    surface_format: wgpu::TextureFormat,
}

impl BatchRenderer {

    pub fn new(gpu: &GpuContext) -> Self {
        Self::new_with_device(&gpu.device, &gpu.queue, gpu.surface_format)
    }

    pub(crate) fn new_with_device(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        surface_format: wgpu::TextureFormat,
    ) -> Self {
        let shader: wgpu::ShaderModule =
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Batch Shader"),
                source: wgpu::ShaderSource::Wgsl(
                    crate::render::webgl::camera_source(
                        device,
                        crate::render::tactical_shader::sprite_source(BATCH_SHADER),
                    )
                    .into(),
                ),
            });

        let camera_bind_group_layout: wgpu::BindGroupLayout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Batch Camera BGL"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            });

        let texture_bind_group_layout: wgpu::BindGroupLayout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Batch Texture BGL"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 3,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Uint,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },

                    wgpu::BindGroupLayoutEntry {
                        binding: 4,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 5,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                ],
            });

        let default_source_indices = source_index_texture_on_device(device, queue, &[1], 1, 1);
        let default_source_house = page_texture_on_device(
            device,
            queue,
            &[0; 2],
            [1, 1],
            wgpu::TextureFormat::Rg8Unorm,
        )
        .create_view(&Default::default());
        let default_source_ramps = page_texture_on_device(
            device,
            queue,
            &[0; 4],
            [1, 1],
            wgpu::TextureFormat::Rgba8Unorm,
        )
        .create_view(&Default::default());
        let [ramps_width, ramps_height] = crate::render::picture_atlas::RAMP_STRIP;

        let picture_ramps = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("Picture house ramps"),
                size: wgpu::Extent3d {
                    width: ramps_width,
                    height: ramps_height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &vec![0; (ramps_width * ramps_height * 4) as usize],
        );
        let picture_ramps_view = picture_ramps.create_view(&Default::default());

        let camera_uniform: CameraUniform = CameraUniform {
            screen_size: [1024.0, 768.0],
            camera_pos: [0.0, 0.0],
            zoom: 1.0,
            world_origin_y: 0.0,
            world_height: 1.0,
            _pad: 0.0,

            native_z_origin_y: 0.0,
            native_z_pan: 0.0,
        };
        let camera_buffer: wgpu::Buffer =
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("Camera Uniform"),
                contents: &crate::render::webgl::uniform_bytes(
                    device,
                    bytemuck::cast_slice(&[camera_uniform]),
                ),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });

        let (neutral_a, neutral_a_uniform) =
            crate::render::shroud_buffer::neutral_gpu_source(device, queue);
        let surface_camera_bind_group = camera_group(
            device,
            &camera_bind_group_layout,
            &camera_buffer,
            &neutral_a,
            &neutral_a_uniform,
        );
        let camera_bind_group = surface_camera_bind_group.clone();

        let ui_camera_buffer: wgpu::Buffer =
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("UI Camera Uniform"),
                contents: &crate::render::webgl::uniform_bytes(
                    device,
                    bytemuck::cast_slice(&[camera_uniform]),
                ),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });
        let ui_camera_bind_group = camera_group(
            device,
            &camera_bind_group_layout,
            &ui_camera_buffer,
            &neutral_a,
            &neutral_a_uniform,
        );

        let instance_attrs = SPRITE_INSTANCE_ATTRIBUTES;

        let pipeline_layout: wgpu::PipelineLayout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Batch Pipeline Layout"),
                bind_group_layouts: &[
                    Some(&camera_bind_group_layout),
                    Some(&texture_bind_group_layout),
                ],
                immediate_size: 0,
            });

        let overlay_pipeline: wgpu::RenderPipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Batch Pipeline (Overlay Write)"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_depth"),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: INSTANCE_STRIDE,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &instance_attrs,
                    })],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: surface_format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            });

        let passthrough = |label, vertex, fragment| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vertex),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: INSTANCE_STRIDE,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &instance_attrs,
                    })],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: surface_format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::Always),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let overlay_passthrough_pipeline =
            passthrough("Batch Pipeline (Overlay Passthrough)", "vs_main", "fs_main");
        let frame_passthrough_pipeline =
            passthrough("Batch Pipeline (Frame Passthrough)", "vs_frame", "fs_main");
        let smooth_chrome_pipeline = passthrough(
            "Batch Pipeline (Smooth Chrome)",
            "vs_main",
            "fs_shell_smooth",
        );

        let surface_store_pipeline = passthrough(
            "Batch Pipeline (Surface Stores)",
            "vs_main",
            "fs_surface_store",
        );

        let stroke_block_pipeline =
            stroke_pipeline(device, &camera_bind_group_layout, surface_format, true);
        let stroke_pipeline =
            stroke_pipeline(device, &camera_bind_group_layout, surface_format, false);

        #[cfg(test)]
        let depth_stamp_pipeline: wgpu::RenderPipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Batch Pipeline (Depth Stamp)"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_depth"),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: INSTANCE_STRIDE,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &instance_attrs,
                    })],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: surface_format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),

                        write_mask: wgpu::ColorWrites::empty(),
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            });

        let depth_test_pipeline: wgpu::RenderPipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("Batch Pipeline (Depth Test)"),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_depth"),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: INSTANCE_STRIDE,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &instance_attrs,
                    })],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: surface_format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            });

        let zdepth_texture_bind_group_layout: wgpu::BindGroupLayout = device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("ZDepth Texture BGL"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: true },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                ],
            });

        let zdepth_shader: wgpu::ShaderModule =
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("ZDepth Shader"),
                source: wgpu::ShaderSource::Wgsl(
                    crate::render::webgl::camera_source(
                        device,
                        crate::render::tactical_shader::world_source(ZDEPTH_SHADER),
                    )
                    .into(),
                ),
            });
        let zdepth_pipeline_layout: wgpu::PipelineLayout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("ZDepth Pipeline Layout"),
                bind_group_layouts: &[
                    Some(&camera_bind_group_layout),
                    Some(&zdepth_texture_bind_group_layout),
                ],
                immediate_size: 0,
            });
        let zdepth_pipeline: wgpu::RenderPipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("ZDepth Pipeline (Terrain)"),
                layout: Some(&zdepth_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &zdepth_shader,
                    entry_point: Some("vs_main"),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: INSTANCE_STRIDE,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &instance_attrs,
                    })],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &zdepth_shader,
                    entry_point: Some("fs_main"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: surface_format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(true),

                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            });

        let zshape_bind_group_layout: wgpu::BindGroupLayout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("ZShape BGL"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Uint,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                ],
            });
        let zshape_skips: wgpu::Texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ZShape skip table"),
            size: wgpu::Extent3d {
                width: super::zshape_skips::SKIP_TABLE_ROWS,
                height: super::zshape_skips::SKIP_TABLE_SLOTS,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let zshape_skips_view: wgpu::TextureView = zshape_skips.create_view(&Default::default());
        let default_zshape_view: wgpu::TextureView = create_r8_texture_view_on_device(
            device,
            queue,
            "Default ZShape (neutral)",
            &[crate::render::native_z::ZSHAPE_TEXEL_BIAS as u8],
            1,
            1,
        );
        let default_zshape_bind_group: wgpu::BindGroup =
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Default ZShape BG"),
                layout: &zshape_bind_group_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&default_zshape_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&zshape_skips_view),
                    },
                ],
            });

        let zsprite_shader: wgpu::ShaderModule =
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("ZSprite Shader"),
                source: wgpu::ShaderSource::Wgsl(
                    crate::render::webgl::camera_source(
                        device,
                        crate::render::tactical_shader::sprite_source(ZSPRITE_SHADER),
                    )
                    .into(),
                ),
            });
        let zsprite_pipeline_layout: wgpu::PipelineLayout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("ZSprite Pipeline Layout"),
                bind_group_layouts: &[
                    Some(&camera_bind_group_layout),
                    Some(&texture_bind_group_layout),
                    Some(&zshape_bind_group_layout),
                ],
                immediate_size: 0,
            });
        let zsprite_color = wgpu::ColorTargetState {
            format: surface_format,
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::ALL,
        };
        let make_zsprite_pipeline =
            |label: &str,
             fragment: &str,
             targets: &[Option<wgpu::ColorTargetState>],
             depth_write_enabled: bool| {
                device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&zsprite_pipeline_layout),
                    vertex: wgpu::VertexState {
                        module: &zsprite_shader,
                        entry_point: Some("vs_main"),
                        buffers: &[Some(wgpu::VertexBufferLayout {
                            array_stride: INSTANCE_STRIDE,
                            step_mode: wgpu::VertexStepMode::Instance,
                            attributes: &instance_attrs,
                        })],
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &zsprite_shader,
                        entry_point: Some(fragment),
                        targets,
                        compilation_options: Default::default(),
                    }),
                    primitive: wgpu::PrimitiveState {
                        topology: wgpu::PrimitiveTopology::TriangleList,
                        ..Default::default()
                    },
                    depth_stencil: Some(wgpu::DepthStencilState {
                        format: wgpu::TextureFormat::Depth32Float,
                        depth_write_enabled: Some(depth_write_enabled),

                        depth_compare: Some(wgpu::CompareFunction::Less),
                        stencil: wgpu::StencilState::default(),
                        bias: wgpu::DepthBiasState::default(),
                    }),
                    multisample: wgpu::MultisampleState::default(),
                    multiview_mask: None,
                    cache: None,
                })
            };
        let plain_target = [Some(zsprite_color.clone())];
        let zsprite_read_pipeline: wgpu::RenderPipeline = make_zsprite_pipeline(
            "ZSprite Pipeline (read-only)",
            "fs_main",
            &plain_target,
            false,
        );
        let zsprite_write_pipeline: wgpu::RenderPipeline = make_zsprite_pipeline(
            "ZSprite Pipeline (read + write)",
            "fs_write",
            &plain_target,
            true,
        );
        let zsprite_counted_pipelines = (!crate::render::gpu::webgl_fallback(device)).then(|| {
            let targets = [
                Some(zsprite_color.clone()),
                Some(wgpu::ColorTargetState {
                    format: SHADOW_COUNT_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                }),
            ];
            [("fs_counted", false), ("fs_counted_write", true)].map(|(fragment, write)| {
                make_zsprite_pipeline("ZSprite Pipeline (counted)", fragment, &targets, write)
            })
        });

        let unit_atlas_page_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Uint,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let unit_atlas_bind_group_layout: wgpu::BindGroupLayout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("unit_atlas_bgl"),
                entries: &[unit_atlas_page_entry(0), unit_atlas_page_entry(1)],
            });

        let voxel_palette_bind_group_layout: wgpu::BindGroupLayout = device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("voxel_palette_bgl_for_pipeline"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::NonFiltering),
                        count: None,
                    },
                ],
            });

        let voxel_shader: wgpu::ShaderModule =
            device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Voxel Sprite Shader"),
                source: wgpu::ShaderSource::Wgsl(
                    crate::render::webgl::camera_source(
                        device,
                        crate::render::tactical_shader::world_source(VOXEL_SPRITE_SHADER),
                    )
                    .into(),
                ),
            });
        let voxel_sprite_pipeline_layout: wgpu::PipelineLayout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Voxel Sprite Pipeline Layout"),
                bind_group_layouts: &[
                    Some(&camera_bind_group_layout),
                    Some(&unit_atlas_bind_group_layout),
                    Some(&voxel_palette_bind_group_layout),
                ],
                immediate_size: 0,
            });
        let voxel_pipeline = |label, depth_compare| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&voxel_sprite_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &voxel_shader,
                    entry_point: Some("vs_main"),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: INSTANCE_STRIDE,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &instance_attrs,
                    })],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &voxel_shader,
                    entry_point: Some(match depth_compare {
                        wgpu::CompareFunction::Always => "fs_unread",
                        _ => "fs_main",
                    }),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: surface_format,
                        blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: wgpu::TextureFormat::Depth32Float,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(depth_compare),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };

        let voxel_sprite_pipeline =
            voxel_pipeline("Voxel Sprite Pipeline", wgpu::CompareFunction::Less);
        let voxel_passthrough_pipeline =
            voxel_pipeline("Voxel Color/A Only Pipeline", wgpu::CompareFunction::Always);

        Self {
            overlay_pipeline,
            zsprite_read_pipeline,
            zsprite_write_pipeline,
            zsprite_counted_pipelines,
            zshape_bind_group_layout,
            default_zshape_bind_group,
            zshape_skips,
            zshape_skips_view,
            zdepth_pipeline,
            overlay_passthrough_pipeline,
            frame_passthrough_pipeline,
            smooth_chrome_pipeline,
            surface_store_pipeline,
            stroke_pipeline,
            stroke_block_pipeline,
            #[cfg(test)]
            depth_stamp_pipeline,
            depth_test_pipeline,
            texture_bind_group_layout,
            default_source_indices,
            default_source_house,
            default_source_ramps,
            picture_ramps,
            picture_ramps_view,
            zdepth_texture_bind_group_layout,
            unit_atlas_bind_group_layout,
            voxel_palette_bind_group_layout,
            voxel_sprite_pipeline,
            voxel_passthrough_pipeline,
            camera_bind_group_layout,
            camera_buffer,
            uploaded_camera: std::cell::Cell::new(UploadedCameras {
                world: camera_uniform,
                ui: ui_camera(camera_uniform, 1.0),
            }),
            camera_bind_group,
            surface_camera_bind_group,
            bound_shroud_view: None,
            ui_camera_buffer,
            ui_camera_bind_group,
            neutral_a: (neutral_a, neutral_a_uniform),
            surface_format,
        }
    }

    pub(crate) const fn target_format(&self) -> wgpu::TextureFormat {
        self.surface_format
    }

    pub(crate) fn create_render_target_texture(
        &self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
    ) -> BatchTexture {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Batch Render Target"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.batch_texture(
            device,
            &texture,
            &self.default_source_indices,
            width,
            height,
        )
    }

    #[cfg(test)]
    pub(crate) fn create_unit_atlas_texture_on_device(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> BatchTexture {
        debug_assert_eq!(
            pixels.len(),
            (width * height) as usize,
            "pixel buffer size must equal width * height"
        );
        let texture = self.create_blank_unit_atlas_texture(device, width, height);
        crate::render::atlas_growth::write_texels(
            queue,
            texture.view.texture(),
            [0, 0],
            [width, height],
            1,
            pixels,
        );
        texture
    }

    pub(crate) fn create_blank_unit_atlas_texture(
        &self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
    ) -> BatchTexture {
        self.unit_atlas_texture(device, width, height, wgpu::TextureUsages::empty())
    }

    pub(crate) fn create_unit_page_texture(
        &self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
    ) -> BatchTexture {
        self.unit_atlas_texture(
            device,
            width,
            height,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        )
    }

    fn unit_atlas_texture(
        &self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
        usage: wgpu::TextureUsages,
    ) -> BatchTexture {
        let texture: wgpu::Texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("unit_atlas_r8uint"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Uint,
            usage: usage | wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });

        let view: wgpu::TextureView = texture.create_view(&Default::default());
        let bind_group = self.unit_atlas_bind_group(device, &view, &self.default_source_indices);

        BatchTexture {
            bind_group,
            view,
            source_indices: self.default_source_indices.clone(),
            width,
            height,
        }
    }

    fn unit_atlas_bind_group(
        &self,
        device: &wgpu::Device,
        view: &wgpu::TextureView,
        hd: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("unit_atlas_bg"),
            layout: &self.unit_atlas_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(hd),
                },
            ],
        })
    }

    pub(crate) fn bind_unit_atlas_hd(
        &self,
        device: &wgpu::Device,
        page: &mut BatchTexture,
        hd: &wgpu::TextureView,
    ) {
        page.bind_group = self.unit_atlas_bind_group(device, &page.view, hd);
    }

    pub fn create_texture(
        &self,
        gpu: &GpuContext,
        rgba_data: &[u8],
        width: u32,
        height: u32,
    ) -> BatchTexture {
        self.create_texture_with_indices(gpu, rgba_data, width, height, None)
    }

    pub fn create_texture_with_indices(
        &self,
        gpu: &GpuContext,
        rgba_data: &[u8],
        width: u32,
        height: u32,
        indices: Option<&[u8]>,
    ) -> BatchTexture {
        self.create_texture_on_device(&gpu.device, &gpu.queue, rgba_data, width, height, indices)
    }

    pub(crate) fn create_texture_on_device(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        rgba_data: &[u8],
        width: u32,
        height: u32,
        indices: Option<&[u8]>,
    ) -> BatchTexture {
        let source_indices = indices
            .map(|bytes| source_index_texture_on_device(device, queue, bytes, width, height));
        let source_indices = source_indices
            .as_ref()
            .unwrap_or(&self.default_source_indices);
        let texture = page_texture_on_device(
            device,
            queue,
            rgba_data,
            [width, height],
            wgpu::TextureFormat::Rgba8UnormSrgb,
        );
        self.batch_texture(device, &texture, source_indices, width, height)
    }

    pub(crate) fn create_render_target_page(
        &self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
    ) -> (BatchTexture, wgpu::Texture, wgpu::Texture) {
        let target = |label, format| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
        };
        let color = target("Model page colour", wgpu::TextureFormat::Rgba8UnormSrgb);
        let indices = target("Model page indices", wgpu::TextureFormat::R8Uint);
        let index_view = indices.create_view(&Default::default());
        let page = self.batch_texture(device, &color, &index_view, width, height);
        (page, color, indices)
    }

    pub(crate) fn create_encoded_texture_on_device(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        rgba_data: &[u8],
        width: u32,
        height: u32,
    ) -> BatchTexture {
        let texture = page_texture_on_device(
            device,
            queue,
            rgba_data,
            [width, height],
            wgpu::TextureFormat::Rgba8Unorm,
        );
        self.batch_texture(
            device,
            &texture,
            &self.default_source_indices,
            width,
            height,
        )
    }

    pub(crate) fn create_indexed_page(
        &self,
        device: &wgpu::Device,
        width: u32,
        height: u32,
        palette: &wgpu::TextureView,
    ) -> (BatchTexture, wgpu::Texture) {
        let indices = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("SHP atlas palette indices"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = indices.create_view(&Default::default());
        let bind_group = self.source_bind_group(device, palette, &view);
        (
            BatchTexture {
                bind_group,
                source_indices: view.clone(),
                view,
                width,
                height,
            },
            indices,
        )
    }

    pub(crate) fn rebind_indexed_palette(
        &self,
        device: &wgpu::Device,
        page: &mut BatchTexture,
        palette: &wgpu::TextureView,
    ) {
        page.bind_group = self.source_bind_group(device, palette, &page.view);
    }

    fn batch_texture(
        &self,
        device: &wgpu::Device,
        texture: &wgpu::Texture,
        source_indices: &wgpu::TextureView,
        width: u32,
        height: u32,
    ) -> BatchTexture {
        let view: wgpu::TextureView = texture.create_view(&Default::default());
        let bind_group = self.source_bind_group(device, &view, source_indices);
        BatchTexture {
            bind_group,
            view,
            source_indices: source_indices.clone(),
            width,
            height,
        }
    }

    fn source_bind_group(
        &self,
        device: &wgpu::Device,
        color: &wgpu::TextureView,
        source_indices: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        let sampler: wgpu::Sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Batch Sampler (Nearest)"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Batch Texture BG"),
            layout: &self.texture_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(color),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(source_indices),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&self.default_source_house),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&self.default_source_ramps),
                },
            ],
        })
    }

    pub(crate) fn create_picture_hd_binding(
        &self,
        device: &wgpu::Device,
        color: &wgpu::TextureView,
        indices: &wgpu::TextureView,
        house: Option<&wgpu::TextureView>,
    ) -> wgpu::BindGroup {
        self.hd_binding(
            device,
            "Picture HD binding",
            color,
            indices,
            house.unwrap_or(&self.default_source_house),
            &self.picture_ramps_view,
        )
    }

    pub(crate) fn write_picture_ramps(&self, queue: &wgpu::Queue, strip: &[u8]) {
        let [width, height] = crate::render::picture_atlas::RAMP_STRIP;
        queue.write_texture(
            self.picture_ramps.as_image_copy(),
            strip,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
    }

    pub(crate) fn create_shp_hd_binding(
        &self,
        device: &wgpu::Device,
        palette_rows: &wgpu::TextureView,
        indices: &wgpu::TextureView,
        twin: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        self.hd_binding(
            device,
            "SHP HD binding",
            palette_rows,
            indices,
            twin,
            &self.default_source_ramps,
        )
    }

    fn hd_binding(
        &self,
        device: &wgpu::Device,
        label: &str,
        color: &wgpu::TextureView,
        indices: &wgpu::TextureView,
        house: &wgpu::TextureView,
        ramps: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        let sampler = hd_sampler(device);
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout: &self.texture_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(color),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(indices),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(house),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(ramps),
                },
            ],
        })
    }

    pub(crate) fn bind_shroud(
        &mut self,
        device: &wgpu::Device,
        source: Option<&crate::render::shroud_buffer::ShroudBuffer>,
    ) {
        let source = source.map(|source| source.gpu_source());
        if self.bound_shroud_view.as_ref() == source.map(|(view, _)| view) {
            return;
        }
        self.camera_bind_group = if let Some((view, uniform)) = source {
            camera_group(
                device,
                &self.camera_bind_group_layout,
                &self.camera_buffer,
                view,
                uniform,
            )
        } else {
            self.surface_camera_bind_group.clone()
        };
        self.bound_shroud_view = source.map(|(view, _)| view.clone());
    }

    pub fn update_camera(
        &self,
        gpu: &GpuContext,
        screen_width: f32,
        screen_height: f32,
        camera_x: f32,
        camera_y: f32,
        zoom: f32,
        depth_axis: DepthAxis,
    ) {
        self.update_camera_on_queue(
            &gpu.queue,
            screen_width,
            screen_height,
            camera_x,
            camera_y,
            zoom,
            depth_axis,
        );
    }

    pub(crate) fn update_camera_on_queue(
        &self,
        queue: &wgpu::Queue,
        screen_width: f32,
        screen_height: f32,
        camera_x: f32,
        camera_y: f32,
        zoom: f32,
        depth_axis: DepthAxis,
    ) {
        self.update_cameras(
            queue,
            [screen_width, screen_height],
            [camera_x, camera_y],
            zoom,
            1.0,
            depth_axis,
        );
    }

    pub(crate) fn update_match_camera(
        &self,
        queue: &wgpu::Queue,
        screen: [f32; 2],
        camera: [f32; 2],
        zoom: f32,
        frame_scale: f32,
        depth_axis: DepthAxis,
    ) {
        self.update_cameras(queue, screen, camera, zoom, frame_scale, depth_axis);
    }

    fn update_cameras(
        &self,
        queue: &wgpu::Queue,
        [screen_width, screen_height]: [f32; 2],
        [camera_x, camera_y]: [f32; 2],
        zoom: f32,
        ui_zoom: f32,
        depth_axis: DepthAxis,
    ) {

        let cam = [camera_x.round(), camera_y.round()];

        static DEBUG_DEPTH_VIEW: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
        let debug_depth_view = *DEBUG_DEPTH_VIEW.get_or_init(|| {
            if std::env::var_os("RA2_DEBUG_DEPTH_VIEW").is_some() {
                1.0
            } else {
                0.0
            }
        });
        let uniform: CameraUniform = CameraUniform {
            screen_size: [screen_width, screen_height],
            camera_pos: cam,
            zoom,
            world_origin_y: depth_axis.origin_y,
            world_height: depth_axis.world_height.max(1.0),
            _pad: debug_depth_view,

            native_z_origin_y: 0.0,
            native_z_pan: 0.0,
        };
        self.write_cameras(queue, uniform, ui_zoom);
    }

    pub(crate) fn update_native_z_origin(&self, queue: &wgpu::Queue, origin_y: f32, pan: i32) {
        let mut uploaded = self.uploaded_camera.get();
        let fields = [origin_y, pan as f32];

        if [uploaded.world, uploaded.ui].iter().all(|camera| {
            bytemuck::bytes_of(&[camera.native_z_origin_y, camera.native_z_pan])
                == bytemuck::bytes_of(&fields)
        }) {
            return;
        }
        for camera in [&mut uploaded.world, &mut uploaded.ui] {
            [camera.native_z_origin_y, camera.native_z_pan] = fields;
        }
        self.uploaded_camera.set(uploaded);
        let offset = std::mem::offset_of!(CameraUniform, native_z_origin_y) as u64;
        queue.write_buffer(&self.camera_buffer, offset, bytemuck::bytes_of(&fields));
        queue.write_buffer(&self.ui_camera_buffer, offset, bytemuck::bytes_of(&fields));
    }

    pub(crate) fn camera_uniform(&self) -> CameraUniform {
        self.uploaded_camera.get().world
    }

    pub(crate) fn ui_camera_uniform(&self) -> CameraUniform {
        self.uploaded_camera.get().ui
    }

    pub(crate) fn create_ui_camera(
        &self,
        device: &wgpu::Device,
    ) -> (wgpu::Buffer, wgpu::BindGroup) {
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Surface UI Camera Uniform"),
            contents: &crate::render::webgl::uniform_bytes(
                device,
                bytemuck::bytes_of(&self.ui_camera_uniform()),
            ),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let group = camera_group(
            device,
            &self.camera_bind_group_layout,
            &buffer,
            &self.neutral_a.0,
            &self.neutral_a.1,
        );
        (buffer, group)
    }

    pub(crate) fn create_frame_world_cameras(
        &self,
        device: &wgpu::Device,
        zoom: f32,
        shroud: Option<&crate::render::shroud_buffer::ShroudBuffer>,
    ) -> [wgpu::BindGroup; 2] {
        let uniform = CameraUniform {
            zoom,
            ..self.ui_camera_uniform()
        };
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Frame world projection"),
            contents: &crate::render::webgl::uniform_bytes(device, bytemuck::bytes_of(&uniform)),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let neutral = camera_group(
            device,
            &self.camera_bind_group_layout,
            &buffer,
            &self.neutral_a.0,
            &self.neutral_a.1,
        );
        let world = if let Some(shroud) = shroud {
            let (view, source) = shroud.gpu_source();
            camera_group(
                device,
                &self.camera_bind_group_layout,
                &buffer,
                view,
                source,
            )
        } else {
            neutral.clone()
        };
        [world, neutral]
    }

    #[cfg(test)]
    pub(crate) fn write_camera(&self, queue: &wgpu::Queue, uniform: CameraUniform) {
        self.write_cameras(queue, uniform, 1.0);
    }

    fn write_cameras(&self, queue: &wgpu::Queue, uniform: CameraUniform, ui_zoom: f32) {
        let mut uploaded = self.uploaded_camera.get();
        let ui = ui_camera(uniform, ui_zoom);

        for (buffer, held, camera) in [
            (&self.camera_buffer, &mut uploaded.world, uniform),
            (&self.ui_camera_buffer, &mut uploaded.ui, ui),
        ] {
            if bytemuck::bytes_of(held) != bytemuck::bytes_of(&camera) {
                queue.write_buffer(buffer, 0, bytemuck::bytes_of(&camera));
                *held = camera;
            }
        }
        self.uploaded_camera.set(uploaded);
    }

    pub fn create_instance_buffer(
        &self,
        gpu: &GpuContext,
        instances: &[SpriteInstance],
    ) -> Option<(wgpu::Buffer, u32)> {
        if instances.is_empty() {
            return None;
        }
        let buffer: wgpu::Buffer =
            gpu.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("External Batch Instances"),
                    contents: bytemuck::cast_slice(instances),
                    usage: wgpu::BufferUsages::VERTEX,
                });
        Some((buffer, instances.len() as u32))
    }

    pub fn draw_voxel_sprites_range<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        atlas: &'a BatchTexture,
        palette_bind_group: &'a wgpu::BindGroup,
        buffer: &'a wgpu::Buffer,
        start: u32,
        count: u32,
        render_z: crate::render::tactical_draw_plan::RenderZPolicy,
    ) {
        if count == 0 {
            return;
        }
        let pipeline = if render_z == crate::render::tactical_draw_plan::RenderZPolicy::None {
            &self.voxel_passthrough_pipeline
        } else {
            &self.voxel_sprite_pipeline
        };
        render_pass.set_pipeline(pipeline);
        render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
        render_pass.set_bind_group(1, &atlas.bind_group, &[]);
        render_pass.set_bind_group(2, palette_bind_group, &[]);
        render_pass.set_vertex_buffer(0, buffer.slice(..));
        render_pass.draw(0..6, start..start + count);
    }

    pub fn camera_bind_group(&self) -> &wgpu::BindGroup {
        &self.camera_bind_group
    }

    pub(crate) fn surface_camera_bind_group(&self) -> &wgpu::BindGroup {
        &self.surface_camera_bind_group
    }

    pub(crate) fn texture_bind_group_layout(&self) -> &wgpu::BindGroupLayout {
        &self.texture_bind_group_layout
    }

    pub(crate) fn zshape_bind_group_layout(&self) -> &wgpu::BindGroupLayout {
        &self.zshape_bind_group_layout
    }

    pub fn camera_bind_group_layout(&self) -> &wgpu::BindGroupLayout {
        &self.camera_bind_group_layout
    }

    pub fn ui_camera_bind_group(&self) -> &wgpu::BindGroup {
        &self.ui_camera_bind_group
    }

    pub fn overlay_pipeline(&self) -> &wgpu::RenderPipeline {
        &self.overlay_pipeline
    }

    pub fn create_updatable_texture(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        rgba_data: &[u8],
        width: u32,
        height: u32,
        filter: wgpu::FilterMode,
    ) -> (wgpu::Texture, BatchTexture) {
        let texture: wgpu::Texture = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("Updatable Batch Texture"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            rgba_data,
        );

        let view: wgpu::TextureView = texture.create_view(&Default::default());
        let sampler: wgpu::Sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Updatable Batch Sampler"),
            mag_filter: filter,
            min_filter: filter,
            ..Default::default()
        });

        let bind_group: wgpu::BindGroup = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Updatable Batch Texture BG"),
            layout: &self.texture_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&self.default_source_indices),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&self.default_source_house),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&self.default_source_ramps),
                },
            ],
        });

        let batch_tex = BatchTexture {
            bind_group,
            view,
            source_indices: self.default_source_indices.clone(),
            width,
            height,
        };
        (texture, batch_tex)
    }

    pub fn draw_with_buffer_no_depth<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        texture: &'a BatchTexture,
        buffer: &'a wgpu::Buffer,
        count: u32,
    ) {
        if count == 0 {
            return;
        }
        render_pass.set_pipeline(&self.overlay_pipeline);
        render_pass.set_bind_group(0, &self.surface_camera_bind_group, &[]);
        render_pass.set_bind_group(1, &texture.bind_group, &[]);
        render_pass.set_vertex_buffer(0, buffer.slice(..));
        render_pass.draw(0..6, 0..count);
    }

    pub(crate) fn create_zdepth_bind_group_on_device(
        &self,
        device: &wgpu::Device,
        color_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        let sampler: wgpu::Sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ZDepth Sampler (Nearest)"),
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            ..Default::default()
        });
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ZDepth Bind Group"),
            layout: &self.zdepth_texture_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(color_view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(depth_view),
                },
            ],
        })
    }

    pub(crate) fn create_zdepth_hd_bind_group(
        &self,
        device: &wgpu::Device,
        twin: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        let sampler = hd_sampler(device);
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ZDepth HD Bind Group"),
            layout: &self.zdepth_texture_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(twin),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(depth_view),
                },
            ],
        })
    }

    pub fn draw_with_buffer_zdepth<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        bind_group: &'a wgpu::BindGroup,
        buffer: &'a wgpu::Buffer,
        count: u32,
    ) {
        self.draw_zdepth_range(render_pass, bind_group, buffer, 0..count);
    }

    pub fn draw_zdepth_range<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        bind_group: &'a wgpu::BindGroup,
        buffer: &'a wgpu::Buffer,
        range: std::ops::Range<u32>,
    ) {
        if range.is_empty() {
            return;
        }
        render_pass.set_pipeline(&self.zdepth_pipeline);
        render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
        render_pass.set_bind_group(1, bind_group, &[]);
        render_pass.set_vertex_buffer(0, buffer.slice(..));
        render_pass.draw(0..6, range);
    }

    pub fn draw_with_buffer_passthrough<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        texture: &'a BatchTexture,
        buffer: &'a wgpu::Buffer,
        count: u32,
    ) {
        self.draw_with_buffer_passthrough_range(render_pass, texture, buffer, 0, count);
    }

    pub(crate) fn draw_chrome<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        texture: &'a BatchTexture,
        buffer: &'a wgpu::Buffer,
        count: u32,
        smooth: bool,
    ) {
        if !smooth {
            self.draw_with_buffer_passthrough(render_pass, texture, buffer, count);
            return;
        }
        if count == 0 {
            return;
        }
        render_pass.set_pipeline(&self.smooth_chrome_pipeline);
        render_pass.set_bind_group(0, &self.surface_camera_bind_group, &[]);
        render_pass.set_bind_group(1, &texture.bind_group, &[]);
        render_pass.set_vertex_buffer(0, buffer.slice(..));
        render_pass.draw(0..6, 0..count);
    }

    pub(crate) fn draw_with_buffer_passthrough_range<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        texture: &'a BatchTexture,
        buffer: &'a wgpu::Buffer,
        start: u32,
        count: u32,
    ) {
        self.draw_passthrough_range_bound(
            render_pass,
            texture,
            buffer,
            &self.surface_camera_bind_group,
            start,
            count,
        );
    }

    pub(crate) fn draw_surface_stores<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        texture: &'a BatchTexture,
        buffer: &'a wgpu::Buffer,
        count: u32,
    ) {
        if count == 0 {
            return;
        }
        render_pass.set_pipeline(&self.surface_store_pipeline);
        render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
        render_pass.set_bind_group(1, &texture.bind_group, &[]);
        render_pass.set_vertex_buffer(0, buffer.slice(..));
        render_pass.draw(0..6, 0..count);
    }

    pub(crate) fn draw_surface_strokes<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        buffer: &'a wgpu::Buffer,
        pieces: u32,
    ) {
        if pieces == 0 {
            return;
        }
        render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
        render_pass.set_vertex_buffer(0, buffer.slice(..));

        if self.camera_uniform().zoom == 1.0 {
            render_pass.set_pipeline(&self.stroke_pipeline);
            render_pass.draw(0..STROKE_PIECE_PIXELS, 0..pieces);
        } else {
            render_pass.set_pipeline(&self.stroke_block_pipeline);
            render_pass.draw(0..STROKE_PIECE_PIXELS * 6, 0..pieces);
        }
    }

    pub fn draw_with_buffer_ui_passthrough<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        texture: &'a BatchTexture,
        buffer: &'a wgpu::Buffer,
        count: u32,
    ) {
        if count == 0 {
            return;
        }
        render_pass.set_pipeline(&self.overlay_passthrough_pipeline);
        render_pass.set_bind_group(0, &self.ui_camera_bind_group, &[]);
        render_pass.set_bind_group(1, &texture.bind_group, &[]);
        render_pass.set_vertex_buffer(0, buffer.slice(..));
        render_pass.draw(0..6, 0..count);
    }

    #[cfg(test)]
    pub fn draw_with_buffer_depth_stamp<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        texture: &'a BatchTexture,
        buffer: &'a wgpu::Buffer,
        count: u32,
    ) {
        if count == 0 {
            return;
        }
        render_pass.set_pipeline(&self.depth_stamp_pipeline);
        render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
        render_pass.set_bind_group(1, &texture.bind_group, &[]);
        render_pass.set_vertex_buffer(0, buffer.slice(..));
        render_pass.draw(0..6, 0..count);
    }

    pub fn draw_with_buffer_depth_test<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        texture: &'a BatchTexture,
        buffer: &'a wgpu::Buffer,
        count: u32,
    ) {
        if count == 0 {
            return;
        }
        render_pass.set_pipeline(&self.depth_test_pipeline);
        render_pass.set_bind_group(0, &self.surface_camera_bind_group, &[]);
        render_pass.set_bind_group(1, &texture.bind_group, &[]);
        render_pass.set_vertex_buffer(0, buffer.slice(..));
        render_pass.draw(0..6, 0..count);
    }

    pub fn create_zshape_bind_group(
        &self,
        gpu: &GpuContext,
        view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        self.create_zshape_bind_group_on_device(&gpu.device, view)
    }

    pub(crate) fn create_zshape_bind_group_on_device(
        &self,
        device: &wgpu::Device,
        view: &wgpu::TextureView,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ZShape BG"),
            layout: &self.zshape_bind_group_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&self.zshape_skips_view),
                },
            ],
        })
    }

    pub(crate) fn write_zshape_skips(&self, queue: &wgpu::Queue, rows: &[u8]) {
        let per_slot = super::zshape_skips::SKIP_TABLE_ROWS;
        let slots = (rows.len() / per_slot as usize) as u32;
        if slots == 0 {
            return;
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.zshape_skips,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &rows[..(slots * per_slot) as usize],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(per_slot),
                rows_per_image: Some(slots),
            },
            wgpu::Extent3d {
                width: per_slot,
                height: slots,
                depth_or_array_layers: 1,
            },
        );
    }

    pub fn default_zshape_bind_group(&self) -> &wgpu::BindGroup {
        &self.default_zshape_bind_group
    }

    pub fn draw_zsprite_range<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        texture: &'a BatchTexture,
        zshape: &'a wgpu::BindGroup,
        buffer: &'a wgpu::Buffer,
        start: u32,
        count: u32,
        write: bool,
    ) {
        let pipeline = if write {
            &self.zsprite_write_pipeline
        } else {
            &self.zsprite_read_pipeline
        };
        self.draw_zsprites(render_pass, pipeline, texture, zshape, buffer, start, count);
    }

    pub(crate) fn draw_zsprite_counted_range(
        &self,
        render_pass: &mut wgpu::RenderPass<'_>,
        texture: &BatchTexture,
        zshape: &wgpu::BindGroup,
        buffer: &wgpu::Buffer,
        start: u32,
        count: u32,
        write: bool,
    ) {
        let pipelines = self
            .zsprite_counted_pipelines
            .as_ref()
            .expect("depth-tested intervals have counted pipelines");
        let pipeline = &pipelines[usize::from(write)];
        self.draw_zsprites(render_pass, pipeline, texture, zshape, buffer, start, count);
    }

    fn draw_zsprites(
        &self,
        render_pass: &mut wgpu::RenderPass<'_>,
        pipeline: &wgpu::RenderPipeline,
        texture: &BatchTexture,
        zshape: &wgpu::BindGroup,
        buffer: &wgpu::Buffer,
        start: u32,
        count: u32,
    ) {
        if count == 0 {
            return;
        }
        render_pass.set_pipeline(pipeline);
        render_pass.set_bind_group(0, &self.camera_bind_group, &[]);
        render_pass.set_bind_group(1, &texture.bind_group, &[]);
        render_pass.set_bind_group(2, zshape, &[]);
        render_pass.set_vertex_buffer(0, buffer.slice(..));
        render_pass.draw(0..6, start..start + count);
    }

    pub fn draw_passthrough_range<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        texture: &'a BatchTexture,
        buffer: &'a wgpu::Buffer,
        start: u32,
        count: u32,
    ) {
        self.draw_passthrough_range_bound(
            render_pass,
            texture,
            buffer,
            &self.camera_bind_group,
            start,
            count,
        );
    }

    pub(crate) fn draw_frame_passthrough_range<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        texture: &'a BatchTexture,
        buffer: &'a wgpu::Buffer,
        camera: &'a wgpu::BindGroup,
        instances: std::ops::Range<u32>,
    ) {
        if instances.is_empty() {
            return;
        }
        render_pass.set_pipeline(&self.frame_passthrough_pipeline);
        render_pass.set_bind_group(0, camera, &[]);
        render_pass.set_bind_group(1, &texture.bind_group, &[]);
        render_pass.set_vertex_buffer(0, buffer.slice(..));
        render_pass.draw(0..6, instances);
    }

    pub(crate) fn draw_passthrough_range_bound<'a>(
        &'a self,
        render_pass: &mut wgpu::RenderPass<'a>,
        texture: &'a BatchTexture,
        buffer: &'a wgpu::Buffer,
        camera: &'a wgpu::BindGroup,
        start: u32,
        count: u32,
    ) {
        self.draw_passthrough_group(
            render_pass,
            &texture.bind_group,
            buffer,
            camera,
            start..start + count,
        );
    }

    pub(crate) fn draw_passthrough_group(
        &self,
        render_pass: &mut wgpu::RenderPass<'_>,
        texture: &wgpu::BindGroup,
        buffer: &wgpu::Buffer,
        camera: &wgpu::BindGroup,
        instances: std::ops::Range<u32>,
    ) {
        if instances.is_empty() {
            return;
        }
        render_pass.set_pipeline(&self.overlay_passthrough_pipeline);
        render_pass.set_bind_group(0, camera, &[]);
        render_pass.set_bind_group(1, texture, &[]);
        render_pass.set_vertex_buffer(0, buffer.slice(..));
        render_pass.draw(0..6, instances);
    }
}

fn hd_sampler(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("HD twin sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Linear,
        ..Default::default()
    })
}

fn ui_camera(world: CameraUniform, zoom: f32) -> CameraUniform {
    CameraUniform {
        zoom,
        _pad: 0.0,
        ..world
    }
}

fn stroke_pipeline(
    device: &wgpu::Device,
    camera_layout: &wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
    blocks: bool,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Surface strokes"),
        source: wgpu::ShaderSource::Wgsl(
            crate::render::webgl::camera_source(
                device,
                crate::render::tactical_shader::world_source(SURFACE_STROKE_SHADER),
            )
            .into(),
        ),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("Surface strokes"),
        bind_group_layouts: &[Some(camera_layout)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Surface strokes (7BA610/4C0750)"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some(if blocks {
                "vs_stroke_block"
            } else {
                "vs_stroke"
            }),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<StrokePiece>() as u64,
                step_mode: wgpu::VertexStepMode::Instance,
                attributes: &STROKE_PIECE_ATTRIBUTES,
            })],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_stroke"),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: if blocks {
                wgpu::PrimitiveTopology::TriangleList
            } else {
                wgpu::PrimitiveTopology::PointList
            },
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn camera_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    camera: &wgpu::Buffer,
    a: &wgpu::TextureView,
    source: &wgpu::Buffer,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Camera and tactical A source"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: camera.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(a),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: source.as_entire_binding(),
            },
        ],
    })
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    #[test]
    fn a_stream_only_following_its_camera_shows_the_same_picture() {
        let quad = |x, y, alpha| SpriteInstance {
            position: [x, y],
            alpha,
            ..Default::default()
        };
        let old = [quad(110.0, 20.0, 1.0)];
        let old_bytes = bytemuck::cast_slice(&old);
        let followed =
            |new: &[SpriteInstance]| followed_camera(old_bytes, [100.0, 0.0], new, [125.0, -3.0]);
        assert!(followed(&[quad(135.0, 17.0, 1.0)]));

        assert!(!followed(&[quad(110.0, 20.0, 1.0)]));
        assert!(!followed(&[quad(135.0, 17.0, 0.5)]));
        assert!(!followed(&[]));
    }
}
