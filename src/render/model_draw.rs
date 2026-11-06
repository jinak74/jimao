use std::collections::HashMap;
use std::sync::Arc;

use glam::{Mat3, Mat4, Vec3, Vec4};
use wgpu::util::DeviceExt;

use crate::assets::asset_manager::AssetManager;
use crate::assets::model_file::{AlphaMode, Model, ModelBounds, ModelPart, TextureRef};
use crate::render::atlas_growth::ShelfCursor;
use crate::render::batch::BatchRenderer;
use crate::render::picture_atlas::{LIT_INDEX, UNLIT_INDEX};
use crate::render::shroud_buffer::{layout_entry, texture_entry};
use crate::render::sprite_atlas::SpriteAtlas;
use crate::rules::voxel_asset_catalog::DeclaredModel;

const PAGE_START: u32 = 1024;

const MAX_SCALED_SIDE: u32 = 4096;

const SCALE_STEPS: f32 = 4.0;

const SHRINK_FRAMES: u32 = 600;

const DEPTH_SPAN: f32 = 4096.0;

const DRAW_SIZE: u64 = 640;

const SHADOW_LIGHT_X_BITS: u32 = 0x403f_fff1;

const VERTEX_FLOATS: usize = 12;

const _: () = assert!(
    LIT_INDEX == 1 && UNLIT_INDEX == 240,
    "model_draw.wgsl writes these"
);

pub(crate) struct ModelPose {
    pub model: Arc<DeclaredModel>,

    pub matrices: [Mat4; 3],

    pub gun: Option<u32>,

    pub ramp: Option<[[u8; 3]; 16]>,

    pub frames: [u32; 2],
    pub light: ModelLight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ModelLight {
    Unit,

    Diffuse,
}

pub(crate) struct ModelShadow {
    pub model: Arc<DeclaredModel>,

    pub matrix: Mat4,

    pub considered_aircraft: bool,

    pub nodes: ModelNodes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ModelNodes {
    Unit,

    BuildingGuns { turret: bool },

    MeshNode(usize),

    Part(ModelPart),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ModelImage {
    pub page: usize,

    pub uv_origin: [f32; 2],
    pub uv_size: [f32; 2],

    pub rect: [i32; 4],
}

#[derive(PartialEq, Eq, Hash)]
enum PoseKey {
    Body {
        model: usize,
        matrices: [[u32; 16]; 3],
        gun: Option<u32>,
        ramp: Option<[[u8; 3]; 16]>,
        frames: [u32; 2],
        nodes: ModelNodes,
        light: ModelLight,
    },
    Shadow {
        model: usize,
        matrix: [u32; 16],
        considered_aircraft: bool,
        nodes: ModelNodes,
    },
}

struct PartNode {
    node: usize,

    rest: Mat4,

    local: Option<ModelBounds>,
}

struct PartLayout {
    nodes: Vec<PartNode>,

    bounds: Option<ModelBounds>,

    clip: Option<usize>,
}

impl PartLayout {
    fn posed<'a>(
        &'a self,
        model: &'a Model,
        frame: Option<u32>,
    ) -> impl Iterator<Item = (&'a PartNode, Mat4)> {
        let pose = self.clip.zip(frame).and_then(|(clip, frame)| {
            let animation = model.animations.get(clip)?;
            Some((clip, animation.frame_time(frame)))
        });
        self.nodes.iter().map(move |node| {
            let world = match pose {
                Some(pose) => Mat4::from_cols_array(&model.world_matrix_at(node.node, Some(pose))),
                None => node.rest,
            };
            (node, world)
        })
    }
}

struct Layout {
    to_voxels: Mat4,
    parts: Vec<(ModelPart, PartLayout)>,

    mesh_nodes: Vec<PartLayout>,
}

impl Layout {
    fn of(declared: &DeclaredModel) -> Self {
        let model = &declared.model;
        let length = model
            .body_bounds()
            .map_or(1.0, |bounds| bounds.max[2] - bounds.min[2]);
        let units_per_lepton =
            f64::from_bits(crate::util::lepton::MODEL_UNITS_PER_LEPTON_BITS) as f32;
        let scale = if length > 0.0 {
            declared.decl.size as f32 * units_per_lepton / length
        } else {
            0.0
        };

        let to_voxels = Mat4::from_cols(
            Vec4::new(0.0, scale, 0.0, 0.0),
            Vec4::new(0.0, 0.0, scale, 0.0),
            Vec4::new(scale, 0.0, 0.0, 0.0),
            Vec4::W,
        );
        let parts = model
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(index, node)| {
                let part = node.name.as_deref().and_then(ModelPart::from_name)?;

                (model.part(part) == Some(index)).then(|| {
                    let layout = PartLayout {
                        nodes: part_nodes(model, index),
                        bounds: model.part_bounds(index),
                        clip: model.part_clip(part),
                    };
                    (part, layout)
                })
            })
            .collect();
        let mesh_nodes = model
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(index, node)| Some((index, node.mesh?)))
            .map(|(index, mesh)| {
                let rest = Mat4::from_cols_array(&model.rest_world_matrix(index));
                PartLayout {
                    nodes: vec![PartNode {
                        node: index,
                        rest,
                        local: model.mesh_bounds(mesh),
                    }],
                    bounds: node_mesh_bounds(model, index, rest),
                    clip: None,
                }
            })
            .collect();
        Self {
            to_voxels,
            parts,
            mesh_nodes,
        }
    }

    fn part(&self, part: ModelPart) -> Option<&PartLayout> {
        self.parts
            .iter()
            .find(|(found, _)| *found == part)
            .map(|(_, layout)| layout)
    }

    fn drawn(
        &self,
        nodes: ModelNodes,
        gun: Option<u32>,
    ) -> impl Iterator<Item = (usize, &PartLayout, Option<usize>)> {
        let parts = match nodes {
            ModelNodes::Unit => [
                Some((0, ModelPart::Body, Some(0))),
                gun.map(|gun| (1, ModelPart::Turret(gun), Some(1))),
                gun.map(|gun| (2, ModelPart::Barrel(gun), Some(0))),
            ],

            ModelNodes::BuildingGuns { turret } => [
                turret.then_some((1, ModelPart::Body, Some(0))),
                Some((2, ModelPart::Barrel(0), Some(1))),
                None,
            ],
            ModelNodes::Part(part) => [Some((0, part, None)), None, None],
            ModelNodes::MeshNode(_) => [None; 3],
        };
        let mesh_node = match nodes {
            ModelNodes::MeshNode(index) => self.mesh_nodes.get(index).map(|node| (0, node, None)),
            _ => None,
        };
        parts
            .into_iter()
            .flatten()
            .filter_map(|(matrix, part, frame)| Some((matrix, self.part(part)?, frame)))
            .chain(mesh_node)
    }

    fn shadow_of(&self, nodes: ModelNodes) -> Option<(&PartLayout, Option<u32>)> {
        match nodes {
            ModelNodes::Unit => self
                .part(ModelPart::Shadow)
                .or_else(|| self.part(ModelPart::Body))
                .map(|part| (part, Some(0))),
            ModelNodes::MeshNode(index) => self.mesh_nodes.get(index).map(|node| (node, None)),
            ModelNodes::Part(part) => self.part(part).map(|part| (part, None)),
            ModelNodes::BuildingGuns { .. } => None,
        }
    }
}

struct Extents {
    min: [f32; 2],
    max: [f32; 2],
}

impl Extents {
    fn new() -> Self {
        Self {
            min: [f32::INFINITY; 2],
            max: [f32::NEG_INFINITY; 2],
        }
    }

    fn add(&mut self, to_camera: Mat4, bounds: ModelBounds) {
        for corner in box_corners(bounds) {
            let projected = to_camera.transform_point3(corner);
            for (axis, value) in [projected.x, -projected.y].into_iter().enumerate() {
                self.min[axis] = self.min[axis].min(value);
                self.max[axis] = self.max[axis].max(value);
            }
        }
    }

    fn rect(&self) -> Option<[i32; 4]> {
        crate::render::vxl_raster::native_draw_bounds_from_extents(self.min, self.max)
    }
}

fn box_corners(bounds: ModelBounds) -> [Vec3; 8] {
    std::array::from_fn(|corner| {
        let pick = |axis: usize| {
            if corner & (1 << axis) != 0 {
                bounds.max[axis]
            } else {
                bounds.min[axis]
            }
        };
        Vec3::new(pick(0), pick(1), pick(2))
    })
}

fn shadow_camera(matrix: Mat4, bottom: f32, considered_aircraft: bool) -> Mat4 {
    let flatten = Mat4::from_cols(
        Vec4::X,
        Vec4::Y,
        Vec4::ZERO,
        Vec4::new(0.0, 0.0, bottom, 1.0),
    );
    let viewer = if considered_aircraft { 0.5 } else { 1.0 };
    let light = f32::from_bits(SHADOW_LIGHT_X_BITS);
    let screen = Mat4::from_cols(
        Vec4::new(viewer, 0.0, 0.0, 0.0),
        Vec4::new(0.0, viewer, 0.0, 0.0),
        Vec4::ZERO,
        Vec4::new(light, 0.0, 0.0, 1.0),
    );
    screen * matrix * flatten
}

fn part_nodes(model: &Model, node: usize) -> Vec<PartNode> {
    let limit = model.nodes.len();
    let mut nodes = Vec::with_capacity(limit);
    let mut stack = Vec::with_capacity(limit.max(1));
    stack.push(node);
    let mut visited = 0;
    while let Some(index) = stack.pop() {
        visited += 1;
        if visited > model.nodes.len() {
            break;
        }
        let Some(found) = model.nodes.get(index) else {
            continue;
        };
        if let Some(mesh) = found.mesh {
            nodes.push(PartNode {
                node: index,
                rest: Mat4::from_cols_array(&model.rest_world_matrix(index)),
                local: model.mesh_bounds(mesh),
            });
        }
        stack.extend(found.children.iter().copied().filter(|&child| {
            model
                .nodes
                .get(child)
                .and_then(|child| child.name.as_deref())
                .and_then(ModelPart::from_name)
                .is_none()
        }));
    }
    nodes
}

fn node_mesh_bounds(model: &Model, node: usize, world: Mat4) -> Option<ModelBounds> {
    let mesh = model.meshes.get(model.nodes.get(node)?.mesh?)?;
    let mut bounds: Option<ModelBounds> = None;
    for position in mesh
        .primitives
        .iter()
        .flat_map(|primitive| &primitive.positions)
    {
        let point = world
            .transform_point3(Vec3::from_array(*position))
            .to_array();
        let next = bounds.get_or_insert(ModelBounds {
            min: point,
            max: point,
        });
        for axis in 0..3 {
            next.min[axis] = next.min[axis].min(point[axis]);
            next.max[axis] = next.max[axis].max(point[axis]);
        }
    }
    bounds
}

struct Placed {
    model: Arc<DeclaredModel>,

    corner: [u32; 2],

    rect: [i32; 4],

    draws: Vec<(usize, Mat4, Vec3)>,

    ramp: Option<[[u8; 3]; 16]>,

    shadow: bool,
    light: ModelLight,
}

struct Page {
    index: usize,

    size: [u32; 2],

    scale: f32,
    color: wgpu::TextureView,
    indices: wgpu::TextureView,
    depth: wgpu::TextureView,
}

fn page_scale(side: u32, zoom: f32, limit: u32) -> (u32, f32) {
    let side = side.clamp(1, limit.max(1));
    let wanted = if zoom.is_finite() { zoom.max(1.0) } else { 1.0 };
    let step = (wanted * SCALE_STEPS).ceil() / SCALE_STEPS;
    let cap = MAX_SCALED_SIDE.max(side).min(limit);
    let texels = ((side as f32 * step).ceil() as u32).clamp(side, cap.max(side));
    (texels, wanted.min(texels as f32 / side as f32))
}

#[derive(Default)]
pub struct ModelFrame {
    page: Option<Page>,

    wanted: u32,

    demand: u64,

    sparse_frames: u32,
    shelf: Option<ShelfCursor>,
    placed: Vec<Placed>,
    keys: HashMap<PoseKey, ModelImage>,
    layouts: HashMap<usize, Layout>,
    gpu: Option<Gpu>,
    models: HashMap<usize, GpuModel>,

    held: HashMap<usize, Arc<DeclaredModel>>,
    overflowed: bool,

    vpl_curve: Option<[f32; 32]>,
}

impl ModelFrame {
    pub(crate) fn begin_frame(
        &mut self,
        device: &wgpu::Device,
        batch: &BatchRenderer,
        atlas: &mut SpriteAtlas,
        camera_zoom: f32,
    ) {
        self.placed.clear();
        self.keys.clear();
        self.release_unheld_models();
        let limit = device.limits().max_texture_dimension_2d;
        let side = self.next_page_side(limit);
        let (texels, scale) = page_scale(side, camera_zoom, limit);
        let current = self
            .page
            .as_ref()
            .is_some_and(|page| atlas.model_page() == Some(page.index) && page.size == [texels; 2]);
        if !current {
            let (texture, color, indices) = batch.create_render_target_page(device, texels, texels);
            let depth = device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("Model page depth"),
                    size: wgpu::Extent3d {
                        width: texels,
                        height: texels,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Depth32Float,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                })
                .create_view(&Default::default());
            self.page = atlas.install_model_page(texture).map(|index| Page {
                index,
                size: [texels; 2],
                scale,
                color: color.create_view(&Default::default()),
                indices: indices.create_view(&Default::default()),
                depth,
            });
        }
        if let Some(page) = self.page.as_mut() {
            page.scale = scale;
        }
        self.shelf = self
            .page
            .as_ref()
            .map(|page| ShelfCursor::new(page.size[0], page.size[1]));
    }

    fn next_page_side(&mut self, limit: u32) -> u32 {
        let demand = std::mem::take(&mut self.demand);
        let mut side = self.wanted.max(PAGE_START).min(limit);
        if std::mem::take(&mut self.overflowed) {
            side = side.saturating_mul(2).min(limit);
            self.sparse_frames = 0;
        } else if side > PAGE_START && demand.saturating_mul(8) < u64::from(side).pow(2) {
            self.sparse_frames += 1;
            if self.sparse_frames >= SHRINK_FRAMES {
                side = (side / 2).max(PAGE_START);
                self.sparse_frames = 0;
            }
        } else {
            self.sparse_frames = 0;
        }
        self.wanted = side;
        side
    }

    fn release_unheld_models(&mut self) {
        let gone: Vec<usize> = self
            .held
            .iter()
            .filter(|(_, model)| Arc::strong_count(model) == 1)
            .map(|(&key, _)| key)
            .collect();
        for key in gone {
            self.held.remove(&key);
            self.layouts.remove(&key);
            self.models.remove(&key);
        }
    }

    fn hold(&mut self, model: &Arc<DeclaredModel>) -> usize {
        let key = Arc::as_ptr(model) as usize;
        self.held.entry(key).or_insert_with(|| Arc::clone(model));
        key
    }

    pub(crate) fn request(&mut self, pose: ModelPose) -> Option<ModelImage> {
        self.request_nodes(pose, ModelNodes::Unit)
    }

    pub(crate) fn request_nodes(
        &mut self,
        pose: ModelPose,
        nodes: ModelNodes,
    ) -> Option<ModelImage> {
        self.page.as_ref()?;
        let model = self.hold(&pose.model);
        let animated = !pose.model.model.animations.is_empty();
        let key = PoseKey::Body {
            model,
            matrices: pose
                .matrices
                .map(|matrix| matrix.to_cols_array().map(f32::to_bits)),
            gun: pose.gun,
            ramp: pose.ramp,

            frames: if animated { pose.frames } else { [0; 2] },
            nodes,
            light: pose.light,
        };
        if let Some(image) = self.keys.get(&key) {
            return Some(*image);
        }
        let layout = self
            .layouts
            .entry(model)
            .or_insert_with(|| Layout::of(&pose.model));
        let mut extents = Extents::new();
        let mut draws = Vec::new();
        for (matrix, part, frame) in layout.drawn(nodes, pose.gun) {
            let to_camera = pose.matrices[matrix] * layout.to_voxels;

            let viewer = pose.matrices[matrix]
                .transform_vector3(Vec3::Z)
                .normalize_or(Vec3::Z);
            let frame = frame.map(|frame| pose.frames[frame]);
            let posed = part.clip.is_some() && frame.is_some();

            if !posed && let Some(bounds) = part.bounds {
                extents.add(to_camera, bounds);
            }
            for (node, world) in part.posed(&pose.model.model, frame) {
                if posed && let Some(local) = node.local {
                    extents.add(to_camera * world, local);
                }
                draws.push((node.node, to_camera * world, viewer));
            }
        }
        let rect = extents.rect()?;
        self.place(
            key,
            Placed {
                model: pose.model,
                corner: [0; 2],
                rect,
                draws,
                ramp: pose.ramp,
                shadow: false,
                light: pose.light,
            },
        )
    }

    pub(crate) fn request_shadow(&mut self, shadow: ModelShadow) -> Option<ModelImage> {
        self.page.as_ref()?;
        let model = self.hold(&shadow.model);
        let key = PoseKey::Shadow {
            model,
            matrix: shadow.matrix.to_cols_array().map(f32::to_bits),
            considered_aircraft: shadow.considered_aircraft,
            nodes: shadow.nodes,
        };
        if let Some(image) = self.keys.get(&key) {
            return Some(*image);
        }
        let layout = self
            .layouts
            .entry(model)
            .or_insert_with(|| Layout::of(&shadow.model));
        let (part, frame) = layout.shadow_of(shadow.nodes)?;
        let nodes: Vec<(usize, Mat4, Option<ModelBounds>)> = part
            .posed(&shadow.model.model, frame)
            .map(|(node, world)| (node.node, layout.to_voxels * world, node.local))
            .collect();

        let bottom = nodes
            .iter()
            .filter_map(|(_, to_voxels, local)| Some((to_voxels, (*local)?)))
            .flat_map(|(to_voxels, local)| {
                box_corners(local).map(|corner| to_voxels.transform_point3(corner).z)
            })
            .fold(f32::INFINITY, f32::min);
        if !bottom.is_finite() {
            return None;
        }
        let camera = shadow_camera(shadow.matrix, bottom, shadow.considered_aircraft);
        let mut extents = Extents::new();
        let mut draws = Vec::with_capacity(nodes.len());
        for (node, to_voxels, local) in nodes {
            if let Some(local) = local {
                extents.add(camera * to_voxels, local);
            }
            draws.push((node, camera * to_voxels, Vec3::Z));
        }
        let rect = extents.rect()?;
        self.place(
            key,
            Placed {
                model: shadow.model,
                corner: [0; 2],
                rect,
                draws,
                ramp: None,
                shadow: true,
                light: ModelLight::Unit,
            },
        )
    }

    fn place(&mut self, key: PoseKey, mut placed: Placed) -> Option<ModelImage> {
        let page = self.page.as_ref()?;
        let rect = placed.rect;
        let size = [rect[2], rect[3]].map(|side| u32::try_from(side).unwrap_or(0));
        if size.contains(&0) {
            return None;
        }
        let padding = u64::from(crate::render::atlas_growth::SPRITE_PADDING);
        self.demand = self.demand.saturating_add(
            (u64::from(size[0]) + padding).saturating_mul(u64::from(size[1]) + padding),
        );
        let slot = scaled_slot(size, page.scale);
        let Some(corner) = self.shelf.as_mut()?.place(slot[0], slot[1]) else {
            if !self.overflowed {
                log::warn!(
                    "Model page {}x{} is full this frame; the next frame's is bigger",
                    page.size[0],
                    page.size[1]
                );
            }
            self.overflowed = true;
            return None;
        };
        let [width, height] = page.size.map(|side| side as f32);
        let image = ModelImage {
            page: page.index,
            uv_origin: [corner[0] as f32 / width, corner[1] as f32 / height],
            uv_size: [
                size[0] as f32 * page.scale / width,
                size[1] as f32 * page.scale / height,
            ],
            rect,
        };
        self.keys.insert(key, image);
        placed.corner = corner;
        self.placed.push(placed);
        Some(image)
    }

    pub(crate) fn encode(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        assets: Option<&AssetManager>,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        if self.placed.is_empty() {
            return;
        }
        let Some(page) = self.page.as_ref() else {
            return;
        };
        let gpu = self.gpu.get_or_insert_with(|| Gpu::new(device, queue));
        for placed in &self.placed {
            let model = Arc::as_ptr(&placed.model) as usize;
            self.models
                .entry(model)
                .or_insert_with(|| GpuModel::upload(device, queue, gpu, &placed.model, assets));
        }
        let light = crate::render::vxl_normals::world_light();
        let vpl_curve = *self
            .vpl_curve
            .get_or_insert_with(|| vpl_page_brightness(assets));

        let mut blocks: Vec<u8> = Vec::new();
        let draws = page_draws(
            &self.placed,
            &self.models,
            (page.size, page.scale),
            gpu.stride,
            (light, &vpl_curve),
            &mut blocks,
        );
        if draws.is_empty() {
            return;
        }
        gpu.reserve(device, blocks.len() as u64);
        queue.write_buffer(&gpu.uniforms, 0, &blocks);
        record_page_pass(
            encoder,
            gpu,
            &self.models,
            [&page.color, &page.indices, &page.depth],
            draws,
        );
    }
}

fn scaled_slot(size: [u32; 2], scale: f32) -> [u32; 2] {
    size.map(|side| (side as f32 * scale).ceil() as u32)
}

type PageDraw = (usize, usize, usize, [u32; 4], bool);

fn page_draws(
    placed: &[Placed],
    models: &HashMap<usize, GpuModel>,
    (size, scale): ([u32; 2], f32),
    stride: u64,
    (light, vpl_curve): (Vec3, &[f32; 32]),
    blocks: &mut Vec<u8>,
) -> Vec<PageDraw> {
    let mut draws = Vec::with_capacity(placed.len());
    for placed in placed {
        let key = Arc::as_ptr(&placed.model) as usize;
        let Some(model) = models.get(&key) else {
            continue;
        };
        let corner = placed.corner;
        let clip = page_clip(size, corner, placed.rect, scale);
        let [width, height] = scaled_slot(
            [placed.rect[2], placed.rect[3]].map(|side| side.max(0) as u32),
            scale,
        );
        let scissor = [corner[0], corner[1], width, height];
        let ramp = placed
            .ramp
            .map(|ramp| ramp.map(|color| color.map(srgb_to_linear)));
        for &(node, to_camera, viewer) in &placed.draws {
            let Some(primitives) = placed
                .model
                .model
                .nodes
                .get(node)
                .and_then(|node| node.mesh)
                .and_then(|mesh| model.meshes.get(mesh))
            else {
                continue;
            };
            let normal = Mat3::from_mat4(to_camera);
            let normal = if normal.determinant().abs() > f32::EPSILON {
                normal.inverse().transpose()
            } else {
                Mat3::IDENTITY
            };
            for &primitive in primitives {
                let offset = blocks.len();
                if placed.shadow {
                    write_shadow_block(blocks, clip * to_camera);
                } else {
                    let material = &model.materials[model.primitives[primitive].material];
                    write_block(
                        blocks,
                        clip * to_camera,
                        to_camera,
                        normal,
                        material,
                        (light, viewer, placed.light),
                        ramp.as_ref(),
                        vpl_curve,
                    );
                }
                blocks.resize(offset + stride as usize, 0);
                draws.push((offset, key, primitive, scissor, placed.shadow));
            }
        }
    }
    draws
}

fn record_page_pass(
    encoder: &mut wgpu::CommandEncoder,
    gpu: &Gpu,
    models: &HashMap<usize, GpuModel>,
    [color, indices, depth]: [&wgpu::TextureView; 3],
    draws: Vec<PageDraw>,
) {
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("Model page"),
        color_attachments: &[
            Some(wgpu::RenderPassColorAttachment {
                view: color,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            }),
            Some(wgpu::RenderPassColorAttachment {
                view: indices,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            }),
        ],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: depth,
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
    let mut bound: Option<bool> = None;
    for (offset, key, primitive, [x, y, width, height], shadow) in draws {
        let Some(model) = models.get(&key) else {
            continue;
        };
        if bound != Some(shadow) {
            pass.set_pipeline(if shadow {
                &gpu.shadow_pipeline
            } else {
                &gpu.pipeline
            });
            bound = Some(shadow);
        }
        let primitive = &model.primitives[primitive];
        pass.set_scissor_rect(x, y, width, height);
        pass.set_bind_group(0, &gpu.draws, &[offset as u32]);
        if !shadow {
            pass.set_bind_group(1, &model.materials[primitive.material].bind_group, &[]);
        }
        pass.set_vertex_buffer(0, primitive.vertices.slice(..));
        pass.set_index_buffer(primitive.indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..primitive.count, 0, 0..1);
    }
}

fn page_clip(size: [u32; 2], corner: [u32; 2], rect: [i32; 4], scale: f32) -> Mat4 {
    let [width, height] = size.map(|side| side as f32);
    let x = corner[0] as f32 - rect[0] as f32 * scale;
    let y = corner[1] as f32 - rect[1] as f32 * scale;
    Mat4::from_cols(
        Vec4::new(2.0 * scale / width, 0.0, 0.0, 0.0),
        Vec4::new(0.0, 2.0 * scale / height, 0.0, 0.0),
        Vec4::new(0.0, 0.0, -1.0 / DEPTH_SPAN, 0.0),
        Vec4::new(2.0 * x / width - 1.0, 1.0 - 2.0 * y / height, 0.5, 1.0),
    )
}

fn srgb_to_linear(byte: u8) -> f32 {
    let c = f32::from(byte) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn vpl_page_brightness(assets: Option<&AssetManager>) -> [f32; 32] {
    let read = || -> Option<[f32; 32]> {
        let assets = assets?;
        let vpl =
            crate::assets::vpl_file::VplFile::from_bytes(assets.get_ref("VOXELS.VPL")?).ok()?;
        let palette =
            crate::assets::pal_file::Palette::from_bytes(assets.get_ref("unittem.pal")?).ok()?;
        let lightness = |index: u8| {
            let c = palette.color(index);
            0.299 * f32::from(c.r) + 0.587 * f32::from(c.g) + 0.114 * f32::from(c.b)
        };
        let own: f32 = (32..240u8).map(lightness).sum();
        let pages = vpl.pages_slice().len();
        if own <= 0.0 || pages == 0 {
            return None;
        }
        Some(std::array::from_fn(|page| {
            let page = page.min(pages - 1) as u8;
            (32..240u8)
                .map(|index| lightness(vpl.get_palette_index(page, index)))
                .sum::<f32>()
                / own
        }))
    };
    read().unwrap_or(RETAIL_VPL_PAGE_BRIGHTNESS)
}

const RETAIL_VPL_PAGE_BRIGHTNESS: [f32; 32] = [
    0.529, 0.574, 0.618, 0.658, 0.701, 0.872, 0.912, 0.966, 1.000, 1.031, 1.073, 1.114, 1.150,
    1.180, 1.215, 1.243, 1.269, 1.335, 1.388, 1.438, 1.486, 1.524, 1.561, 1.590, 1.624, 1.650,
    1.672, 1.692, 1.707, 1.724, 1.742, 1.761,
];

#[allow(clippy::too_many_arguments)]
fn write_block(
    out: &mut Vec<u8>,
    clip: Mat4,
    to_camera: Mat4,
    normal: Mat3,
    material: &GpuMaterial,
    (light, viewer, mode): (Vec3, Vec3, ModelLight),
    ramp: Option<&[[f32; 3]; 16]>,
    vpl_curve: &[f32; 32],
) {
    let mut floats = |values: &[f32]| {
        for value in values {
            out.extend_from_slice(&value.to_le_bytes());
        }
    };
    floats(&clip.to_cols_array());
    floats(&to_camera.to_cols_array());
    for column in [normal.x_axis, normal.y_axis, normal.z_axis] {
        floats(&[column.x, column.y, column.z, 0.0]);
    }
    floats(&material.base_color);
    floats(&[
        material.emissive[0],
        material.emissive[1],
        material.emissive[2],
        0.0,
    ]);
    floats(&[light.x, light.y, light.z, material.alpha_cutoff]);
    let alpha_mode: u32 = match material.alpha_mode {
        AlphaMode::Opaque => 0,
        AlphaMode::Mask => 1,
        AlphaMode::Blend => 2,
    };
    for flag in [
        u32::from(material.normal_map),
        u32::from(mode == ModelLight::Diffuse),
        alpha_mode,
        u32::from(ramp.is_some()),
    ] {
        out.extend_from_slice(&flag.to_le_bytes());
    }
    for step in 0..16 {
        let [r, g, b] = ramp.map_or([0.0; 3], |ramp| ramp[step]);
        for value in [r, g, b, 1.0_f32] {
            out.extend_from_slice(&value.to_le_bytes());
        }
    }
    for value in [viewer.x, viewer.y, viewer.z, 0.0] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    for value in vpl_curve {
        out.extend_from_slice(&value.to_le_bytes());
    }
}

fn write_shadow_block(out: &mut Vec<u8>, clip: Mat4) {
    for value in clip.to_cols_array() {
        out.extend_from_slice(&value.to_le_bytes());
    }
}

struct Gpu {
    pipeline: wgpu::RenderPipeline,

    shadow_pipeline: wgpu::RenderPipeline,
    draw_layout: wgpu::BindGroupLayout,
    material_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniforms: wgpu::Buffer,
    draws: wgpu::BindGroup,
    stride: u64,

    white: wgpu::TextureView,
    black: wgpu::TextureView,
    flat: wgpu::TextureView,
}

impl Gpu {
    fn new(device: &wgpu::Device, queue: &wgpu::Queue) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("Model draw"),
            source: wgpu::ShaderSource::Wgsl(include_str!("model_draw.wgsl").into()),
        });
        let draw_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Model draw block"),
            entries: &[layout_entry(
                0,
                wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(DRAW_SIZE),
                },
            )],
        });
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let material_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("Model material"),
            entries: &[
                texture_entry(0, float),
                texture_entry(1, float),
                texture_entry(2, float),
                layout_entry(
                    3,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
                texture_entry(4, float),
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("Model draw"),
            bind_group_layouts: &[Some(&draw_layout), Some(&material_layout)],
            immediate_size: 0,
        });
        let attributes = wgpu::vertex_attr_array![
            0 => Float32x3,
            1 => Float32x3,
            2 => Float32x2,
            3 => Float32x4
        ];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("Model draw"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: (VERTEX_FLOATS * 4) as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &attributes,
                })],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[
                    Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::Rgba8UnormSrgb,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    }),
                    Some(wgpu::ColorTargetState {
                        format: wgpu::TextureFormat::R8Uint,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    }),
                ],
                compilation_options: Default::default(),
            }),

            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let shadow_pipeline = shadow_pipeline(device, &draw_layout);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("Model textures"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,

            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let stride = DRAW_SIZE.next_multiple_of(u64::from(
            device.limits().min_uniform_buffer_offset_alignment,
        ));
        let (uniforms, draws) = draw_buffer(device, &draw_layout, stride);
        let pixel =
            |label, rgba: [u8; 4], format| rgba_texture(device, queue, label, 1, 1, &rgba, format);
        Self {
            pipeline,
            shadow_pipeline,
            sampler,
            uniforms,
            draws,
            stride,
            white: pixel("Model white", [255; 4], wgpu::TextureFormat::Rgba8UnormSrgb),
            black: pixel(
                "Model black",
                [0, 0, 0, 255],
                wgpu::TextureFormat::Rgba8Unorm,
            ),
            flat: pixel(
                "Model flat normal",
                [128, 128, 255, 255],
                wgpu::TextureFormat::Rgba8Unorm,
            ),
            draw_layout,
            material_layout,
        }
    }

    fn reserve(&mut self, device: &wgpu::Device, bytes: u64) {
        if self.uniforms.size() < bytes {
            let blocks = bytes.next_power_of_two() / self.stride;
            let (uniforms, draws) =
                draw_buffer(device, &self.draw_layout, self.stride * blocks.max(1));
            self.uniforms = uniforms;
            self.draws = draws;
        }
    }
}

fn shadow_pipeline(
    device: &wgpu::Device,
    draw_layout: &wgpu::BindGroupLayout,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Model shadow"),
        source: wgpu::ShaderSource::Wgsl(include_str!("model_shadow.wgsl").into()),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("Model shadow"),
        bind_group_layouts: &[Some(draw_layout)],
        immediate_size: 0,
    });
    let attributes = wgpu::vertex_attr_array![0 => Float32x3];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Model shadow"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_shadow"),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: (VERTEX_FLOATS * 4) as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &attributes,
            })],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_shadow"),
            targets: &[
                Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba8UnormSrgb,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                }),
                Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::R8Uint,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                }),
            ],
            compilation_options: Default::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

fn draw_buffer(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    bytes: u64,
) -> (wgpu::Buffer, wgpu::BindGroup) {
    let uniforms = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("Model draw blocks"),
        size: bytes.max(DRAW_SIZE),
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let draws = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Model draw blocks"),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                buffer: &uniforms,
                offset: 0,
                size: wgpu::BufferSize::new(DRAW_SIZE),
            }),
        }],
    });
    (uniforms, draws)
}

fn rgba_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    width: u32,
    height: u32,
    rgba: &[u8],
    format: wgpu::TextureFormat,
) -> wgpu::TextureView {
    let (chain, mut levels) = mip_chain(width, height, rgba, format.is_srgb());

    let limit = device.limits().max_texture_dimension_2d;
    let (mut width, mut height) = (width, height);
    let mut offset = 0;
    while width > limit || height > limit {
        offset += width as usize * height as usize * 4;
        width = (width / 2).max(1);
        height = (height / 2).max(1);
        levels -= 1;
    }
    device
        .create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: levels,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            &chain[offset..],
        )
        .create_view(&Default::default())
}

fn mip_chain(width: u32, height: u32, rgba: &[u8], srgb: bool) -> (Vec<u8>, u32) {
    let to_linear = |byte: u8| {
        if srgb {
            srgb_to_linear(byte)
        } else {
            f32::from(byte) / 255.0
        }
    };
    let to_byte = |value: f32| {
        let value = value.clamp(0.0, 1.0);
        let encoded = if !srgb {
            value
        } else if value <= 0.003_130_8 {
            value * 12.92
        } else {
            1.055 * value.powf(1.0 / 2.4) - 0.055
        };
        (encoded * 255.0).round() as u8
    };
    let mut chain = rgba.to_vec();
    let (mut w, mut h) = (width.max(1), height.max(1));
    let mut levels = 1;
    let mut level_at = 0usize;
    while w > 1 || h > 1 {
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        let mut next = vec![0u8; (nw * nh * 4) as usize];
        for y in 0..nh {
            for x in 0..nw {
                let mut sum = [0f32; 3];
                let mut alpha = 0f32;
                let mut count = 0f32;
                for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (sx, sy) = ((x * 2 + dx).min(w - 1), (y * 2 + dy).min(h - 1));
                    let at = level_at + ((sy * w + sx) * 4) as usize;
                    let a = f32::from(chain[at + 3]) / 255.0;
                    for (c, total) in sum.iter_mut().enumerate() {
                        *total += to_linear(chain[at + c]) * a;
                    }
                    alpha += a;
                    count += 1.0;
                }
                let at = ((y * nw + x) * 4) as usize;
                for (c, total) in sum.iter().enumerate() {
                    next[at + c] = if alpha > 0.0 {
                        to_byte(total / alpha)
                    } else {
                        0
                    };
                }
                next[at + 3] = (alpha / count * 255.0).round() as u8;
            }
        }
        level_at = chain.len();
        chain.extend_from_slice(&next);
        (w, h) = (nw, nh);
        levels += 1;
    }
    (chain, levels)
}

struct GpuMaterial {
    base_color: [f32; 4],
    emissive: [f32; 3],

    normal_map: bool,
    alpha_mode: AlphaMode,
    alpha_cutoff: f32,
    bind_group: wgpu::BindGroup,
}

struct GpuPrimitive {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,

    material: usize,
}

struct GpuModel {
    primitives: Vec<GpuPrimitive>,

    meshes: Vec<Vec<usize>>,
    materials: Vec<GpuMaterial>,
}

impl GpuModel {
    fn upload(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        gpu: &Gpu,
        declared: &DeclaredModel,
        assets: Option<&AssetManager>,
    ) -> Self {
        let model = &declared.model;

        let stem = declared
            .decl
            .file
            .rsplit_once('.')
            .map_or(declared.decl.file.as_str(), |(stem, _)| stem);
        let sidecar = |suffix: &str, format| {
            let assets = assets?;
            let png = format!("{stem}.{suffix}");
            let (name, bytes) =
                crate::assets::picture_file::find_picture(&png, |name| assets.get_ref(name))?;
            match crate::assets::picture_file::PictureFrames::decode(bytes) {
                Ok(picture) => picture.frames.first().map(|frame| {
                    rgba_texture(
                        device,
                        queue,
                        &name,
                        picture.width,
                        picture.height,
                        frame,
                        format,
                    )
                }),
                Err(error) => {
                    log::warn!("[{}] {name} cannot be read ({error})", declared.section);
                    None
                }
            }
        };
        let base_sidecar = sidecar("texture.png", wgpu::TextureFormat::Rgba8UnormSrgb);
        let mask = sidecar("mask.png", wgpu::TextureFormat::Rgba8Unorm)
            .unwrap_or_else(|| gpu.black.clone());

        let normals_sidecar = sidecar("normals.png", wgpu::TextureFormat::Rgba8Unorm);
        let images: Vec<wgpu::TextureView> = model
            .images
            .iter()
            .enumerate()
            .map(|(index, image)| {
                rgba_texture(
                    device,
                    queue,
                    &format!("{} image {index}", declared.decl.file),
                    image.width,
                    image.height,
                    &image.rgba,
                    wgpu::TextureFormat::Rgba8UnormSrgb,
                )
            })
            .collect();
        let image = |texture: Option<TextureRef>| {
            texture
                .and_then(|texture| images.get(texture.image))
                .cloned()
        };

        let mut linear: HashMap<usize, wgpu::TextureView> = HashMap::new();
        if normals_sidecar.is_none() {
            for texture in model.materials.iter().filter_map(|m| m.normal_texture) {
                let Some(source) = model.images.get(texture.image) else {
                    continue;
                };
                linear.entry(texture.image).or_insert_with(|| {
                    rgba_texture(
                        device,
                        queue,
                        &format!("{} normals {}", declared.decl.file, texture.image),
                        source.width,
                        source.height,
                        &source.rgba,
                        wgpu::TextureFormat::Rgba8Unorm,
                    )
                });
            }
        }
        let normals = |texture: Option<TextureRef>| {
            normals_sidecar.clone().or_else(|| {
                texture
                    .and_then(|texture| linear.get(&texture.image))
                    .cloned()
            })
        };
        let material = |base: wgpu::TextureView,
                        emissive: wgpu::TextureView,
                        normal: Option<wgpu::TextureView>,
                        base_color: [f32; 4],
                        emissive_factor: [f32; 3],
                        alpha_mode: AlphaMode,
                        alpha_cutoff: f32| {
            let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Model material"),
                layout: &gpu.material_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&base),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&emissive),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&mask),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&gpu.sampler),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(
                            normal.as_ref().unwrap_or(&gpu.flat),
                        ),
                    },
                ],
            });
            GpuMaterial {
                base_color,
                emissive: emissive_factor,
                normal_map: normal.is_some(),
                alpha_mode,
                alpha_cutoff,
                bind_group,
            }
        };
        let mut materials: Vec<GpuMaterial> = model
            .materials
            .iter()
            .map(|source| {
                let base = base_sidecar
                    .clone()
                    .or_else(|| image(source.base_color_texture))
                    .unwrap_or_else(|| gpu.white.clone());
                let emissive = image(source.emissive_texture).unwrap_or_else(|| gpu.white.clone());
                material(
                    base,
                    emissive,
                    normals(source.normal_texture),
                    source.base_color_factor,
                    source.emissive_factor,
                    source.alpha_mode,
                    source.alpha_cutoff,
                )
            })
            .collect();

        let default_material = materials.len();
        materials.push(material(
            base_sidecar.clone().unwrap_or_else(|| gpu.white.clone()),
            gpu.white.clone(),
            normals(None),
            [1.0; 4],
            [0.0; 3],
            AlphaMode::Opaque,
            0.5,
        ));
        let mut primitives = Vec::new();
        let meshes = model
            .meshes
            .iter()
            .map(|mesh| {
                mesh.primitives
                    .iter()
                    .filter(|primitive| !primitive.indices.is_empty())
                    .map(|primitive| {
                        let vertices = vertex_data(primitive);
                        let index_bytes = index_le_bytes(&primitive.indices);
                        primitives.push(GpuPrimitive {
                            vertices: device.create_buffer_init(
                                &wgpu::util::BufferInitDescriptor {
                                    label: Some("Model vertices"),
                                    contents: &vertices,
                                    usage: wgpu::BufferUsages::VERTEX,
                                },
                            ),
                            indices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                                label: Some("Model indices"),
                                contents: &index_bytes,
                                usage: wgpu::BufferUsages::INDEX,
                            }),
                            count: primitive.indices.len() as u32,
                            material: primitive
                                .material
                                .filter(|&material| material < default_material)
                                .unwrap_or(default_material),
                        });
                        primitives.len() - 1
                    })
                    .collect()
            })
            .collect();
        Self {
            primitives,
            meshes,
            materials,
        }
    }
}

fn index_le_bytes(indices: &[u32]) -> std::borrow::Cow<'_, [u8]> {
    #[cfg(target_endian = "little")]
    {
        std::borrow::Cow::Borrowed(bytemuck::cast_slice(indices))
    }
    #[cfg(target_endian = "big")]
    {
        std::borrow::Cow::Owned(
            indices
                .iter()
                .flat_map(|index| index.to_le_bytes())
                .collect(),
        )
    }
}

fn generated_face_normals(primitive: &crate::assets::model_file::ModelPrimitive) -> Vec<[f32; 3]> {
    let positions = &primitive.positions;
    let mut normals = vec![[0.0_f32; 3]; positions.len()];
    for triangle in primitive.indices.chunks_exact(3) {
        let corner = |k: usize| Vec3::from(positions[triangle[k] as usize]);
        let face = (corner(1) - corner(0)).cross(corner(2) - corner(0));
        for &index in triangle {
            let normal = &mut normals[index as usize];
            *normal = (Vec3::from(*normal) + face).to_array();
        }
    }
    normals
}

fn vertex_data(primitive: &crate::assets::model_file::ModelPrimitive) -> Vec<u8> {
    let positions = &primitive.positions;
    let generated;
    let normals = if let Some(normals) = primitive.normals.as_deref() {
        normals
    } else {
        generated = generated_face_normals(primitive);
        generated.as_slice()
    };
    let mut out = Vec::with_capacity(positions.len() * VERTEX_FLOATS * 4);
    for (index, position) in positions.iter().enumerate() {
        let uv = primitive
            .uvs
            .as_ref()
            .and_then(|uvs| uvs.get(index))
            .copied()
            .unwrap_or_default();
        let color = primitive
            .colors
            .as_ref()
            .and_then(|colors| colors.get(index))
            .copied()
            .unwrap_or([1.0; 4]);
        let normal = normals.get(index).copied().unwrap_or([0.0, 0.0, 1.0]);
        for value in position.iter().chain(&normal).chain(&uv).chain(&color) {
            out.extend_from_slice(&value.to_le_bytes());
        }
    }
    out
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    #[test]
    fn a_model_lights_at_the_voxel_light_page() {
        use crate::render::vxl_raster::{GroundPose, ground_unit_pose_matrices};
        let light = crate::render::vxl_normals::world_light();
        for facing in (0..=255u8).step_by(8) {
            let [body, ..] = ground_unit_pose_matrices(
                0,
                GroundPose {
                    angles: [0.0; 2],
                    tunnel_tilt: None,
                    body_facing: facing,
                    slope_blend: None,
                    turret_offset: 0,
                },
                [10.0, 10.0],
                facing,
                0,
            );
            let rotation = Mat3::from_mat4(body);
            let pages = crate::render::vxl_normals::blinn_phong_pages(4, rotation);
            let viewer = body.transform_vector3(Vec3::Z).normalize();
            let half = (light + viewer).normalize();
            for index in 0..=240u8 {
                let n = (rotation * crate::render::vxl_normals::get_normal(4, index)).normalize();
                let h = half.dot(n);
                let page = 16.0 * (n.dot(light).max(0.0) + (h / (3.0 - 2.0 * h)).max(0.0));
                let native = f32::from(pages[usize::from(index)]);
                assert!(
                    page >= native - 0.01 && page < native + 1.01,
                    "facing {facing}, normal {index}: shader page {page}, voxel page {native}"
                );
            }
        }
    }

    #[test]
    fn mip_levels_average_the_level_above() {
        let mut rgba = Vec::with_capacity(2);
        for _ in 0..2 {
            for x in 0..4 {
                rgba.extend_from_slice(&if x < 2 {
                    [128, 128, 128, 255]
                } else {
                    [0, 0, 0, 0]
                });
            }
        }
        let (chain, levels) = mip_chain(4, 2, &rgba, true);
        assert_eq!(levels, 3);
        assert_eq!(chain.len(), (4 * 2 + 2 + 1) * 4);
        let level1 = &chain[32..40];
        assert_eq!(
            level1[..4],
            [128, 128, 128, 255],
            "opaque block keeps its colour"
        );
        assert_eq!(level1[4..], [0, 0, 0, 0]);

        assert_eq!(chain[40..44], [128, 128, 128, 128]);

        let (linear, _) = mip_chain(2, 1, &[0, 0, 0, 255, 200, 200, 200, 255], false);
        assert_eq!(linear[8..12], [100, 100, 100, 255]);
    }

    #[test]
    fn the_vpl_curve_keeps_page_eight_at_the_colour() {
        assert!((RETAIL_VPL_PAGE_BRIGHTNESS[8] - 1.0).abs() < 0.01);
        assert!(RETAIL_VPL_PAGE_BRIGHTNESS[0] > 0.5);
        assert!(
            RETAIL_VPL_PAGE_BRIGHTNESS
                .windows(2)
                .all(|pair| pair[0] <= pair[1])
        );
        assert_eq!(vpl_page_brightness(None), RETAIL_VPL_PAGE_BRIGHTNESS);
    }

    #[test]
    fn page_clip_maps_the_rectangle_onto_its_slot() {
        for (size, corner, scale) in [([100, 50], [10, 20], 1.0), ([200, 100], [20, 40], 2.0)] {
            let clip = page_clip(size, corner, [-5, -8, 30, 16], scale);

            let near = clip * Vec4::new(-5.0, 8.0, 0.0, 1.0);
            assert!((near.x - -0.8).abs() < 1e-6 && (near.y - 0.2).abs() < 1e-6);
            assert_eq!(near.z, 0.5);

            let far = clip * Vec4::new(25.0, -8.0, 0.0, 1.0);
            assert!((far.x - -0.2).abs() < 1e-6 && (far.y - -0.44).abs() < 1e-6);

            assert!((clip * Vec4::new(0.0, 0.0, 10.0, 1.0)).z < 0.5);
        }
    }

    #[test]
    fn the_page_is_drawn_at_the_camera_zoom_within_its_cap() {
        assert_eq!(page_scale(1024, 1.0, 16384), (1024, 1.0));
        assert_eq!(page_scale(1024, 0.5, 16384), (1024, 1.0));
        assert_eq!(page_scale(1024, 2.3, 16384), (2560, 2.3));
        assert_eq!(page_scale(1024, 4.0, 16384), (4096, 4.0));
        assert_eq!(page_scale(1024, 6.0, 16384), (4096, 4.0));
        assert_eq!(page_scale(2048, 3.0, 16384), (4096, 2.0));
        assert_eq!(page_scale(8192, 2.0, 16384), (8192, 1.0));
        assert_eq!(page_scale(1024, 3.0, 2048), (2048, 2.0));
        assert_eq!(scaled_slot([30, 16], 2.3), [69, 37]);
    }

    #[test]
    fn the_page_grows_on_overflow_and_shrinks_when_sparse() {
        let mut frame = ModelFrame::default();
        assert_eq!(frame.next_page_side(16384), PAGE_START);
        frame.overflowed = true;
        assert_eq!(frame.next_page_side(16384), 2 * PAGE_START);
        for _ in 1..SHRINK_FRAMES {
            assert_eq!(frame.next_page_side(16384), 2 * PAGE_START);
        }

        frame.demand = u64::from(PAGE_START).pow(2);
        assert_eq!(frame.next_page_side(16384), 2 * PAGE_START);
        for _ in 1..SHRINK_FRAMES {
            frame.next_page_side(16384);
        }
        assert_eq!(frame.next_page_side(16384), PAGE_START);
    }

    #[test]
    fn a_model_is_scaled_and_turned_into_voxel_space() {
        let glb = crate::assets::model_file::test_glb::box_model(2.0, 1.0, 4.0, &["turret"]);
        let model = Arc::new(Model::from_glb(&glb).unwrap());
        let declared = DeclaredModel::for_test(model, 256);
        let layout = Layout::of(&declared);
        let units = f64::from_bits(crate::util::lepton::MODEL_UNITS_PER_LEPTON_BITS) as f32;
        let front = layout.to_voxels.transform_point3(Vec3::new(0.0, 0.0, 2.0));
        assert!((front.x - 128.0 * units).abs() < 1e-3, "{front}");
        let top = layout.to_voxels.transform_point3(Vec3::new(0.0, 0.5, 0.0));
        assert!(top.z > 0.0 && top.x == 0.0 && top.y == 0.0);
        assert_eq!(
            layout.drawn(ModelNodes::Unit, None).count(),
            1,
            "the body alone"
        );
        assert_eq!(
            layout.drawn(ModelNodes::Unit, Some(0)).count(),
            2,
            "and turret0; no barrel"
        );
    }

    #[test]
    fn a_cached_model_is_held_until_its_rules_drop_it() {
        let glb = crate::assets::model_file::test_glb::box_model(2.0, 1.0, 4.0, &["body"]);
        let model = Arc::new(DeclaredModel::for_test(
            Arc::new(Model::from_glb(&glb).unwrap()),
            256,
        ));
        let mut frame = ModelFrame::default();
        let key = frame.hold(&model);
        frame.layouts.insert(key, Layout::of(&model));
        frame.release_unheld_models();
        assert!(frame.layouts.contains_key(&key), "the rules still hold it");
        drop(model);
        frame.release_unheld_models();
        assert!(frame.layouts.is_empty() && frame.held.is_empty());
    }

    #[test]
    fn building_guns_and_debris_draw_their_nodes() {
        let glb = crate::assets::model_file::test_glb::box_model(2.0, 1.0, 4.0, &["barrel"]);
        let model = Arc::new(Model::from_glb(&glb).unwrap());
        let layout = Layout::of(&DeclaredModel::for_test(model, 256));
        let matrices = |nodes| {
            layout
                .drawn(nodes, None)
                .map(|(matrix, _, _)| matrix)
                .collect::<Vec<_>>()
        };
        assert_eq!(matrices(ModelNodes::BuildingGuns { turret: true }), [1, 2]);
        assert_eq!(matrices(ModelNodes::BuildingGuns { turret: false }), [2]);
        assert_eq!(matrices(ModelNodes::MeshNode(1)), [0]);
        let (_, node, frame) = layout.drawn(ModelNodes::MeshNode(1), None).next().unwrap();
        assert_eq!(node.nodes.len(), 1, "the barrel node alone");
        assert_eq!(node.bounds.unwrap().max, [1.0, 0.5, 2.0]);
        assert!(node.clip.is_none() && frame.is_none(), "at rest");
        assert_eq!(matrices(ModelNodes::MeshNode(2)), [0usize; 0]);

        let frames = |nodes| {
            layout
                .drawn(nodes, None)
                .map(|(_, _, frame)| frame)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            frames(ModelNodes::BuildingGuns { turret: true }),
            [Some(0), Some(1)]
        );

        let barrel = ModelNodes::Part(ModelPart::Barrel(0));
        assert_eq!(matrices(barrel), [0]);
        assert_eq!(frames(barrel), [None::<usize>]);
        let (shadow, frame) = layout.shadow_of(ModelNodes::MeshNode(1)).unwrap();
        assert!(std::ptr::eq(shadow, node) && frame.is_none());
        assert!(matches!(
            layout.shadow_of(ModelNodes::Unit),
            Some((_, Some(0)))
        ));
        assert!(
            layout
                .shadow_of(ModelNodes::BuildingGuns { turret: true })
                .is_none()
        );
    }

    #[test]
    fn a_shadow_projects_onto_its_bottom_face() {
        let light = f32::from_bits(SHADOW_LIGHT_X_BITS);

        let draw = Mat4::from_cols(Vec4::X, Vec4::Y, Vec4::new(0.0, 0.5, 1.0, 0.0), Vec4::W);
        let near = |a: Vec3, b: Vec3| (a - b).abs().max_element() < 1e-5;
        let ground = shadow_camera(draw, 2.0, false);
        let high = ground.transform_point3(Vec3::new(10.0, 4.0, 50.0));
        assert!(near(
            high,
            ground.transform_point3(Vec3::new(10.0, 4.0, 2.0))
        ));
        assert!(near(high, Vec3::new(10.0 + light, 5.0, 0.0)), "{high}");
        let aircraft = shadow_camera(draw, 2.0, true).transform_point3(Vec3::new(10.0, 4.0, 50.0));
        assert!(
            near(aircraft, Vec3::new(5.0 + light, 2.5, 0.0)),
            "{aircraft}"
        );
    }
}
