use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::terrain::{iso_to_screen, screen_to_iso};
use crate::rules::alpha_image_assets::AlphaImage;
use crate::sim::intern::InternedId;
use crate::sim::vision::FogState;
use std::ops::Range;
use std::sync::Arc;
use wgpu::util::DeviceExt;

const NEUTRAL: u8 = 0x7F;

const FOG_STRENGTH_MILLI: u32 = 1000;

pub(crate) fn fog_lifted_a(a: u8, strength_milli: u32) -> u8 {
    let delta = i32::from(a) - i32::from(NEUTRAL);
    (i32::from(NEUTRAL) + delta * strength_milli as i32 / 1000).clamp(0, 255) as u8
}

const TRANSPARENT: u8 = 0xFE;
const SHROUD_CELL_PAD: i32 = 8;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FogDrawOptions {
    pub fog_of_war: bool,
    pub current_house_defeated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct CellBlits {
    origin: [i32; 2],
    frames: [u16; 2],
}

#[derive(Default)]
pub(crate) struct KeptPlane {

    origin: [i32; 2],
    blits: Vec<CellBlits>,
    options: FogDrawOptions,
    fog_strength_milli: u32,
    epoch: u64,
}

impl KeptPlane {
    pub(crate) fn origin(&self) -> [i32; 2] {
        self.origin
    }
}

fn blits_over(
    area: [i32; 4],
    canvas: [i32; 2],
    blits: &[CellBlits],
    origin: [i32; 2],
) -> impl Iterator<Item = ([i32; 2], [u16; 2])> + '_ {
    blits
        .iter()
        .map(move |blit| {
            let world = [blit.origin[0] + origin[0], blit.origin[1] + origin[1]];
            (world, blit.frames)
        })
        .filter(move |([x, y], _)| {
            *x < area[2] && x + canvas[0] > area[0] && *y < area[3] && y + canvas[1] > area[1]
        })
}

const NO_FRAME: u16 = u16::MAX;

#[derive(Debug, Clone)]
pub struct AlphaShapeDraw {
    pub origin: [i32; 2],
    pub image: Arc<AlphaImage>,
    pub frame: u16,
}

impl PartialEq for AlphaShapeDraw {
    fn eq(&self, other: &Self) -> bool {
        self.origin == other.origin
            && self.frame == other.frame
            && Arc::ptr_eq(&self.image, &other.image)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CellFill {

    None,

    Frame(usize),
}

pub(crate) fn cell_fill(
    fog: &FogState,
    owner: InternedId,
    rx: u16,
    ry: u16,
    lut: &[u8; 256],
) -> CellFill {

    if !fog.is_cell_revealed(owner, rx, ry) || fog.is_cell_gap_covered(owner, rx, ry) {
        return CellFill::Frame(15);
    }
    let bitmask = fog.shroud_edge_mask_8bit(owner, rx, ry);
    if bitmask == 0 {
        return CellFill::None;
    }
    match lut[bitmask as usize] {
        0xFF => CellFill::None,
        0xFE => CellFill::Frame(15),
        idx => CellFill::Frame(idx as usize),
    }
}

pub use crate::sim::vision::SHROUD_EDGE_LUT;

struct FrameAtlas {
    canvas: [u32; 2],
    count: usize,
    per_column: u32,
    view: wgpu::TextureView,

    cells_disjoint: bool,

    binding: Option<wgpu::BindGroup>,
}

impl FrameAtlas {
    fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frames: Vec<Vec<u8>>,
        canvas: [u32; 2],
    ) -> Self {
        let area = canvas[0] as usize * canvas[1] as usize;
        assert!(frames.iter().all(|frame| frame.len() == area));
        let limit = device.limits().max_texture_dimension_2d;
        let count = u32::try_from(frames.len()).unwrap_or(u32::MAX);
        let Some((size, per_column)) = frame_atlas_size(count, canvas, limit) else {

            log::error!(
                "Shroud frame atlas: {count} frames of {}x{} px do not fit this GPU's {limit} px textures; the frames are left out",
                canvas[0],
                canvas[1]
            );
            return Self::new(device, queue, Vec::new(), canvas);
        };
        let mut texels = vec![TRANSPARENT; size[0] as usize * size[1] as usize];
        if area != 0 {
            for (index, frame) in frames.iter().enumerate() {
                let [x, y] = atlas_origin(index, per_column, canvas);
                for (row, source) in frame.chunks_exact(canvas[0] as usize).enumerate() {
                    let start = (y as usize + row) * size[0] as usize + x as usize;
                    texels[start..start + source.len()].copy_from_slice(source);
                }
            }
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Shroud frame atlas"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Uint,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        crate::render::atlas_growth::write_texels(queue, &texture, [0, 0], size, 1, &texels);
        Self {
            canvas,
            count: frames.len(),
            per_column,
            view: texture.create_view(&Default::default()),
            cells_disjoint: cells_disjoint(&frames, canvas),
            binding: None,
        }
    }

    fn has(&self, frame: u16) -> bool {
        frame != NO_FRAME && usize::from(frame) < self.count
    }
}

fn frame_atlas_size(count: u32, canvas: [u32; 2], limit: u32) -> Option<([u32; 2], u32)> {
    let per_column = (limit / canvas[1].max(1)).max(1);
    let size = [
        (count.div_ceil(per_column).saturating_mul(canvas[0])).max(1),
        (count.min(per_column).saturating_mul(canvas[1])).max(1),
    ];
    (size[0] <= limit && size[1] <= limit).then_some((size, per_column))
}

fn atlas_origin(index: usize, per_column: u32, canvas: [u32; 2]) -> [u32; 2] {
    let index = index as u32;
    [
        index / per_column * canvas[0],
        index % per_column * canvas[1],
    ]
}

fn cells_disjoint(frames: &[Vec<u8>], canvas: [u32; 2]) -> bool {
    let [width, height] = canvas.map(|v| v as i32);
    if frames.is_empty() || width == 0 || height == 0 {
        return true;
    }
    let stored: Vec<bool> = (0..(width * height) as usize)
        .map(|i| frames.iter().any(|frame| frame[i] != TRANSPARENT))
        .collect();

    let base = iso_to_screen(1024, 1024, 0);
    let offset = |rx: i32, ry: i32| {
        let (x, y) = iso_to_screen((1024 + rx) as u16, (1024 + ry) as u16, 0);
        [(x - base.0) as i32, (y - base.1) as i32]
    };
    let step = offset(1, 0).map(|v| v.abs().max(1));
    let reach = [(width - 1) / step[0], (height - 1) / step[1]];
    for u in -reach[0]..=reach[0] {
        for v in -reach[1]..=reach[1] {

            if (u, v) == (0, 0) || (u + v) % 2 != 0 {
                continue;
            }
            let [dx, dy] = offset((u + v) / 2, (v - u) / 2);
            for y in 0.max(-dy)..height.min(height - dy) {
                for x in 0.max(-dx)..width.min(width - dx) {
                    if stored[(y * width + x) as usize]
                        && stored[((y + dy) * width + x + dx) as usize]
                    {
                        return false;
                    }
                }
            }
        }
    }
    true
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CellInstance {
    origin: [i32; 2],
    atlas: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct GlowInstance {
    scratch: [i32; 2],
    size: [i32; 2],
    plane: [i32; 2],
    image: [i32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ComposeParams {
    target_size: [f32; 2],
    extent: [f32; 2],
}

struct CellRun {
    copies: Range<u32>,
    blends: Range<u32>,
}

#[derive(Default)]
pub(crate) struct InstanceUpload {
    buffer: Option<wgpu::Buffer>,
}

impl InstanceUpload {

    pub(crate) fn buffer(&self) -> Option<&wgpu::Buffer> {
        self.buffer.as_ref()
    }

    pub(crate) fn write(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        label: &'static str,
        bytes: &[u8],
    ) -> &wgpu::Buffer {
        let size = (bytes.len() as u64).max(16);
        if self
            .buffer
            .as_ref()
            .is_none_or(|buffer| buffer.size() < size)
        {
            self.buffer = Some(device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size.next_power_of_two(),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        let buffer = self.buffer.as_ref().expect("allocated above");
        queue.write_buffer(buffer, 0, bytes);
        buffer
    }
}

struct Compositor {
    cell_layout: wgpu::BindGroupLayout,
    copy: wgpu::RenderPipeline,
    blend: wgpu::RenderPipeline,
    glow_layout: wgpu::BindGroupLayout,
    image_layout: wgpu::BindGroupLayout,
    glow: wgpu::RenderPipeline,
    cell_params: wgpu::Buffer,
    glow_params: wgpu::Buffer,
    cell_upload: InstanceUpload,
    glow_upload: InstanceUpload,

    glow_binding: Option<(wgpu::TextureView, wgpu::BindGroup)>,

    scratch: Option<wgpu::Texture>,

    images: Vec<(Arc<AlphaImage>, u16, wgpu::BindGroup)>,
    cells: Vec<CellInstance>,
    runs: Vec<CellRun>,
    glows: Vec<GlowInstance>,
    glow_images: Vec<usize>,
    glow_groups: Vec<Range<usize>>,
}

const CELL_STRIDE: u64 = std::mem::size_of::<CellInstance>() as u64;
const GLOW_STRIDE: u64 = std::mem::size_of::<GlowInstance>() as u64;

pub(crate) fn layout_entry(binding: u32, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty,
        count: None,
    }
}

pub(crate) fn uniform_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    layout_entry(
        binding,
        wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
    )
}

pub(crate) fn texture_entry(
    binding: u32,
    sample_type: wgpu::TextureSampleType,
) -> wgpu::BindGroupLayoutEntry {
    layout_entry(
        binding,
        wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
    )
}

fn params_buffer(device: &wgpu::Device, label: &'static str) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: std::mem::size_of::<ComposeParams>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

pub(crate) fn compose_shader_source() -> &'static str {
    include_str!("shroud_compose.wgsl")
}

impl Compositor {
    fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Tactical A composition"),
            source: wgpu::ShaderSource::Wgsl(compose_shader_source().into()),
        });
        let cell_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Shroud frame atlas"),
            entries: &[
                uniform_entry(0),
                texture_entry(1, wgpu::TextureSampleType::Uint),
            ],
        });
        let glow_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Glow A source"),
            entries: &[
                uniform_entry(2),
                texture_entry(3, wgpu::TextureSampleType::Float { filterable: false }),
            ],
        });
        let image_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Glow AlphaImage"),
            entries: &[texture_entry(0, wgpu::TextureSampleType::Uint)],
        });
        let pipeline = |label,
                        layouts: &[Option<&wgpu::BindGroupLayout>],
                        vertex: &'static str,
                        attributes: &[wgpu::VertexAttribute],
                        stride: u64,
                        fragment: &'static str,
                        blend: Option<wgpu::BlendState>| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: layouts,
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vertex),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: stride,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes,
                    })],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: PLANE_FORMAT,
                        blend,
                        write_mask: wgpu::ColorWrites::RED,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    ..Default::default()
                },
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let cell_attributes = wgpu::vertex_attr_array![0 => Sint32x2, 1 => Uint32x2];
        let glow_attributes =
            wgpu::vertex_attr_array![0 => Sint32x2, 1 => Sint32x2, 2 => Sint32x2, 3 => Sint32x2];

        let subtract = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::ReverseSubtract,
        };
        let copy = pipeline(
            "Shroud frame copy (47EFE0)",
            &[Some(&cell_layout)],
            "vs_cell",
            &cell_attributes,
            CELL_STRIDE,
            "fs_copy",
            None,
        );
        let blend = pipeline(
            "Fog frame blend (47F250)",
            &[Some(&cell_layout)],
            "vs_cell",
            &cell_attributes,
            CELL_STRIDE,
            "fs_blend",
            Some(wgpu::BlendState {
                color: subtract,
                alpha: subtract,
            }),
        );
        let glow = pipeline(
            "AlphaShape glow (421350)",
            &[Some(&glow_layout), Some(&image_layout)],
            "vs_glow",
            &glow_attributes,
            GLOW_STRIDE,
            "fs_glow",
            None,
        );
        Self {
            cell_layout,
            copy,
            blend,
            glow_layout,
            image_layout,
            glow,
            cell_params: params_buffer(device, "Shroud cell parameters"),
            glow_params: params_buffer(device, "Glow scratch parameters"),
            cell_upload: InstanceUpload::default(),
            glow_upload: InstanceUpload::default(),
            glow_binding: None,
            scratch: None,
            images: Vec::new(),
            cells: Vec::new(),
            runs: Vec::new(),
            glows: Vec::new(),
            glow_images: Vec::new(),
            glow_groups: Vec::new(),
        }
    }

    fn encode_cells(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        size: [u32; 2],
        frames: &mut FrameAtlas,
        blits: &[CellBlits],
        clear: bool,
    ) {
        self.cells.clear();
        self.runs.clear();
        let any_blend = blits.iter().any(|blit| frames.has(blit.frames[1]));
        let mut start = 0;
        while start < blits.len() {
            let mut end = blits.len();
            if any_blend && !frames.cells_disjoint {

                end = start + 1;
                while end < blits.len()
                    && blits[end].origin[1] == blits[start].origin[1]
                    && blits[end].origin[0] - blits[end - 1].origin[0] >= frames.canvas[0] as i32
                {
                    end += 1;
                }
            }
            let mut push = |slot: usize| {
                let first = self.cells.len() as u32;
                for blit in &blits[start..end] {
                    let frame = blit.frames[slot];
                    if frames.has(frame) {
                        self.cells.push(CellInstance {
                            origin: blit.origin,
                            atlas: atlas_origin(
                                usize::from(frame),
                                frames.per_column,
                                frames.canvas,
                            ),
                        });
                    }
                }
                first..self.cells.len() as u32
            };
            let copies = push(0);
            let blends = push(1);
            self.runs.push(CellRun { copies, blends });
            start = end;
        }
        queue.write_buffer(
            &self.cell_params,
            0,
            bytemuck::bytes_of(&ComposeParams {
                target_size: size.map(|v| v as f32),
                extent: frames.canvas.map(|v| v as f32),
            }),
        );
        let binding = frames.binding.get_or_insert_with(|| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Shroud frame atlas"),
                layout: &self.cell_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.cell_params.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&frames.view),
                    },
                ],
            })
        });
        let instances = self.cell_upload.write(
            device,
            queue,
            "Shroud cell blits",
            bytemuck::cast_slice(&self.cells),
        );
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Tactical A cells"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: if clear {
                        wgpu::LoadOp::Clear(wgpu::Color {
                            r: f64::from(NEUTRAL) / 255.0,
                            g: 0.0,
                            b: 0.0,
                            a: 1.0,
                        })
                    } else {
                        wgpu::LoadOp::Load
                    },
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_bind_group(0, &*binding, &[]);
        for run in &self.runs {
            for (pipeline, range) in [(&self.copy, &run.copies), (&self.blend, &run.blends)] {
                if range.is_empty() {
                    continue;
                }
                pass.set_pipeline(pipeline);

                pass.set_vertex_buffer(
                    0,
                    instances.slice(
                        u64::from(range.start) * CELL_STRIDE..u64::from(range.end) * CELL_STRIDE,
                    ),
                );
                pass.draw(0..4, 0..range.end - range.start);
            }
        }
    }

    fn encode_glows(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        plane: &wgpu::Texture,
        plane_view: &wgpu::TextureView,
        shapes: &[AlphaShapeDraw],
        camera: [i32; 2],
    ) {
        self.glows.clear();
        self.glow_images.clear();
        self.glow_groups.clear();
        let limit = device.limits().max_texture_dimension_2d as i32;
        let plane_size = [plane.width() as i32, plane.height() as i32];
        let mut group = 0;
        let mut x = 0;
        let mut extent = [1, 1];
        for shape in shapes {
            let origin = [shape.origin[0] - camera[0], shape.origin[1] - camera[1]];
            let Some(rect) = glow_rect(&shape.image, shape.frame, origin, plane_size) else {
                continue;
            };
            let size = [rect[2] - rect[0], rect[3] - rect[1]];
            let overlaps = self.glows[group..].iter().any(|glow| {
                glow.plane[0] < rect[2]
                    && rect[0] < glow.plane[0] + glow.size[0]
                    && glow.plane[1] < rect[3]
                    && rect[1] < glow.plane[1] + glow.size[1]
            });
            if overlaps || x + size[0] > limit {
                self.glow_groups.push(group..self.glows.len());
                group = self.glows.len();
                x = 0;
            }
            let [frame_x, frame_y, _, _] = shape.image.frame_bounds(shape.frame);
            self.glows.push(GlowInstance {
                scratch: [x, 0],
                size,
                plane: [rect[0], rect[1]],
                image: [origin[0] + frame_x, origin[1] + frame_y],
            });
            let image = self.image_binding(device, queue, &shape.image, shape.frame);
            self.glow_images.push(image);
            x += size[0];
            extent = [extent[0].max(x), extent[1].max(size[1])];
        }
        if group == self.glows.len() {
            return;
        }
        self.glow_groups.push(group..self.glows.len());
        if self.scratch.as_ref().is_none_or(|scratch| {
            (scratch.width() as i32) < extent[0] || (scratch.height() as i32) < extent[1]
        }) {
            let current = self.scratch.as_ref().map_or([0, 0], |scratch| {
                [scratch.width() as i32, scratch.height() as i32]
            });
            self.scratch = Some(create_plane_texture(
                device,
                "Glow scratch",
                [
                    current[0].max(extent[0]) as u32,
                    current[1].max(extent[1]) as u32,
                ],
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            ));
        }
        let scratch = self.scratch.as_ref().expect("allocated above");
        queue.write_buffer(
            &self.glow_params,
            0,
            bytemuck::bytes_of(&ComposeParams {
                target_size: [scratch.width() as f32, scratch.height() as f32],
                extent: [0.0; 2],
            }),
        );
        if self
            .glow_binding
            .as_ref()
            .is_none_or(|(view, _)| view != plane_view)
        {
            let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Glow A source"),
                layout: &self.glow_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.glow_params.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(plane_view),
                    },
                ],
            });
            self.glow_binding = Some((plane_view.clone(), binding));
        }
        let (_, binding) = self.glow_binding.as_ref().expect("bound above");
        let instances = self.glow_upload.write(
            device,
            queue,
            "Glow rectangles",
            bytemuck::cast_slice(&self.glows),
        );
        let scratch_view = scratch.create_view(&Default::default());
        for group in &self.glow_groups {
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("Tactical A glows"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &scratch_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&self.glow);
                pass.set_bind_group(0, binding, &[]);
                for index in group.clone() {
                    pass.set_bind_group(1, &self.images[self.glow_images[index]].2, &[]);
                    let offset = index as u64 * GLOW_STRIDE;
                    pass.set_vertex_buffer(0, instances.slice(offset..offset + GLOW_STRIDE));
                    pass.draw(0..4, 0..1);
                }
            }
            for glow in &self.glows[group.clone()] {
                encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: scratch,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: glow.scratch[0] as u32,
                            y: glow.scratch[1] as u32,
                            z: 0,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyTextureInfo {
                        texture: plane,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: glow.plane[0] as u32,
                            y: glow.plane[1] as u32,
                            z: 0,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::Extent3d {
                        width: glow.size[0] as u32,
                        height: glow.size[1] as u32,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
    }

    fn image_binding(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        image: &Arc<AlphaImage>,
        frame: u16,
    ) -> usize {
        if let Some(index) = self
            .images
            .iter()
            .position(|(known, known_frame, _)| *known_frame == frame && Arc::ptr_eq(known, image))
        {
            return index;
        }
        let [_, _, width, height] = image.frame_bounds(frame).map(|v| v.max(1) as u32);

        let limit = device.limits().max_texture_dimension_2d;
        if width > limit || height > limit {
            log::warn!(
                "Glow AlphaImage of {width}x{height} px does not fit this GPU's {limit} px textures; it draws blank"
            );
        }
        let (width, height) = (width.min(limit), height.min(limit));
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Glow AlphaImage frame"),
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
        if image.pixels(frame).len() == (width * height) as usize {
            crate::render::atlas_growth::write_texels(
                queue,
                &texture,
                [0, 0],
                [width, height],
                1,
                image.pixels(frame),
            );
        }
        let binding = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Glow AlphaImage frame"),
            layout: &self.image_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(
                    &texture.create_view(&Default::default()),
                ),
            }],
        });
        self.images.push((image.clone(), frame, binding));
        self.images.len() - 1
    }
}

fn glow_rect(
    image: &AlphaImage,
    frame: u16,
    [x, y]: [i32; 2],
    [plane_w, plane_h]: [i32; 2],
) -> Option<[i32; 4]> {
    let [canvas_w, canvas_h] = image.canvas();
    let (left, top) = (x.max(0), y.max(0));
    if (x + canvas_w).min(plane_w) <= left || (y + canvas_h).min(plane_h) <= top {
        return None;
    }
    let [frame_x, frame_y, frame_w, frame_h] = image.frame_bounds(frame);
    let left = left.max(x + frame_x);
    let top = top.max(y + frame_y);
    let right = (x + frame_x + frame_w).min(plane_w);
    let bottom = (y + frame_y + frame_h).min(plane_h);
    (right > left && bottom > top).then_some([left, top, right, bottom])
}

const PLANE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

fn create_plane_texture(
    device: &wgpu::Device,
    label: &'static str,
    [width, height]: [u32; 2],
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: PLANE_FORMAT,
        usage,
        view_formats: &[],
    })
}

fn create_a_plane(device: &wgpu::Device, size: [u32; 2]) -> wgpu::Texture {
    create_plane_texture(
        device,
        "Shroud ABuffer Texture",
        size,
        wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
    )
}

pub struct ShroudBuffer {

    width: u32,

    height: u32,

    texture: wgpu::Texture,
    view: wgpu::TextureView,

    source_uniform: wgpu::Buffer,

    frames: FrameAtlas,

    fog_frames: FrameAtlas,
    compositor: Option<Compositor>,

    last_cam_x: f32,

    last_cam_y: f32,

    last_fog_gen: u64,

    generation: u64,

    last_owner: Option<InternedId>,
    last_fog_options: FogDrawOptions,

    last_screen_w: u32,

    last_screen_h: u32,

    last_zoom: f32,

    map_width: u16,
    map_height: u16,

    lut: [u8; 256],

    fog_strength_milli: u32,

    drawn_blits: Vec<CellBlits>,

    next_blits: Vec<CellBlits>,

    alpha_shapes: Vec<AlphaShapeDraw>,

    next_alpha_shapes: Vec<AlphaShapeDraw>,

    redraw_required: bool,

    epoch: u64,
}

fn virtual_dimensions(screen: [u32; 2], zoom: f32) -> [u32; 2] {
    assert!(zoom.is_finite() && zoom > 0.0);
    screen.map(|value| ((value as f32 / zoom).ceil() as u32).max(1))
}

fn clamp_cell_range(min_v: i32, max_v: i32, limit: u16) -> Option<(u16, u16)> {
    if limit == 0 {
        return None;
    }
    let upper = i32::from(limit) - 1;
    let start = min_v.clamp(0, upper);
    let end = max_v.clamp(0, upper);
    if start > end {
        return None;
    }
    Some((start as u16, end as u16))
}
impl ShroudBuffer {
    fn visible_cell_bounds(
        &self,
        cam_x: f32,
        cam_y: f32,
        vp_w: i32,
        vp_h: i32,
    ) -> Option<((u16, u16), (u16, u16))> {
        let pad_x = self.frames.canvas[0].max(self.fog_frames.canvas[0]) as f32;
        let pad_y = self.frames.canvas[1].max(self.fog_frames.canvas[1]) as f32;
        let left = cam_x - pad_x;
        let right = cam_x + vp_w as f32 + pad_x;
        let top = cam_y - pad_y;
        let bottom = cam_y + vp_h as f32 + pad_y;
        let corners = [
            screen_to_iso(left, top),
            screen_to_iso(right, top),
            screen_to_iso(left, bottom),
            screen_to_iso(right, bottom),
        ];

        let mut min_rx = f32::INFINITY;
        let mut max_rx = f32::NEG_INFINITY;
        let mut min_ry = f32::INFINITY;
        let mut max_ry = f32::NEG_INFINITY;
        for (rx, ry) in corners {
            min_rx = min_rx.min(rx);
            max_rx = max_rx.max(rx);
            min_ry = min_ry.min(ry);
            max_ry = max_ry.max(ry);
        }

        let rx_range = clamp_cell_range(
            min_rx.floor() as i32 - SHROUD_CELL_PAD,
            max_rx.ceil() as i32 + SHROUD_CELL_PAD,
            self.map_width,
        )?;
        let ry_range = clamp_cell_range(
            min_ry.floor() as i32 - SHROUD_CELL_PAD,
            max_ry.ceil() as i32 + SHROUD_CELL_PAD,
            self.map_height,
        )?;
        Some((rx_range, ry_range))
    }

    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        screen_size: [u32; 2],
        map_size: [u16; 2],
        frame_pixels: Vec<Vec<u8>>,
        canvas_size: [u32; 2],
        lut: [u8; 256],
    ) -> Self {
        let [screen_w, screen_h] = screen_size;
        let [map_width, map_height] = map_size;
        let size = screen_size.map(|v| v.max(1));
        let texture = create_a_plane(device, size);

        crate::render::atlas_growth::write_texels(
            queue,
            &texture,
            [0, 0],
            size,
            1,
            &vec![NEUTRAL; size[0] as usize * size[1] as usize],
        );
        let view = texture.create_view(&Default::default());
        let source_uniform = source_uniform(device, [0.0; 2], true, FOG_STRENGTH_MILLI);
        Self {
            width: size[0],
            height: size[1],
            texture,
            view,
            source_uniform,
            frames: FrameAtlas::new(device, queue, frame_pixels, canvas_size),
            fog_frames: FrameAtlas::new(device, queue, Vec::new(), [0, 0]),
            compositor: None,
            last_cam_x: f32::NAN,
            last_cam_y: f32::NAN,
            last_fog_gen: u64::MAX,
            generation: 0,
            last_owner: None,
            last_fog_options: FogDrawOptions::default(),
            last_screen_w: screen_w,
            last_screen_h: screen_h,
            last_zoom: 1.0,
            map_width,
            map_height,
            lut,
            fog_strength_milli: FOG_STRENGTH_MILLI,
            drawn_blits: Vec::new(),
            next_blits: Vec::new(),
            alpha_shapes: Vec::new(),
            next_alpha_shapes: Vec::new(),
            epoch: 0,
            redraw_required: true,
        }
    }

    pub(crate) fn set_translucent_fog(&mut self, queue: &wgpu::Queue, enabled: bool) {
        let strength = if enabled { 500 } else { FOG_STRENGTH_MILLI };
        if self.fog_strength_milli != strength {
            self.fog_strength_milli = strength;
            self.generation += 1;
            self.write_source_uniform(queue);
        }
    }

    pub(crate) fn install_fog_frames(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        pixels: Vec<Vec<u8>>,
        canvas: [u32; 2],
    ) {
        self.fog_frames = FrameAtlas::new(device, queue, pixels, canvas);
        self.mark_stale();
    }

    pub fn set_alpha_shapes(&mut self, shapes: impl IntoIterator<Item = AlphaShapeDraw>) {
        self.next_alpha_shapes.clear();
        self.next_alpha_shapes.extend(shapes);
        if self.next_alpha_shapes != self.alpha_shapes {
            std::mem::swap(&mut self.next_alpha_shapes, &mut self.alpha_shapes);
            self.mark_stale();
        }
    }

    pub fn mark_stale(&mut self) {
        self.last_fog_gen = u64::MAX;
        self.redraw_required = true;
    }

    pub fn rebuild_if_needed(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        fog: &FogState,
        owner: crate::sim::intern::InternedId,
        cam_x: f32,
        cam_y: f32,
        screen_w: u32,
        screen_h: u32,
        zoom: f32,
        native_cells: Option<&NativeCellQuery<'_>>,
        fog_options: FogDrawOptions,
    ) -> bool {

        let [virt_w, virt_h] = virtual_dimensions([screen_w, screen_h], zoom);
        let limit = device.limits().max_texture_dimension_2d;
        assert!(
            virt_w <= limit && virt_h <= limit,
            "tactical A extent exceeds requested GPU limit"
        );

        if virt_w != self.width
            || virt_h != self.height
            || screen_w != self.last_screen_w
            || screen_h != self.last_screen_h
        {
            self.width = virt_w;
            self.height = virt_h;
            self.texture = create_a_plane(device, [virt_w, virt_h]);
            self.view = self.texture.create_view(&Default::default());
            self.last_screen_w = screen_w;
            self.last_screen_h = screen_h;

            self.mark_stale();
        }

        let cam_x_r = cam_x.floor();
        let cam_y_r = cam_y.floor();
        let same_view = self.last_owner == Some(owner)
            && self.last_fog_options == fog_options
            && cam_x_r == self.last_cam_x
            && cam_y_r == self.last_cam_y
            && (zoom - self.last_zoom).abs() < 1e-6;
        if same_view && fog.view_generation() == self.last_fog_gen {
            return false;
        }
        self.last_fog_gen = fog.view_generation();
        self.last_owner = Some(owner);
        self.last_fog_options = fog_options;
        self.last_cam_x = cam_x_r;
        self.last_cam_y = cam_y_r;
        self.last_zoom = zoom;

        let mut blits = std::mem::take(&mut self.next_blits);
        self.collect_blits(fog, owner, native_cells, fog_options, &mut blits);
        if same_view && !self.redraw_required && blits == self.drawn_blits {
            self.next_blits = blits;
            return false;
        }
        self.next_blits = std::mem::replace(&mut self.drawn_blits, blits);

        if let Some(path) = std::env::var_os("RA2_DUMP_SHROUD") {
            let mut own = device.create_command_encoder(&Default::default());
            self.compose(device, queue, &mut own, fog_options);
            queue.submit([own.finish()]);
            match self.read_plane(device, queue, [0, 0], [self.width, self.height]) {
                Ok(plane) => {
                    if let Err(e) = image::save_buffer(
                        &path,
                        &plane,
                        self.width,
                        self.height,
                        image::ColorType::L8,
                    ) {
                        log::warn!("shroud dump failed: {e}");
                    }
                }
                Err(e) => log::warn!("shroud dump readback failed: {e}"),
            }
        } else {
            self.compose(device, queue, encoder, fog_options);
        }
        self.write_source_uniform(queue);
        true
    }

    fn write_source_uniform(&self, queue: &wgpu::Queue) {
        let origin =
            [self.last_cam_x, self.last_cam_y].map(|v| if v.is_finite() { v } else { 0.0 });
        queue.write_buffer(
            &self.source_uniform,
            0,
            bytemuck::bytes_of(&SourceUniform::new(origin, true, self.fog_strength_milli)),
        );
    }

    fn collect_blits(
        &self,
        fog: &FogState,
        owner: InternedId,
        native_cells: Option<&NativeCellQuery<'_>>,
        fog_options: FogDrawOptions,
        blits: &mut Vec<CellBlits>,
    ) {
        blits.clear();
        let vp_w = self.width as i32;
        let vp_h = self.height as i32;
        let cam_x_r = self.last_cam_x;
        let cam_y_r = self.last_cam_y;
        let cam_xi = cam_x_r as i32;
        let cam_yi = cam_y_r as i32;

        let Some(((rx_start, rx_end), (ry_start, ry_end))) =
            self.visible_cell_bounds(cam_x_r, cam_y_r, vp_w, vp_h)
        else {
            return;
        };

        let frame = |index: usize| u16::try_from(index).unwrap_or(NO_FRAME);
        let canvas = [
            self.frames.canvas[0].max(self.fog_frames.canvas[0]) as i32,
            self.frames.canvas[1].max(self.fog_frames.canvas[1]) as i32,
        ];

        for diagonal in
            u32::from(rx_start) + u32::from(ry_start)..=u32::from(rx_end) + u32::from(ry_end)
        {
            let start = u32::from(rx_start).max(diagonal.saturating_sub(u32::from(ry_end)));
            let end = u32::from(rx_end).min(diagonal - u32::from(ry_start));
            for x in start..=end {
                let rx = x as u16;
                let ry = (diagonal - x) as u16;

                let (sx, sy) = iso_to_screen(rx, ry, 0);
                let vx = sx as i32 - cam_xi;
                let vy = sy as i32 - cam_yi;

                if vx + canvas[0] <= 0 || vx >= vp_w || vy + canvas[1] <= 0 || vy >= vp_h {
                    continue;
                }

                let frames = if fog_options.fog_of_war {

                    let ground = fog.map_cell_edge_frame(owner, (rx, ry), false, native_cells);

                    let edge = if fog_options.current_house_defeated {
                        NO_FRAME
                    } else {
                        let edge = fog.map_cell_edge_frame(owner, (rx, ry), true, native_cells);
                        frame(native_frame_index(edge))
                    };
                    [frame(native_frame_index(ground)), edge]
                } else {
                    match cell_fill(fog, owner, rx, ry, &self.lut) {
                        CellFill::Frame(idx) => [frame(idx), NO_FRAME],
                        CellFill::None => [NO_FRAME; 2],
                    }
                };
                if frames != [NO_FRAME; 2] {
                    blits.push(CellBlits {
                        origin: [vx, vy],
                        frames,
                    });
                }
            }
        }
    }

    fn compose(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        fog_options: FogDrawOptions,
    ) {
        self.generation += 1;
        self.compose_cells(device, queue, encoder, fog_options, true);

        let camera = [self.last_cam_x as i32, self.last_cam_y as i32];
        let compositor = self
            .compositor
            .get_or_insert_with(|| Compositor::new(device));
        compositor.encode_glows(
            device,
            queue,
            encoder,
            &self.texture,
            &self.view,
            &self.alpha_shapes,
            camera,
        );
    }

    fn compose_cells(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        fog_options: FogDrawOptions,
        clear: bool,
    ) {
        self.epoch += u64::from(self.redraw_required);
        self.redraw_required = false;
        let frames = if fog_options.fog_of_war {
            &mut self.fog_frames
        } else {
            &mut self.frames
        };
        self.compositor
            .get_or_insert_with(|| Compositor::new(device))
            .encode_cells(
                device,
                queue,
                encoder,
                &self.view,
                [self.width, self.height],
                frames,
                &self.drawn_blits,
                clear,
            );
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn gpu_source(&self) -> (&wgpu::TextureView, &wgpu::Buffer) {
        (&self.view, &self.source_uniform)
    }

    pub(crate) fn world_origin(&self) -> [i32; 2] {
        [self.last_cam_x as i32, self.last_cam_y as i32]
    }

    pub(crate) fn keep(&self, kept: &mut KeptPlane) {
        kept.origin = self.world_origin();
        kept.blits.clone_from(&self.drawn_blits);
        kept.options = self.last_fog_options;
        kept.fog_strength_milli = self.fog_strength_milli;
        kept.epoch = self.epoch;
    }

    pub(crate) fn shows_kept(&self, kept: &KeptPlane, area: [i32; 4]) -> bool {
        let frames = if self.last_fog_options.fog_of_war {
            &self.fog_frames
        } else {
            &self.frames
        };
        let canvas = frames.canvas.map(|side| side as i32);
        !self.redraw_required
            && kept.epoch == self.epoch
            && kept.options == self.last_fog_options
            && kept.fog_strength_milli == self.fog_strength_milli
            && blits_over(area, canvas, &kept.blits, kept.origin).eq(blits_over(
                area,
                canvas,
                &self.drawn_blits,
                self.world_origin(),
            ))
    }

    #[cfg(test)]
    pub(crate) fn fixture(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        size: [u32; 2],
        origin: [f32; 2],
        pixels: &[u8],
    ) -> Self {
        let mut result = Self::new(
            device,
            queue,
            size,
            [0, 0],
            Vec::new(),
            [60, 30],
            SHROUD_EDGE_LUT,
        );
        result.last_cam_x = origin[0].floor();
        result.last_cam_y = origin[1].floor();
        result.write_plane(queue, pixels);
        result.write_source_uniform(queue);
        result
    }

    #[cfg(test)]
    fn write_plane(&self, queue: &wgpu::Queue, pixels: &[u8]) {
        assert_eq!(pixels.len(), (self.width * self.height) as usize);
        crate::render::atlas_growth::write_texels(
            queue,
            &self.texture,
            [0, 0],
            [self.width, self.height],
            1,
            pixels,
        );
    }

    #[cfg(test)]
    pub(crate) fn rebuild_submitted(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        fog: &FogState,
        owner: InternedId,
        cam_x: f32,
        cam_y: f32,
        screen_w: u32,
        screen_h: u32,
        zoom: f32,
        native_cells: Option<&NativeCellQuery<'_>>,
        fog_options: FogDrawOptions,
    ) -> bool {
        let mut encoder = device.create_command_encoder(&Default::default());
        let rebuilt = self.rebuild_if_needed(
            device,
            queue,
            &mut encoder,
            fog,
            owner,
            cam_x,
            cam_y,
            screen_w,
            screen_h,
            zoom,
            native_cells,
            fog_options,
        );
        queue.submit([encoder.finish()]);
        rebuilt
    }

    pub(crate) fn read_plane(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        origin: [u32; 2],
        size: [u32; 2],
    ) -> Result<Vec<u8>, crate::render::frame_readback::FrameReadbackError> {
        let mut encoder = device.create_command_encoder(&Default::default());
        let pending = crate::render::frame_readback::PendingTextureReadback::encode_r8(
            device,
            &mut encoder,
            &self.texture,
            origin,
            size,
        )?;
        let submission = queue.submit([encoder.finish()]);
        pending.finish(device, submission, std::time::Duration::from_secs(30))
    }

    pub(crate) fn read_world(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world_x: f32,
        world_y: f32,
        cam_x: f32,
        cam_y: f32,
    ) -> Option<u8> {
        let vx = (world_x - cam_x.floor()).floor() as i32;
        let vy = (world_y - cam_y.floor()).floor() as i32;
        if vx < 0 || vy < 0 || vx >= self.width as i32 || vy >= self.height as i32 {
            return None;
        }
        match self.read_plane(device, queue, [vx as u32, vy as u32], [1, 1]) {
            Ok(bytes) => Some(fog_lifted_a(bytes[0], self.fog_strength_milli)),
            Err(error) => {
                log::warn!("tactical A readback failed: {error}");
                None
            }
        }
    }
}

fn native_frame_index(frame: i8) -> usize {
    match frame {
        -2 => 15,
        -1 => 0,
        value => value as usize,
    }
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;
    use crate::sim::intern;
    use crate::sim::vision::apply_gap_generators;

    #[test]
    fn a_frame_atlas_past_the_device_limit_is_refused_not_asserted() {
        assert_eq!(frame_atlas_size(10, [64, 64], 256), Some(([192, 256], 4)));
        assert_eq!(frame_atlas_size(0, [64, 64], 256), Some(([1, 1], 4)));
        assert_eq!(frame_atlas_size(1, [9000, 1], 8192), None);
        assert_eq!(frame_atlas_size(200, [64, 64], 256), None);
    }

    #[test]
    fn blits_compare_in_world_pixels_over_the_area_alone() {
        let blit = |x, y, frame| CellBlits {
            origin: [x, y],
            frames: [frame, NO_FRAME],
        };

        let area = [0, 0, 130, 110];
        let canvas = [60, 30];
        let same = |kept: &[CellBlits], now: &[CellBlits]| {
            blits_over(area, canvas, kept, [100, 50]).eq(blits_over(area, canvas, now, [90, 40]))
        };

        assert!(same(
            &[blit(10, 10, 1), blit(30, 10, 9)],
            &[blit(20, 20, 1), blit(40, 80, 2)],
        ));
        assert!(!same(&[blit(10, 10, 1)], &[blit(20, 20, 2)]));
        assert!(!same(&[blit(10, 10, 1)], &[blit(21, 20, 1)]));

        assert!(!same(&[blit(-159, 0, 1)], &[]));
        assert!(same(&[blit(-160, 0, 1)], &[]));
    }

    #[test]
    fn virtual_source_covers_the_supported_zoomed_out_view() {

        assert_eq!(virtual_dimensions([1280, 720], 0.5), [2560, 1440]);
        assert_eq!(virtual_dimensions([3840, 2160], 0.5), [7680, 4320]);
        assert_eq!(virtual_dimensions([1920, 1080], 0.840_896_4), [2284, 1285]);
        assert_eq!(virtual_dimensions([19, 11], 0.75), [26, 15]);
    }

    #[test]
    fn translucent_fog_lifts_a_toward_the_neutral_selector() {
        assert_eq!(fog_lifted_a(127, 1000), 127);
        assert_eq!(fog_lifted_a(0, 1000), 0);
        assert_eq!(fog_lifted_a(255, 1000), 255);
        assert_eq!(fog_lifted_a(2, 0), 127);
        assert_eq!(fog_lifted_a(127, 0), 127);
        assert_eq!(fog_lifted_a(2, 500), 65);
        assert_eq!(fog_lifted_a(200, 500), 163);
        assert_eq!(fog_lifted_a(255, 500), 191);
    }


    fn explored_block(fog: &mut FogState, owner: InternedId) {
        for ry in 4..=8u16 {
            for rx in 4..=8u16 {
                fog.mark_visible_for_owner(owner, rx, ry);
            }
        }
    }

    fn fog_16() -> FogState {
        FogState::new(16, 16)
    }

    #[test]
    fn a_friendly_gap_generator_does_not_darken_its_owners_ground() {
        let owner = intern::test_intern("Americans");
        let interner = intern::test_interner();
        let mut fog = fog_16();
        explored_block(&mut fog, owner);
        apply_gap_generators(
            &mut fog,
            &Default::default(),
            &[(owner, 6, 6, 2)],
            &interner,
        );

        assert!(
            fog.is_cell_gap_fog(owner, 6, 6),
            "the sim still records friendly gap coverage for other consumers"
        );
        assert_eq!(
            cell_fill(&fog, owner, 6, 6, &SHROUD_EDGE_LUT),
            CellFill::None,
            "the shroud buffer must leave the generator's own ground alone"
        );
    }

    #[test]
    fn a_hostile_gap_generator_still_blacks_the_cell_out() {
        let victim = intern::test_intern("Soviet");
        let gapper = intern::test_intern("Americans");
        let interner = intern::test_interner();
        let mut fog = fog_16();
        explored_block(&mut fog, victim);
        apply_gap_generators(
            &mut fog,
            &Default::default(),
            &[(gapper, 6, 6, 2)],
            &interner,
        );

        assert_eq!(
            cell_fill(&fog, victim, 6, 6, &SHROUD_EDGE_LUT),
            CellFill::Frame(15)
        );
    }

    #[test]
    fn a_whole_map_reveal_lifts_the_full_shroud_for_the_current_house() {
        let mut sim = crate::sim::world::Simulation::with_seed(0x577F30);
        sim.fog_mut_for_test().set_width_for_test(8);
        sim.fog_mut_for_test().set_height_for_test(6);
        let local = sim.intern("Player");
        let other = sim.intern("Computer");
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(local));
        assert_eq!(
            cell_fill(sim.fog(), local, 3, 2, &SHROUD_EDGE_LUT),
            CellFill::Frame(15)
        );

        sim.reveal_entire_map(
            Some(local),
            crate::sim::world::UninitContext::new(crate::rules::ruleset::RuleSet::empty_for_test()),
        );

        assert_eq!(
            cell_fill(sim.fog(), local, 3, 2, &SHROUD_EDGE_LUT),
            CellFill::None
        );
        assert_eq!(
            cell_fill(sim.fog(), other, 3, 2, &SHROUD_EDGE_LUT),
            CellFill::Frame(15)
        );
    }

    #[test]
    fn shroud_current_sight_keeps_tactical_cell_bright_until_pending_boundary() {
        let views = crate::sim::world::gap_generator_tests::sustained_source_gap_limbo_views();
        assert_eq!(views.len(), 5);
        for (fog, owner, bright) in views {
            assert_eq!(
                cell_fill(&fog, owner, 16, 16, &SHROUD_EDGE_LUT),
                if bright {
                    CellFill::None
                } else {
                    CellFill::Frame(15)
                },
                "the production source/gap/Limbo/120-frame sweep reaches the A selector"
            );
        }
    }

    #[test]
    fn shroud_current_sight_nontransitive_allied_view_stays_dark() {
        let views = crate::sim::world::gap_generator_tests::nontransitive_source_gap_views();
        assert_eq!(views.len(), 4);
        for (fog, direct_ally, indirect_ally) in views {
            assert_eq!(
                cell_fill(&fog, direct_ally, 16, 16, &SHROUD_EDGE_LUT),
                CellFill::None
            );
            assert_eq!(
                cell_fill(&fog, indirect_ally, 16, 16, &SHROUD_EDGE_LUT),
                CellFill::Frame(15)
            );
            assert!(!fog.is_cell_visible(indirect_ally, 16, 16));
        }
    }

    #[test]
    fn unexplored_ground_is_dark_and_a_shroud_boundary_picks_a_frame() {
        let owner = intern::test_intern("Americans");
        let mut fog = fog_16();
        explored_block(&mut fog, owner);

        assert_eq!(
            cell_fill(&fog, owner, 12, 12, &SHROUD_EDGE_LUT),
            CellFill::Frame(15),
            "never-explored ground is fully shrouded"
        );

        match cell_fill(&fog, owner, 4, 4, &SHROUD_EDGE_LUT) {
            CellFill::Frame(idx) => assert!(idx < 48, "frame {idx} is outside SHROUD.SHP"),
            other => panic!("a shroud boundary cell must take a frame, got {other:?}"),
        }
    }

    #[test]
    #[ignore = "requires GPU; the A plane's composition"]
    fn a_fog_generation_that_changes_no_cell_in_view_keeps_the_drawn_plane() {
        let gpu = crate::render::terrain_draw_gpu_tests::Gpu::new();
        let owner = intern::test_intern("Americans");

        let frames: Vec<Vec<u8>> = (0..48u8).map(|frame| vec![frame; 60 * 30]).collect();
        let size = [320, 200];
        let new_source = || {
            ShroudBuffer::new(
                &gpu.device,
                &gpu.queue,
                size,
                [32, 32],
                frames.clone(),
                [60, 30],
                SHROUD_EDGE_LUT,
            )
        };

        let rebuild = |source: &mut ShroudBuffer, fog: &FogState| {
            source.rebuild_submitted(
                &gpu.device,
                &gpu.queue,
                fog,
                owner,
                -190.0,
                410.0,
                size[0],
                size[1],
                1.0,
                None,
                FogDrawOptions::default(),
            )
        };
        let mut fog = FogState::new(32, 32);
        for ry in 14..=18 {
            for rx in 14..=18 {
                fog.mark_visible_for_owner(owner, rx, ry);
            }
        }
        let plane = |source: &ShroudBuffer| {
            source
                .read_plane(&gpu.device, &gpu.queue, [0, 0], size)
                .unwrap()
        };
        let mut source = new_source();
        assert!(rebuild(&mut source, &fog));
        let drawn = plane(&source);

        fog.mark_visible_for_owner(owner, 31, 0);
        fog.bump_view_generation();
        assert!(!rebuild(&mut source, &fog), "the change is out of view");
        assert_eq!(plane(&source), drawn);

        fog.mark_visible_for_owner(owner, 19, 16);
        fog.bump_view_generation();
        assert!(rebuild(&mut source, &fog));
        assert_ne!(plane(&source), drawn);
        let mut fresh = new_source();
        assert!(rebuild(&mut fresh, &fog));
        assert_eq!(plane(&source), plane(&fresh));
    }

    #[test]
    #[ignore = "requires GPU; glow A rescaling and its redraw"]
    fn a_glow_rescales_a_under_frame_zero_and_redraws_when_it_changes() {
        let gpu = crate::render::terrain_draw_gpu_tests::Gpu::new();
        let owner = intern::test_intern("Americans");
        let size = [64, 32];
        let mut source = ShroudBuffer::new(
            &gpu.device,
            &gpu.queue,
            size,
            [32, 32],
            Vec::new(),
            [60, 30],
            SHROUD_EDGE_LUT,
        );
        let fog = FogState::new(32, 32);
        let rebuild = |source: &mut ShroudBuffer| {
            source.rebuild_submitted(
                &gpu.device,
                &gpu.queue,
                &fog,
                owner,
                100.0,
                50.0,
                size[0],
                size[1],
                1.0,
                None,
                FogDrawOptions::default(),
            )
        };
        assert!(rebuild(&mut source));
        let image = std::sync::Arc::new(crate::rules::alpha_image_assets::AlphaImage::for_test(
            [3, 4],
            [1, 1, 3, 2],
            vec![255, 254, 0, 9, 9, 9],
        ));

        let glow = || AlphaShapeDraw {
            origin: [98, 80],
            image: image.clone(),
            frame: 0,
        };
        source.set_alpha_shapes([glow()]);
        assert!(rebuild(&mut source));
        let a = |x: f32, y: f32| {
            source.read_world(&gpu.device, &gpu.queue, 100.0 + x, 50.0 + y, 100.0, 50.0)
        };
        assert_eq!(
            [a(0.0, 31.0), a(1.0, 31.0), a(2.0, 31.0), a(0.0, 30.0)],
            [Some(254), Some(0), Some(NEUTRAL), Some(NEUTRAL)]
        );

        source.set_alpha_shapes([glow()]);
        assert!(!rebuild(&mut source));
        source.set_alpha_shapes([]);
        assert!(rebuild(&mut source));
        assert_eq!(
            source.read_world(&gpu.device, &gpu.queue, 100.0, 81.0, 100.0, 50.0),
            Some(NEUTRAL)
        );
    }
}

pub fn extract_shp_brightness(shp: &crate::assets::shp_file::ShpFile) -> (Vec<Vec<u8>>, u32, u32) {
    let canvas_w = shp.width as u32;
    let canvas_h = shp.height as u32;
    let canvas_size = (canvas_w * canvas_h) as usize;
    let mut all_frames: Vec<Vec<u8>> = Vec::with_capacity(shp.frames.len());

    for frame in &shp.frames {

        let mut buf = vec![TRANSPARENT; canvas_size];
        let fw = frame.frame_width as u32;
        let fh = frame.frame_height as u32;
        let fx = frame.frame_x as u32;
        let fy = frame.frame_y as u32;

        for row in 0..fh {
            for col in 0..fw {
                let src = (row * fw + col) as usize;
                let pixel = frame.pixels[src];
                let dx = fx + col;
                let dy = fy + row;
                if dx < canvas_w && dy < canvas_h {
                    buf[(dy * canvas_w + dx) as usize] = pixel;
                }
            }
        }
        all_frames.push(buf);
    }

    (all_frames, canvas_w, canvas_h)
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SourceUniform {
    origin: [f32; 2],
    enabled: u32,
    fog_strength_milli: u32,
}
impl SourceUniform {
    fn new(origin: [f32; 2], enabled: bool, fog_strength_milli: u32) -> Self {
        Self {
            origin,
            enabled: u32::from(enabled),
            fog_strength_milli,
        }
    }
}
fn source_uniform(
    device: &wgpu::Device,
    origin: [f32; 2],
    enabled: bool,
    fog_strength_milli: u32,
) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("Tactical A source origin"),
        contents: bytemuck::bytes_of(&SourceUniform::new(origin, enabled, fog_strength_milli)),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
    })
}

pub(crate) fn neutral_gpu_source(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
) -> (wgpu::TextureView, wgpu::Buffer) {
    let texture = create_plane_texture(
        device,
        "Neutral tactical A",
        [1, 1],
        wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
    );
    crate::render::atlas_growth::write_texels(queue, &texture, [0, 0], [1, 1], 1, &[NEUTRAL]);
    (
        texture.create_view(&Default::default()),
        source_uniform(device, [0.0; 2], false, 1000),
    )
}

#[cfg(all(test, tests_render_s_z))]
#[path = "shroud_native_tests.rs"]
mod native_tests;
