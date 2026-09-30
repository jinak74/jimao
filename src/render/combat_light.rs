use wgpu::util::DeviceExt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CombatLightDrawRecord {
    pub coord: crate::sim::projectile::ProjectileCoord,
    pub surface_index: i32,
    pub flags: u32,
}
use crate::render::batch::CameraUniform;
use crate::render::gpu::GpuContext;

const SHADER: &str = include_str!("combat_light.wgsl");
const MASK_WIDTH: u32 = 256;
const MASK_HEIGHT: u32 = 128;
const NORMAL_MASK_LAYER_COUNT: u32 = 64;
const MASK_LAYER_COUNT: u32 = 74;

const PASS_LIGHTS: usize = 64;

const PASS_WINDOW: u64 = (PASS_LIGHTS * std::mem::size_of::<PassLight>()) as u64;

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct PassLight {
    center: [i32; 2],
    surface_index: u32,
    flags: u32,

    earlier: [u32; 2],
    pad: [u32; 2],
}

struct CompositionTargets {
    texture: wgpu::Texture,
    render_view: wgpu::TextureView,
    encoded_view: wgpu::TextureView,
    scratch_texture: wgpu::Texture,

    _scratch_encoded_view: wgpu::TextureView,
    scene_bind_group: wgpu::BindGroup,
    width: u32,
    height: u32,
}

pub(crate) struct CombatLightRenderer {
    pipeline: wgpu::RenderPipeline,
    camera_buffer: wgpu::Buffer,
    camera_bind_group: wgpu::BindGroup,
    mask_bind_group: wgpu::BindGroup,
    mask_texture: wgpu::Texture,
    spotlight_radius: Option<i32>,
    scene_bind_group_layout: wgpu::BindGroupLayout,

    pass_lights: super::uniform_windows::UniformWindows,

    prepared_indices: Vec<Option<u32>>,
    instances: Vec<PassLight>,

    copy_bounds: Vec<[u32; 4]>,
    surface_format: wgpu::TextureFormat,
    encoded_format: wgpu::TextureFormat,
    targets: CompositionTargets,
}

impl CombatLightRenderer {
    pub(crate) fn new(gpu: &GpuContext) -> Self {
        Self::new_with_device(&gpu.device, &gpu.queue, gpu.surface_format)
    }

    pub(crate) fn new_with_device(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        surface_format: wgpu::TextureFormat,
    ) -> Self {
        let encoded_format = super::webgl::encoded_format(device, surface_format);
        let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Combat Light Camera Layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let camera_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Combat Light Camera"),
            contents: &super::webgl::uniform_bytes(
                device,
                bytemuck::bytes_of(&CameraUniform {
                    screen_size: [1.0, 1.0],
                    camera_pos: [0.0, 0.0],
                    zoom: 1.0,
                    world_origin_y: 0.0,
                    world_height: 1.0,
                    _pad: 0.0,

                    native_z_origin_y: 0.0,
                    native_z_pan: 0.0,
                }),
            ),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let camera_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Combat Light Camera Bind Group"),
            layout: &camera_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: camera_buffer.as_entire_binding(),
            }],
        });

        let scene_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Combat Light Scene Layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                }],
            });
        let mask_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Combat Light Native Mask Layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Uint,
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let mask_texture = create_native_mask_texture(device, queue);
        let mask_view = mask_texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("Combat Light Native Mask Array View"),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let mask_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Combat Light Native Mask Bind Group"),
            layout: &mask_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&mask_view),
            }],
        });

        let pass_lights = super::uniform_windows::UniformWindows::new(
            device,
            queue,
            "Combat Light Pass Lights",
            0,
            wgpu::ShaderStages::VERTEX_FRAGMENT,
            PASS_WINDOW,
            16,
        );
        let source =
            super::webgl::camera_source(device, shader_source(super::gpu::webgl_fallback(device)));

        let shader = super::gpu::bounded_loop_module(
            device,
            wgpu::ShaderModuleDescriptor {
                label: Some("Combat Light Exact RGB565 Shader"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            },
        );
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Combat Light Exact RGB565 Pipeline Layout"),
            bind_group_layouts: &[
                Some(&camera_layout),
                Some(&scene_bind_group_layout),
                Some(&mask_layout),
                Some(pass_lights.layout()),
            ],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Combat Light Exact RGB565 Pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: encoded_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });

        let targets = create_composition_targets(
            device,
            &scene_bind_group_layout,
            surface_format,
            encoded_format,
            1,
            1,
        );
        Self {
            pipeline,
            camera_buffer,
            camera_bind_group,
            mask_bind_group,
            mask_texture,
            spotlight_radius: None,
            scene_bind_group_layout,
            pass_lights,
            prepared_indices: Vec::new(),
            instances: Vec::new(),
            copy_bounds: Vec::new(),
            surface_format,
            encoded_format,
            targets,
        }
    }

    pub(crate) fn set_spotlight_radius(&mut self, queue: &wgpu::Queue, radius: i32) {
        if self.spotlight_radius == Some(radius) {
            return;
        }
        let mut masks = Vec::with_capacity((MASK_WIDTH * MASK_HEIGHT * 10) as usize);
        for stage in 80..=89 {
            masks.extend(
                crate::render::building_light::generate_type16_mask(radius, stage).unwrap(),
            );
        }
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.mask_texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x: 0, y: 0, z: 64 },
                aspect: wgpu::TextureAspect::All,
            },
            &masks,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(MASK_WIDTH),
                rows_per_image: Some(MASK_HEIGHT),
            },
            wgpu::Extent3d {
                width: MASK_WIDTH,
                height: MASK_HEIGHT,
                depth_or_array_layers: 10,
            },
        );
        self.spotlight_radius = Some(radius);
    }

    pub(crate) fn prepare(
        &mut self,
        gpu: &GpuContext,
        records: &[CombatLightDrawRecord],
        screen_size: [f32; 2],
        camera_pos: [f32; 2],
        zoom: f32,
    ) {
        self.prepare_with_device(
            &gpu.device,
            &gpu.queue,
            records,
            screen_size,
            camera_pos,
            zoom,
        );
    }

    pub(crate) fn prepare_with_device(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        records: &[CombatLightDrawRecord],
        screen_size: [f32; 2],
        camera_pos: [f32; 2],
        zoom: f32,
    ) {
        let width = screen_size[0].max(1.0) as u32;
        let height = screen_size[1].max(1.0) as u32;
        if self.targets.width != width || self.targets.height != height {
            self.targets = create_composition_targets(
                device,
                &self.scene_bind_group_layout,
                self.surface_format,
                self.encoded_format,
                width,
                height,
            );
        }
        let camera = CameraUniform {
            screen_size,
            camera_pos,
            zoom,
            world_origin_y: 0.0,
            world_height: 1.0,
            _pad: 0.0,

            native_z_origin_y: 0.0,
            native_z_pan: 0.0,
        };
        queue.write_buffer(&self.camera_buffer, 0, bytemuck::bytes_of(&camera));
        self.prepared_indices.clear();
        self.instances.clear();
        self.copy_bounds.clear();
        for record in records {

            if !(0..MASK_LAYER_COUNT as i32).contains(&record.surface_index) {
                self.prepared_indices.push(None);
                continue;
            }
            self.prepared_indices
                .push(Some(self.instances.len() as u32));
            let instance = PassLight {
                center: project_combat_light_anchor(record.coord),
                surface_index: record.surface_index as u32,
                flags: record.flags,
                earlier: [0; 2],
                pad: [0; 2],
            };
            self.copy_bounds
                .push(light_copy_bounds(instance.center, &camera, [width, height]));
            self.instances.push(instance);
        }

        self.pass_lights.begin_frame();
    }

    pub(crate) fn composition_view(&self) -> wgpu::TextureView {
        self.targets.render_view.clone()
    }

    pub(crate) fn composition_texture(&self) -> &wgpu::Texture {
        &self.targets.texture
    }

    pub(crate) fn footprint(&self, record: usize, tactical: [u32; 4]) -> Option<[u32; 4]> {
        let index = (*self
            .prepared_indices
            .get(record)
            .expect("light draw references this frame's prepared record"))?;
        let [left, top, right, bottom] = self.copy_bounds[index as usize];
        let left = left.max(tactical[0]);
        let top = top.max(tactical[1]);
        let right = right.min(tactical[0].saturating_add(tactical[2]));
        let bottom = bottom.min(tactical[1].saturating_add(tactical[3]));
        (left < right && top < bottom).then(|| [left, top, right - left, bottom - top])
    }

    pub(crate) fn draw_records(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        tactical: [u32; 4],
        records: &[usize],
    ) -> usize {
        let mut batch = Vec::with_capacity(PASS_LIGHTS.min(records.len()));
        let mut passes = 0;
        for &record in records {
            let Some(footprint) = self.footprint(record, tactical) else {
                continue;
            };
            let Some(index) = self.prepared_indices[record] else {
                continue;
            };
            batch.push((index as usize, footprint));
            if batch.len() == PASS_LIGHTS {
                passes += self.draw_light_pass(encoder, tactical, &batch);
                batch.clear();
            }
        }
        if !batch.is_empty() {
            passes += self.draw_light_pass(encoder, tactical, &batch);
        }
        passes
    }

    fn draw_light_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        tactical: [u32; 4],
        chunk: &[(usize, [u32; 4])],
    ) -> usize {
        let mut lights = Vec::with_capacity(chunk.len());
        for (ordinal, &(index, [left, top, width, height])) in chunk.iter().enumerate() {

                let origin = wgpu::Origin3d {
                    x: left,
                    y: top,
                    z: 0,
                };
                encoder.copy_texture_to_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &self.targets.texture,
                        mip_level: 0,
                        origin,
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::TexelCopyTextureInfo {
                        texture: &self.targets.scratch_texture,
                        mip_level: 0,
                        origin,
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                );
                let mut earlier = 0_u64;
                for (bit, &(_, other)) in chunk[..ordinal].iter().enumerate() {
                    if intersects([left, top, width, height], other) {
                        earlier |= 1 << bit;
                    }
                }
                lights.push(PassLight {
                    earlier: [earlier as u32, (earlier >> 32) as u32],
                    ..self.instances[index]
                });
            }
            let (bind_group, offset) = self.pass_lights.write(bytemuck::cast_slice(&lights));
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Combat Light Native Surface Edit"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.targets.encoded_view,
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
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            pass.set_bind_group(1, &self.targets.scene_bind_group, &[]);
            pass.set_bind_group(2, &self.mask_bind_group, &[]);
            pass.set_bind_group(3, &bind_group, &[offset]);
            pass.set_scissor_rect(tactical[0], tactical[1], tactical[2], tactical[3]);

        pass.draw(0..6, 0..lights.len() as u32);
        1
    }
}

fn intersects(a: [u32; 4], b: [u32; 4]) -> bool {
    a[0] < b[0] + b[2] && b[0] < a[0] + a[2] && a[1] < b[1] + b[3] && b[1] < a[1] + a[3]
}

fn light_copy_bounds(center: [i32; 2], camera: &CameraUniform, target: [u32; 2]) -> [u32; 4] {
    let full = [0, 0, target[0], target[1]];

    const LIMIT: f32 = 65_536.0;
    if target.iter().any(|&extent| extent > LIMIT as u32)
        || camera.screen_size != target.map(|extent| extent as f32)
        || center
            .iter()
            .any(|&value| value.unsigned_abs() > LIMIT as u32)
        || camera
            .camera_pos
            .iter()
            .any(|value| !value.is_finite() || value.abs() > LIMIT)
        || !(1.0 / 16.0..=16.0).contains(&camera.zoom)
    {
        return full;
    }
    let mut bounds = full;
    for axis in 0..2 {
        let center = f64::from(center[axis]);
        let camera_pos = f64::from(camera.camera_pos[axis]);
        let zoom = f64::from(camera.zoom);
        let half = f64::from([MASK_WIDTH, MASK_HEIGHT][axis]) / 2.0 * zoom;
        let extent = f64::from(target[axis]);
        let screen_center = (center - camera_pos) * zoom;

        let magnitude = (center.abs() + camera_pos.abs()) * zoom + half + extent;
        let margin = magnitude * f64::from(f32::EPSILON) * 64.0 + 2.0;

        bounds[axis] = (screen_center - half - margin).floor().clamp(0.0, extent) as u32;
        bounds[axis + 2] = (screen_center + half + margin).ceil().clamp(0.0, extent) as u32;
    }
    bounds
}

fn project_combat_light_anchor(coord: crate::sim::projectile::ProjectileCoord) -> [i32; 2] {
    let (planar_x, planar_y) =
        crate::render::tactical_compat::project_native_planar(coord.x, coord.y);
    [
        planar_x,
        planar_y
            .wrapping_sub(crate::util::native_x87::adjust_for_z_standard(coord.z))
            .wrapping_add(15),
    ]
}

pub(crate) fn shader_source(webgl: bool) -> String {
    if webgl {
        super::webgl::encoded_shader(
            SHADER,
            &[
                (
                    "textureLoad(scene, vec2i(input.position.xy), 0)",
                    "fallback_load_encoded(textureLoad(scene, vec2i(input.position.xy), 0))",
                ),
                (
                    "return vec4f(transformed) / 255.0;",
                    "return fallback_store_encoded(vec4f(transformed) / 255.0);",
                ),
            ],
        )
    } else {
        SHADER.to_owned()
    }
}

fn create_composition_targets(
    device: &wgpu::Device,
    scene_layout: &wgpu::BindGroupLayout,
    surface_format: wgpu::TextureFormat,
    encoded_format: wgpu::TextureFormat,
    width: u32,
    height: u32,
) -> CompositionTargets {
    let extent = wgpu::Extent3d {
        width: width.max(1),
        height: height.max(1),
        depth_or_array_layers: 1,
    };
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Combat Light Tactical Composition Surface"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: surface_format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[encoded_format],
    });
    let render_view = texture.create_view(&wgpu::TextureViewDescriptor {
        label: Some("Combat Light Tactical sRGB Render View"),
        format: Some(surface_format),
        usage: Some(wgpu::TextureUsages::RENDER_ATTACHMENT),
        ..Default::default()
    });
    let encoded_view = texture.create_view(&wgpu::TextureViewDescriptor {
        label: Some("Combat Light Tactical Encoded View"),
        format: Some(encoded_format),
        usage: Some(wgpu::TextureUsages::RENDER_ATTACHMENT),
        ..Default::default()
    });
    let scratch_texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Combat Light Destination Snapshot"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: surface_format,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[encoded_format],
    });
    let scratch_encoded_view = scratch_texture.create_view(&wgpu::TextureViewDescriptor {
        label: Some("Combat Light Destination Encoded Sampling View"),
        format: Some(encoded_format),
        usage: Some(wgpu::TextureUsages::TEXTURE_BINDING),
        ..Default::default()
    });
    let scene_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Combat Light Destination Snapshot Bind Group"),
        layout: scene_layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(&scratch_encoded_view),
        }],
    });
    CompositionTargets {
        texture,
        render_view,
        encoded_view,
        scratch_texture,
        _scratch_encoded_view: scratch_encoded_view,
        scene_bind_group,
        width: extent.width,
        height: extent.height,
    }
}

fn create_native_mask_texture(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::Texture {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("Combat Light Native 64-Surface Mask Array"),
        size: wgpu::Extent3d {
            width: MASK_WIDTH,
            height: MASK_HEIGHT,
            depth_or_array_layers: MASK_LAYER_COUNT,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Uint,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let masks = build_native_mask_atlas();
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &masks,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(MASK_WIDTH),
            rows_per_image: Some(MASK_HEIGHT),
        },
        wgpu::Extent3d {
            width: MASK_WIDTH,
            height: MASK_HEIGHT,
            depth_or_array_layers: NORMAL_MASK_LAYER_COUNT,
        },
    );
    texture
}

fn build_native_mask_atlas() -> Vec<u8> {
    const SOURCE_HEIGHT: usize = 256;
    let mut atlas =
        vec![0; MASK_WIDTH as usize * MASK_HEIGHT as usize * NORMAL_MASK_LAYER_COUNT as usize];
    let mut source = vec![0; MASK_WIDTH as usize * SOURCE_HEIGHT];
    let layer_stride = MASK_WIDTH as usize * MASK_HEIGHT as usize;
    for layer in 0..NORMAL_MASK_LAYER_COUNT as usize {
        source.fill(0);
        let mut radius = (layer as i32) * 2 + 1;
        let mut intensity: u8 = 12;
        while radius > 0 {
            fill_midpoint_circle(&mut source, radius, intensity);
            radius -= 2;
            intensity = intensity.saturating_add(4);
        }
        let layer_start = layer * layer_stride;
        for destination_y in 0..MASK_HEIGHT as usize {
            let source_start = destination_y * 2 * MASK_WIDTH as usize;
            let destination_start = layer_start + destination_y * MASK_WIDTH as usize;
            atlas[destination_start..destination_start + MASK_WIDTH as usize]
                .copy_from_slice(&source[source_start..source_start + MASK_WIDTH as usize]);
        }
    }
    atlas
}

pub(crate) fn fill_midpoint_circle(surface: &mut [u8], radius: i32, intensity: u8) {
    let mut x = 0;
    let mut y = radius;
    let mut decision = 3 - radius * 2;
    while y >= x {
        draw_span(surface, 128 + x, 128 - y, 128 + y, intensity);
        draw_span(surface, 128 + y, 128 - x, 128 + x, intensity);
        draw_span(surface, 128 - x, 128 - y, 128 + y, intensity);
        draw_span(surface, 128 - y, 128 - x, 128 + x, intensity);
        if decision < 0 {
            decision += 4 * x + 6;
        } else {
            decision += 4 * (x - y) + 10;
            y -= 1;
        }
        x += 1;
    }
}

fn draw_span(surface: &mut [u8], y: i32, x0: i32, x1: i32, intensity: u8) {

    if !(0..256).contains(&y) {
        return;
    }
    let left = x0.min(x1).max(0);
    let right = x0.max(x1).min(255);
    if left <= right {
        surface[y as usize * 256 + left as usize..=y as usize * 256 + right as usize]
            .fill(intensity);
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;



    #[test]
    #[ignore = "requires GPU; bounded destination copies against full-current scratch through the same light raster"]
    fn bounded_light_copies_match_full_current_scratch() {
        use crate::render::terrain_draw_gpu_tests::{Gpu, encoded};

        let gpu = Gpu::new();
        let base = CombatLightDrawRecord {
            coord: crate::sim::projectile::ProjectileCoord::new(1024, 768, 128),
            surface_index: 63,
            flags: 1,
        };
        let anchor = project_combat_light_anchor(base.coord).map(|value| value as f32);
        let cases = [
            (
                "fractional",
                [512_u32, 256],
                [180.375_f32, 125.625],
                1.25_f32,
                [7, 5, 490, 240],
                true,
            ),
            (
                "negative_partial",
                [512, 256],
                [-40.25, 8.125],
                0.75,
                [0, 0, 120, 90],
                true,
            ),
            (
                "resized_partial",
                [333, 219],
                [330.625, 209.375],
                2.375,
                [19, 11, 314, 208],
                true,
            ),
            (
                "offscreen",
                [333, 219],
                [-400.25, -200.375],
                0.625,
                [0, 0, 333, 219],
                false,
            ),
            (
                "scissored_overlap",
                [512, 256],
                [200.125, 130.875],
                1.875,
                [85, 30, 190, 150],
                true,
            ),

            (
                "fallback",
                [512, 256],
                [180.375, 125.625],
                1.0 / 32.0,
                [7, 5, 490, 240],
                true,
            ),
        ];
        for format in [
            wgpu::TextureFormat::Bgra8UnormSrgb,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        ] {

            let mut renderers = std::array::from_fn::<_, 2, _>(|_| {
                CombatLightRenderer::new_with_device(&gpu.device, &gpu.queue, format)
            });
            for (case, &(name, size, screen_center, zoom, tactical, visible)) in
                cases.iter().enumerate()
            {
                let camera = std::array::from_fn(|axis| anchor[axis] - screen_center[axis] / zoom);
                let mut records = vec![
                    CombatLightDrawRecord {
                        surface_index: -1,
                        ..base
                    },
                    base,
                    CombatLightDrawRecord {
                        coord: crate::sim::projectile::ProjectileCoord::new(1152, 768, 128),
                        flags: 0,
                        ..base
                    },
                    CombatLightDrawRecord {
                        surface_index: 74,
                        ..base
                    },
                    CombatLightDrawRecord {
                        coord: crate::sim::projectile::ProjectileCoord::new(1024, 832, 128),
                        surface_index: 24,
                        flags: 6,
                    },
                    CombatLightDrawRecord {
                        coord: crate::sim::projectile::ProjectileCoord::new(33792, 768, 128),
                        ..base
                    },
                ];
                if case % 2 == 1 {
                    records.pop();
                    records.rotate_left(1);
                }
                let initial: Vec<u8> = (0..size[1])
                    .flat_map(|y| {
                        (0..size[0]).flat_map(move |x| {
                            let word = 0x5269_u16.wrapping_add(((x * 17 + y * 31) & 0x0fff) as u16);
                            let mut pixel = encoded(word, format);
                            pixel[3] = (128 + ((x + y) & 127)) as u8;
                            pixel
                        })
                    })
                    .collect();
                let stale = [251_u8, 3, 157, 37].repeat((size[0] * size[1]) as usize);
                for renderer in &mut renderers {
                    renderer.prepare_with_device(
                        &gpu.device,
                        &gpu.queue,
                        &records,
                        size.map(|value| value as f32),
                        camera,
                        zoom,
                    );
                    for (texture, bytes) in [
                        (renderer.composition_texture(), &initial),
                        (&renderer.targets.scratch_texture, &stale),
                    ] {
                        gpu.queue.write_texture(
                            wgpu::TexelCopyTextureInfo {
                                texture,
                                mip_level: 0,
                                origin: wgpu::Origin3d::ZERO,
                                aspect: wgpu::TextureAspect::All,
                            },
                            bytes,
                            wgpu::TexelCopyBufferLayout {
                                offset: 0,
                                bytes_per_row: Some(size[0] * 4),
                                rows_per_image: Some(size[1]),
                            },
                            texture.size(),
                        );
                    }
                }
                let mut encoder = gpu.device.create_command_encoder(&Default::default());
                let mut reads = Vec::with_capacity(records.len());
                for (record, light) in records.iter().enumerate() {
                    for (variant, renderer) in renderers.iter().enumerate() {
                        if variant == 1 {

                            encoder.copy_texture_to_texture(
                                wgpu::TexelCopyTextureInfo {
                                    texture: renderer.composition_texture(),
                                    mip_level: 0,
                                    origin: wgpu::Origin3d::ZERO,
                                    aspect: wgpu::TextureAspect::All,
                                },
                                wgpu::TexelCopyTextureInfo {
                                    texture: &renderer.targets.scratch_texture,
                                    mip_level: 0,
                                    origin: wgpu::Origin3d::ZERO,
                                    aspect: wgpu::TextureAspect::All,
                                },
                                renderer.composition_texture().size(),
                            );
                        }

                        assert_eq!(
                            renderer.draw_records(&mut encoder, tactical, &[record]),
                            usize::from(
                                (0..64).contains(&light.surface_index)
                                    && visible
                                    && light.coord.x < 4096
                            ),
                            "{name} {format:?} logical{record}"
                        );
                        reads.push(gpu.read(&mut encoder, renderer.composition_texture()));
                    }
                }
                let output = gpu.finish(encoder, &reads, size);
                let mut previous = &initial;
                let mut changed_draws = 0;
                for (record, pair) in output.chunks_exact(2).enumerate() {
                    assert_eq!(
                        pair[0].iter().zip(&pair[1]).position(|(a, b)| a != b),
                        None,
                        "{name} {format:?} logical{record}: bounded/full-scratch byte"
                    );
                    changed_draws += usize::from(previous != &pair[1]);
                    previous = &pair[1];
                }
                if visible {
                    assert!(
                        changed_draws >= 2,
                        "{name} must exercise sequential overlapping edits"
                    );
                } else {
                    assert_eq!(changed_draws, 0, "offscreen records change no pixel");
                }
            }
        }
    }

    #[test]
    #[ignore = "requires GPU; overlapping lights drawn by one call against one call each"]
    fn overlapping_lights_in_one_call_match_one_call_each() {
        use crate::render::terrain_draw_gpu_tests::{Gpu, encoded};

        let gpu = Gpu::new();
        let format = wgpu::TextureFormat::Bgra8UnormSrgb;
        let size = [512_u32, 256];
        let tactical = [7, 5, 490, 240];

        let records: Vec<_> = (0..70)
            .map(|light: i32| CombatLightDrawRecord {
                coord: crate::sim::projectile::ProjectileCoord::new(
                    1024 + 7 * light,
                    768 + 3 * light,
                    128,
                ),
                surface_index: (light * 37) % 64,
                flags: [0, 1, 6, 8][light as usize % 4],
            })
            .collect();
        let all: Vec<_> = (0..records.len()).collect();
        let anchor = project_combat_light_anchor(records[0].coord).map(|value| value as f32);
        let initial: Vec<u8> = (0..size[1])
            .flat_map(|y| {
                (0..size[0]).flat_map(move |x| {
                    encoded(
                        0x5269_u16.wrapping_add(((x * 17 + y * 31) & 0x0fff) as u16),
                        format,
                    )
                })
            })
            .collect();
        for (zoom, offset) in [(1.0_f32, [256.0_f32, 128.0]), (1.25, [180.375, 125.625])] {
            let camera = std::array::from_fn(|axis| anchor[axis] - offset[axis] / zoom);
            let mut renderers = std::array::from_fn::<_, 2, _>(|_| {
                CombatLightRenderer::new_with_device(&gpu.device, &gpu.queue, format)
            });
            for renderer in &mut renderers {
                renderer.prepare_with_device(
                    &gpu.device,
                    &gpu.queue,
                    &records,
                    size.map(|value| value as f32),
                    camera,
                    zoom,
                );
                gpu.queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: renderer.composition_texture(),
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    &initial,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(size[0] * 4),
                        rows_per_image: Some(size[1]),
                    },
                    renderer.composition_texture().size(),
                );
            }
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            let [each, together] = &renderers;
            let each_passes: usize = all
                .iter()
                .map(|&record| each.draw_records(&mut encoder, tactical, &[record]))
                .sum();
            assert_eq!(
                each_passes,
                records.len(),
                "zoom {zoom}: every light is visible"
            );
            assert_eq!(
                together.draw_records(&mut encoder, tactical, &all),
                2,
                "zoom {zoom}"
            );
            let reads = [
                gpu.read(&mut encoder, each.composition_texture()),
                gpu.read(&mut encoder, together.composition_texture()),
            ];
            let output = gpu.finish(encoder, &reads, size);
            assert_ne!(output[0], initial, "zoom {zoom}: the lights edit pixels");
            assert_eq!(
                output[0].iter().zip(&output[1]).position(|(a, b)| a != b),
                None,
                "zoom {zoom}: one call equals one call per light"
            );
        }
    }

    fn native_channel(destination: u8, mask: u8, flags: u32, disable_bit: u32) -> u8 {
        let quantized = if disable_bit == 4 {
            destination & 0xfc
        } else {
            destination & 0xf8
        };
        let transformed = if flags & 1 != 0 {
            ((u16::from(quantized) * (256 - u16::from(mask))) >> 8) as u8
        } else if flags & disable_bit != 0 {
            quantized
        } else {
            ((u16::from(quantized) * (256 + u16::from(mask))) >> 8).min(255) as u8
        };
        if disable_bit == 4 {
            transformed & 0xfc
        } else {
            transformed & 0xf8
        }
    }

    fn cpu_draw_native_light(
        coord: crate::sim::projectile::ProjectileCoord,
        surface_index: usize,
        flags: u32,
        camera: [i32; 2],
        zoom: i32,
        size: [usize; 2],
        background: [u8; 3],
    ) -> ([i32; 2], Option<[i32; 4]>, Vec<[u8; 3]>) {
        let anchor = project_combat_light_anchor(coord);
        let top_left = [
            (anchor[0] - camera[0]) * zoom - MASK_WIDTH as i32 / 2,
            (anchor[1] - camera[1]) * zoom - MASK_HEIGHT as i32 / 2,
        ];
        let masks = build_native_mask_atlas();
        let layer_stride = MASK_WIDTH as usize * MASK_HEIGHT as usize;
        let layer = &masks[surface_index * layer_stride..(surface_index + 1) * layer_stride];
        let mut pixels = vec![background; size[0] * size[1]];
        let mut bounds: Option<[i32; 4]> = None;
        for local_y in 0..MASK_HEIGHT as usize {
            for local_x in 0..MASK_WIDTH as usize {
                let mask = layer[local_y * MASK_WIDTH as usize + local_x];
                if mask == 0 {
                    continue;
                }
                let x = top_left[0] + local_x as i32;
                let y = top_left[1] + local_y as i32;
                if x < 0 || y < 0 || x >= size[0] as i32 || y >= size[1] as i32 {
                    continue;
                }
                pixels[y as usize * size[0] + x as usize] = [
                    native_channel(background[0], mask, flags, 2),
                    native_channel(background[1], mask, flags, 4),
                    native_channel(background[2], mask, flags, 8),
                ];
                bounds = Some(match bounds {
                    None => [x, y, x, y],
                    Some([left, top, right, bottom]) => {
                        [left.min(x), top.min(y), right.max(x), bottom.max(y)]
                    }
                });
            }
        }
        (anchor, bounds, pixels)
    }

    #[test]
    fn gsi_04_07_invulnerability_light_projection_truncates_before_full_rectangle_draw() {
        let width = 320;
        let (anchor, bounds, pixels) = cpu_draw_native_light(
            crate::sim::projectile::ProjectileCoord::new(255, 0, 0),
            63,
            1,
            [0, 0],
            1,
            [width, 200],
            [160, 160, 160],
        );

        assert_eq!(anchor, [29, 29]);
        assert_eq!(bounds, Some([0, 0, 156, 92]));
        assert_eq!(pixels[29 * width + 29], [0, 0, 0]);
        assert_eq!(pixels[29 * width + 156], [152, 152, 152]);
        assert_eq!(pixels[29 * width + 157], [160, 160, 160]);
    }

    #[test]
    fn gsi_04_07_invulnerability_light_masks_use_native_midpoint_surfaces() {
        let atlas = build_native_mask_atlas();
        let stride = MASK_WIDTH as usize * MASK_HEIGHT as usize;
        assert_eq!(atlas.len(), stride * 64);

        let layer0 = &atlas[..stride];
        assert_eq!(layer0[64 * 256 + 128], 12);
        assert_eq!(layer0[64 * 256 + 127], 12);
        assert_eq!(layer0[63 * 256 + 128], 0);

        let layer63 = &atlas[63 * stride..64 * stride];
        assert_eq!(layer63[64 * 256 + 128], 255);
        assert_eq!(layer63[64 * 256 + 1], 12);
        assert_eq!(layer63[64 * 256], 0);
        assert_eq!(layer63[0], 0);
    }

    #[test]
    fn gsi_04_07_invulnerability_light_ic_darkens_and_force_shield_only_brightens_blue() {
        assert_eq!(native_channel(160, 64, 1, 2), 120);
        assert_eq!(native_channel(160, 64, 1, 4), 120);
        assert_eq!(native_channel(160, 64, 1, 8), 120);
        assert_eq!(native_channel(160, 64, 6, 2), 160);
        assert_eq!(native_channel(160, 64, 6, 4), 160);
        assert_eq!(native_channel(160, 64, 6, 8), 200);
    }
}
