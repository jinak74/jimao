use glam::{Mat3, Mat4, Vec3, Vec4};

use crate::assets::hva_file::HvaFile;
use crate::assets::vpl_file::VplFile;
use crate::assets::vxl_file::{VxlFile, VxlLimb};
#[cfg(test)]
use crate::map::voxel_pose::voxel_tilt_applies;
use crate::map::voxel_pose::{
    VxlSlopeBlend, compute_slope_blend_rotation, compute_slope_rotation,
    crash_fly_locomotor_matrix as voxel_crash_locomotor_matrix, ground_locomotor_matrix,
    normal_fly_locomotor_matrix, voxel_body_facing, voxel_tilt_frame,
};
use crate::render::vxl_normals;
#[cfg(test)]
use crate::rules::voxel_asset_catalog::voxel_tilt_half_sizes;
use crate::util::native_affine as affine;

#[path = "vxl_native.rs"]
mod native;

#[path = "vxl_shadow.rs"]
pub(crate) mod shadow;

pub(crate) use native::{
    BufferedVoxelRaster, NativeRaster, PreparedDraw, RasterParams, crop_fits, section_voxels,
};

pub(crate) fn prepare_native_draw(
    vxl: &VxlFile,
    hva: Option<&HvaFile>,
    params: &VxlRenderParams,
    vpl: Option<&VplFile>,
    depth: Option<&mut DepthMap>,
) -> Option<PreparedDraw> {
    native::prepare_draw(vxl, hva, params, vpl, depth)
}

pub type DepthMap = [u8; 65536];

pub const VOXEL_FACING_STEPS: u32 = 32;

pub fn voxel_facing_step(facing: u8) -> u8 {
    ((((u32::from(facing) >> 2) + 1) >> 1) & (VOXEL_FACING_STEPS - 1)) as u8
}

pub fn voxel_facing_step_u16(facing16: u16) -> u8 {
    crate::util::direction_tables::step32_from_facing16(facing16)
}

fn voxel_camera_view() -> Mat4 {

    Mat4::from_cols_array(
        &[
            0x3f354bfb, 0xbeb4d24b, 0x3f1c80e9, 0x00000000, 0x3f34bdcf, 0x3eb56087, 0xbf1cfc05,
            0x00000000, 0x00000000, 0x3f5dab76, 0x3f000e82, 0x00000000, 0x00000000, 0x00000000,
            0x00000000, 0x3f800000,
        ]
        .map(f32::from_bits),
    )
}

fn voxel_draw_rotation(slope: Mat4, facing: Mat4) -> Mat4 {

    affine::matrix_product(
        voxel_camera_view(),
        affine::matrix_product(slope, facing).expect("finite voxel rotation"),
    )
    .expect("finite voxel rotation")
}

fn voxel_barrel_pitch(matrix: Mat4, pitch: i8) -> Mat4 {
    let (sin, cos) = crate::util::native_trig::native_sin_cos_by_step(-i32::from(pitch))
        .expect("a five-bit pitch step fits the native trig table");
    affine::rotate_y(matrix, sin, cos)
}

fn voxel_pitched_draw_rotation(
    slope_type: u8,
    blend: Option<VxlSlopeBlend>,
    step: u8,
    pitch: i8,
) -> Mat4 {
    let slope = blend.map_or_else(
        || compute_slope_rotation(if slope_type < 17 { slope_type } else { 0 }),
        compute_slope_blend_rotation,
    );
    affine::matrix_product(
        voxel_camera_view(),
        voxel_barrel_pitch(
            affine::matrix_product(slope, voxel_body_facing(step)).expect("finite voxel rotation"),
            pitch,
        ),
    )
    .expect("finite voxel rotation")
}

thread_local! {

    static BLENDED_ROTATIONS: std::cell::RefCell<std::collections::HashMap<VxlSlopeBlend, [Mat4; 32]>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

fn voxel_crash_rotation(step: u8, tilt: [f32; 2]) -> Mat4 {
    affine::matrix_product(
        voxel_camera_view(),
        voxel_crash_locomotor_matrix(step, tilt),
    )
    .expect("finite voxel rotation")
}

fn voxel_normal_fly_rotation(step: u8, pitch: f32, roll: f32) -> Mat4 {
    affine::matrix_product(
        voxel_camera_view(),
        normal_fly_locomotor_matrix(step, pitch, roll),
    )
    .expect("finite normal Fly matrix")
}

fn voxel_rocket_locomotor_matrix(step: u8, pitch: f32) -> Mat4 {
    use crate::util::native_x87::{NativeF32Bits, X87Chop53 as Fpu, X87Value};
    let facing = voxel_body_facing(step);
    if pitch == 0.0 {
        return facing;
    }
    let trig = crate::util::retail_trig::TrigTable::embedded();
    let angle = Fpu::load_f32(NativeF32Bits::from_bits((-pitch).to_bits()))
        .expect("CurrentPitch is finite");

    let entry = |value: X87Value| {
        f32::from_bits(
            Fpu::store_f32(value)
                .expect("a table entry fits a float")
                .bits(),
        )
    };
    affine::rotate_y(
        facing,
        entry(trig.sin_from_table(angle)),
        entry(trig.cos_from_table(angle)),
    )
}

fn voxel_jumpjet_tilt_locomotor_matrix(step: u8, angles: [f32; 2], half_sizes: [f32; 2]) -> Mat4 {
    let (lift, frame) = voxel_tilt_frame(angles, half_sizes);
    let product = |left, right| affine::matrix_product(left, right).expect("finite tilt matrix");
    product(product(lift, voxel_body_facing(step)), frame)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GroundPose {
    pub angles: [f32; 2],

    pub tunnel_tilt: Option<f32>,
    pub body_facing: u8,
    pub slope_blend: Option<VxlSlopeBlend>,
    pub turret_offset: i32,
}

pub(crate) fn ground_unit_pose_matrices(
    slope_type: u8,
    pose: GroundPose,
    half_sizes: [f32; 2],
    turret_facing: u8,
    barrel_pitch: i8,
) -> [Mat4; 3] {
    let body = match pose.tunnel_tilt {
        Some(angle) => crate::map::voxel_pose::tunnel_locomotor_matrix(
            voxel_facing_step(pose.body_facing),
            angle,
        ),
        None => ground_locomotor_matrix(
            slope_type,
            pose.slope_blend,
            voxel_facing_step(pose.body_facing),
            pose.angles,
            half_sizes,
        ),
    };
    let translated = affine::translate_axis(body, 0, turret_offset_units(pose.turret_offset));
    let relative = i32::from(voxel_facing_step(turret_facing))
        - i32::from(voxel_facing_step(pose.body_facing));
    let (sin, cos) = crate::util::native_trig::native_sin_cos_by_step(relative)
        .expect("relative five-bit facing fits table");
    let turret = affine::rotate_z(translated, sin, cos);
    let pivot = turret.w_axis.truncate();
    let barrel = affine::translate(turret, (-pivot).to_array());
    let barrel = voxel_barrel_pitch(barrel, barrel_pitch);
    let barrel = affine::translate(barrel, pivot.to_array());
    [body, turret, barrel].map(|matrix| {
        affine::matrix_product(voxel_camera_view(), matrix).expect("finite ground draw matrix")
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BodyTilt {

    Fly([f32; 2]),

    FlyNormal { pitch: f32, roll: f32 },

    Jumpjet {
        angles: [f32; 2],
        half_sizes: [f32; 2],
    },

    Rocket(f32),

    Matrix(Mat4),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum VxlLighting {
    #[default]
    BlinnPhong,
    Diffuse,
}

impl VxlLighting {
    fn pages(self, mode: u8, rotation: Mat3) -> [u8; 256] {
        match self {
            Self::BlinnPhong => vxl_normals::blinn_phong_pages(mode, rotation),
            Self::Diffuse => vxl_normals::diffuse_pages(mode, rotation),
        }
    }
}

fn projectile_voxel_angles(
    velocity: crate::sim::projectile::ProjectileVelocity,
) -> Option<[u16; 2]> {
    use crate::util::native_x87::X87Chop53 as Fpu;
    let [x, y, z] = velocity.native().map(Fpu::load_f64);
    let (x, y, z) = (x.ok()?, y.ok()?, z.ok()?);
    let atan = |y, x| {
        Some(crate::util::direction_tables::native_atan2_f32(
            Fpu::store_f32(y).ok()?,
            Fpu::store_f32(x).ok()?,
        ))
    };
    let heading = crate::util::direction_tables::facing16_from_angle(atan(Fpu::neg(y), x)?);

    let sum = Fpu::add(Fpu::mul(x, x), Fpu::mul(y, y));
    let sum = Fpu::load_f64(Fpu::store_f64(sum).ok()?).ok()?;
    let horizontal = Fpu::load_f32(crate::util::native_x87::sqrt_approx_f32(sum).ok()?).ok()?;
    let horizontal = Fpu::load_f64(Fpu::store_f64(horizontal).ok()?).ok()?;
    let pitch = crate::util::direction_tables::facing16_from_angle(atan(z, horizontal)?);
    Some([heading, pitch])
}

pub(crate) fn projectile_voxel_matrix(
    velocity: crate::sim::projectile::ProjectileVelocity,
) -> Option<Mat4> {
    let [heading, pitch] = projectile_voxel_angles(velocity)?;
    let heading = voxel_facing_step_u16(heading);
    let pitch = voxel_facing_step_u16(pitch) as i8 - 8;
    let orientation = voxel_barrel_pitch(voxel_body_facing(heading), pitch);

    affine::matrix_product(voxel_camera_view(), orientation)
}

fn voxel_params_draw_rotation(params: &VxlRenderParams, step: u8) -> Mat4 {
    match params.body_tilt {
        Some(BodyTilt::Fly(tilt)) => voxel_crash_rotation(step, tilt),
        Some(BodyTilt::FlyNormal { pitch, roll }) => voxel_normal_fly_rotation(step, pitch, roll),
        Some(BodyTilt::Jumpjet { angles, half_sizes }) => affine::matrix_product(
            voxel_camera_view(),
            voxel_jumpjet_tilt_locomotor_matrix(step, angles, half_sizes),
        )
        .expect("finite tilt matrix"),
        Some(BodyTilt::Rocket(pitch)) => affine::matrix_product(
            voxel_camera_view(),
            voxel_rocket_locomotor_matrix(step, pitch),
        )
        .expect("finite voxel rotation"),

        Some(BodyTilt::Matrix(matrix)) => matrix,
        None if params.barrel_pitch != 0 => voxel_pitched_draw_rotation(
            params.slope_type,
            params.slope_blend,
            step,
            params.barrel_pitch,
        ),
        None => voxel_draw_rotation_for_state(params.slope_type, params.slope_blend, step),
    }
}

pub(crate) fn body_draw_matrix(params: &VxlRenderParams) -> Mat4 {
    voxel_params_draw_rotation(params, voxel_facing_step(params.facing))
}

fn voxel_draw_rotation_for_state(slope_type: u8, blend: Option<VxlSlopeBlend>, step: u8) -> Mat4 {
    if let Some(blend) = blend {
        return BLENDED_ROTATIONS.with(|cache| {
            let mut cache = cache.borrow_mut();
            if let Some(rotations) = cache.get(&blend) {
                return rotations[usize::from(step)];
            }
            if cache.len() >= 1024 {
                cache.clear();
            }
            let slope = compute_slope_blend_rotation(blend);
            let rotations = std::array::from_fn(|facing| {
                voxel_draw_rotation(slope, voxel_body_facing(facing as u8))
            });
            let result = rotations[usize::from(step)];
            cache.insert(blend, rotations);
            result
        });
    }
    static ROTATIONS: std::sync::OnceLock<[[Mat4; 32]; 17]> = std::sync::OnceLock::new();
    let rotations = ROTATIONS.get_or_init(|| {
        std::array::from_fn(|slope| {
            std::array::from_fn(|facing| {
                voxel_draw_rotation(
                    compute_slope_rotation(slope as u8),
                    voxel_body_facing(facing as u8),
                )
            })
        })
    });
    rotations[if slope_type < 17 {
        usize::from(slope_type)
    } else {
        0
    }][usize::from(step)]
}

use crate::util::lepton::MODEL_UNITS_PER_LEPTON_BITS as TURRET_OFFSET_UNITS_PER_LEPTON;

fn turret_offset_units(turret_offset_leptons: i32) -> f32 {
    use crate::util::native_x87::{NativeF64Bits, X87Chop53 as Fpu};
    let product = Fpu::mul(
        Fpu::load_i32(turret_offset_leptons),
        Fpu::load_f64(NativeF64Bits::from_bits(TURRET_OFFSET_UNITS_PER_LEPTON))
            .expect("the offset scale is finite"),
    );
    f32::from_bits(
        Fpu::store_f32(product)
            .expect("a turret offset fits a float")
            .bits(),
    )
}

#[cfg(test)]
pub fn turret_pivot_screen_offset(
    turret_offset_leptons: i32,
    body_facing: u8,
    slope_type: u8,
    scale: f32,
) -> (f32, f32) {
    turret_pivot_screen_offset_for_slope_state(
        turret_offset_leptons,
        body_facing,
        slope_type,
        None,
        scale,
    )
}

pub fn turret_pivot_screen_offset_for_slope_state(
    turret_offset_leptons: i32,
    body_facing: u8,
    slope_type: u8,
    slope_blend: Option<VxlSlopeBlend>,
    scale: f32,
) -> (f32, f32) {
    if turret_offset_leptons == 0 {
        return (0.0, 0.0);
    }
    let chain =
        voxel_draw_rotation_for_state(slope_type, slope_blend, voxel_facing_step(body_facing));
    let offset = Vec3::new(turret_offset_units(turret_offset_leptons), 0.0, 0.0);
    let disp: Vec3 = chain.transform_vector3(offset);
    (disp.x * scale, -disp.y * scale)
}

pub fn barrel_pivot_screen_offset(
    turret_offset_leptons: i32,
    body_facing: u8,
    turret_facing: u8,
    slope_type: u8,
    slope_blend: Option<VxlSlopeBlend>,
    barrel_pitch: i8,
) -> (f32, f32) {
    if turret_offset_leptons == 0 || barrel_pitch == 0 {
        return (0.0, 0.0);
    }
    let slope = slope_blend.map_or_else(
        || compute_slope_rotation(if slope_type < 17 { slope_type } else { 0 }),
        compute_slope_blend_rotation,
    );
    let hull = affine::matrix_product(slope, voxel_body_facing(voxel_facing_step(body_facing)))
        .expect("finite voxel rotation");
    let t = hull.transform_vector3(Vec3::new(
        turret_offset_units(turret_offset_leptons),
        0.0,
        0.0,
    ));
    let pitched = voxel_barrel_pitch(Mat4::IDENTITY, barrel_pitch).transform_vector3(t);
    let turret =
        voxel_draw_rotation_for_state(slope_type, slope_blend, voxel_facing_step(turret_facing));
    let disp = turret.transform_vector3(pitched - t);
    (disp.x, -disp.y)
}

pub fn building_gun_screen_offsets(
    turret_offset: i32,
    facing: u8,
    barrel_pitch: i8,
    recoil: [f32; 2],
) -> [[f32; 2]; 2] {
    let yaw = voxel_body_facing(voxel_facing_step(facing));
    building_gun_translations(turret_offset, yaw, barrel_pitch, recoil).map(|translation| {
        let screen = voxel_camera_view().transform_vector3(translation);
        [screen.x, -screen.y]
    })
}

fn building_gun_translations(
    turret_offset: i32,
    yaw: Mat4,
    barrel_pitch: i8,
    recoil: [f32; 2],
) -> [Vec3; 2] {
    let translation = yaw.transform_vector3(Vec3::new((turret_offset / 8) as f32, 0.0, 0.0));
    let turret = translation - yaw.x_axis.truncate() * recoil[0];
    let pitched = voxel_barrel_pitch(Mat4::IDENTITY, barrel_pitch).transform_vector3(translation);
    let barrel = translation + yaw.transform_vector3(pitched - translation)
        - yaw.x_axis.truncate() * recoil[1];
    [turret, barrel]
}

pub(crate) fn building_gun_draw_matrices(
    turret_offset: i32,
    facing: u8,
    barrel_pitch: i8,
    recoil: [f32; 2],
    has_turret: bool,
) -> [Mat4; 2] {
    let yaw = voxel_body_facing(voxel_facing_step(facing));
    let [turret, barrel] = if has_turret {
        building_gun_translations(turret_offset, yaw, barrel_pitch, recoil)
    } else {
        [Vec3::ZERO; 2]
    };
    let camera = voxel_camera_view();
    [
        camera * Mat4::from_translation(turret) * yaw,
        camera * Mat4::from_translation(barrel) * voxel_barrel_pitch(yaw, barrel_pitch),
    ]
}

#[cfg(all(test, tests_render_s_z))]
#[path = "vxl_building_tests.rs"]
mod building_tests;

const SPRITE_MARGIN: u32 = 2;

const FP_SHIFT: i32 = 16;
const FP_SCALE: f32 = (1 << FP_SHIFT) as f32;

#[derive(Debug, Clone)]
pub struct VxlRenderParams {

    pub frame: u32,

    pub section: Option<usize>,

    pub facing: u8,

    pub slope_type: u8,

    pub slope_blend: Option<VxlSlopeBlend>,

    pub body_tilt: Option<BodyTilt>,

    pub lighting: VxlLighting,

    pub barrel_pitch: i8,

    pub scale: f32,

    pub use_buffer: bool,

    pub ambient: f32,

    pub diffuse: f32,

    pub light_dir: Vec3,
}

impl Default for VxlRenderParams {
    fn default() -> Self {
        let pitch: f32 = 50.0_f32.to_radians();
        let yaw: f32 = 240.0_f32.to_radians();
        let light_dir: Vec3 = Vec3::new(
            yaw.cos() * pitch.cos(),
            yaw.sin() * pitch.cos(),
            pitch.sin(),
        );
        Self {
            frame: 0,
            section: None,
            facing: 0,
            slope_type: 0,
            slope_blend: None,
            body_tilt: None,
            lighting: VxlLighting::BlinnPhong,
            barrel_pitch: 0,
            scale: 1.0,
            use_buffer: false,
            ambient: 0.6,
            diffuse: 0.4,
            light_dir,
        }
    }
}

fn section_indices(vxl: &VxlFile, section: Option<usize>) -> Option<std::ops::Range<usize>> {
    match section {
        Some(index) => {
            vxl.limbs.get(index)?;
            Some(index..index + 1)
        }
        None => Some(0..vxl.limbs.len()),
    }
}

#[derive(Debug, Clone)]
pub struct VxlSprite {

    pub palette_indices: Vec<u8>,

    pub depth: Vec<f32>,

    pub width: u32,

    pub height: u32,

    pub offset_x: f32,

    pub offset_y: f32,

    pub hd: Option<std::sync::Arc<VxlHd>>,
}

#[derive(Debug, Clone)]
pub struct VxlHd {

    pub palette_indices: Vec<u8>,

    pub depth: Vec<f32>,
}

static HD_VOXELS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_hd_voxels(on: bool) {
    HD_VOXELS.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn hd_voxels() -> bool {
    HD_VOXELS.load(std::sync::atomic::Ordering::Relaxed)
}

static HD_POSES: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_hd_poses(on: bool) {
    HD_POSES.store(on, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn hd_poses() -> bool {
    HD_POSES.load(std::sync::atomic::Ordering::Relaxed)
}

type PackedVoxel = u16;

fn pack_voxel(color_index: u8, normal_index: u8) -> PackedVoxel {
    (color_index as u16) << 8 | normal_index as u16
}

fn unpack_color(v: PackedVoxel) -> u8 {
    (v >> 8) as u8
}

fn unpack_normal(v: PackedVoxel) -> u8 {
    (v & 0xFF) as u8
}

fn build_voxel_grid(limb: &VxlLimb) -> Vec<PackedVoxel> {
    let sy: usize = limb.size_y as usize;
    let sz: usize = limb.size_z as usize;
    let total: usize = limb.size_x as usize * sy * sz;
    let mut grid: Vec<PackedVoxel> = vec![0u16; total];
    for v in &limb.voxels {
        let idx: usize = v.x as usize * sy * sz + v.y as usize * sz + v.z as usize;
        grid[idx] = pack_voxel(v.color_index, v.normal_index);
    }
    grid
}

struct AxisIter {
    start: i32,
    end: i32,
    step: i32,
}

impl AxisIter {

    fn iter(&self) -> AxisRange {
        AxisRange {
            current: self.start,
            end: self.end,
            step: self.step,
        }
    }
}

struct AxisRange {
    current: i32,
    end: i32,
    step: i32,
}

impl Iterator for AxisRange {
    type Item = i32;
    fn next(&mut self) -> Option<i32> {
        if self.step > 0 && self.current >= self.end {
            return None;
        }
        if self.step < 0 && self.current <= self.end {
            return None;
        }
        let val: i32 = self.current;
        self.current += self.step;
        Some(val)
    }
}

fn axis_order(size: u8, depth_contribution: f32) -> AxisIter {
    if depth_contribution >= 0.0 {

        AxisIter {
            start: 0,
            end: size as i32,
            step: 1,
        }
    } else {

        AxisIter {
            start: size as i32 - 1,
            end: -1,
            step: -1,
        }
    }
}

pub struct LimbRenderData {
    pub grid: Vec<PackedVoxel>,
    pub combined: Mat4,

    pub model_to_world: Mat4,
    pub vpl_pages: [u8; 256],
    pub normals_mode: u8,
    pub size_x: u8,
    pub size_y: u8,
    pub size_z: u8,
}

pub struct SpriteBounds {
    pub width: u32,
    pub height: u32,
    pub fill_size: i32,
    pub half_fill: i32,
    pub buf_off_x_fp: i32,
    pub buf_off_y_fp: i32,
    pub offset_x: f32,
    pub offset_y: f32,
}

pub fn native_vxl_draw_bounds(
    vxl: &VxlFile,
    hva: Option<&HvaFile>,
    params: &VxlRenderParams,
) -> Option<[i32; 4]> {
    let draw_matrix = voxel_params_draw_rotation(params, voxel_facing_step(params.facing));
    let indices = section_indices(vxl, params.section)?;
    if params.scale == 1.0
        && indices
            .clone()
            .all(|index| vxl.limbs[index].native_spans.is_some())
    {
        let geometry = native::prepare_geometry(
            vxl,
            hva,
            params.frame,
            draw_matrix,
            params.use_buffer,
            params.section,
        )?;
        let [x, y, _, _, width, height] = geometry.rect;
        return Some([x, y, width, height]);
    }
    let mut minimum = [f32::INFINITY; 2];
    let mut maximum = [f32::NEG_INFINITY; 2];
    for limb_index in indices {
        let limb = &vxl.limbs[limb_index];
        if limb.size_x == 0 || limb.size_y == 0 || limb.size_z == 0 {
            return None;
        }
        let sizes = Vec3::new(limb.size_x as f32, limb.size_y as f32, limb.size_z as f32);
        let minimum_model = Vec3::new(limb.bounds[0], limb.bounds[1], limb.bounds[2]);
        let maximum_model = Vec3::new(limb.bounds[3], limb.bounds[4], limb.bounds[5]);
        let section_scale = Mat4::from_scale((maximum_model - minimum_model) / sizes);
        let raw = hva
            .and_then(|h| h.get_transform(params.frame, limb_index as u32))
            .unwrap_or(&limb.transform);
        let section =
            Mat4::from_translation(minimum_model) * hva_to_mat4(raw, limb.scale) * section_scale;
        let combined = draw_matrix * section;
        for corner in 0..8 {
            let point = Vec3::new(
                if corner & 1 != 0 { sizes.x } else { 0.0 },
                if corner & 2 != 0 { sizes.y } else { 0.0 },
                if corner & 4 != 0 { sizes.z } else { 0.0 },
            );
            let projected = combined.transform_point3(point);
            let xy = [projected.x * params.scale, -projected.y * params.scale];
            for axis in 0..2 {
                if !xy[axis].is_finite() {
                    return None;
                }
                minimum[axis] = minimum[axis].min(xy[axis]);
                maximum[axis] = maximum[axis].max(xy[axis]);
            }
        }
    }
    native_draw_bounds_from_extents(minimum, maximum)
}

pub fn native_draw_bounds_from_extents(minimum: [f32; 2], maximum: [f32; 2]) -> Option<[i32; 4]> {
    use crate::util::native_x87::{NativeF32Bits, NativeF64Bits, X87Chop53};

    let mut result = [0; 4];
    for axis in 0..2 {
        if maximum[axis] < minimum[axis] {
            return None;
        }
        let min = X87Chop53::load_f32(NativeF32Bits::from_bits(minimum[axis].to_bits())).ok()?;
        let max = X87Chop53::load_f32(NativeF32Bits::from_bits(maximum[axis].to_bits())).ok()?;
        let half = X87Chop53::load_f64(NativeF64Bits::HALF).ok()?;
        let center = X87Chop53::store_f32(X87Chop53::mul(X87Chop53::add(min, max), half)).ok()?;
        let center =
            i32::try_from(X87Chop53::ftol_i64(X87Chop53::load_f32(center).ok()?).ok()?).ok()?;
        let span = i32::try_from(X87Chop53::ftol_i64(X87Chop53::sub(max, min)).ok()?).ok()?;

        let extent = span.checked_add(8)?;
        result[axis] = center.checked_sub(extent / 2)?;
        result[axis + 2] = extent;
    }
    Some(result)
}

pub fn prepare_limb_data(
    vxl: &VxlFile,
    hva: Option<&HvaFile>,
    params: &VxlRenderParams,
) -> (Vec<LimbRenderData>, f32) {
    let Some(indices) = section_indices(vxl, params.section) else {
        return (Vec::new(), 1.0);
    };

    let facing_step: u8 = voxel_facing_step(params.facing);
    let scale: f32 = params.scale;

    let body_facing: Mat4 = voxel_body_facing(facing_step);

    let slope_mat: Mat4 = params
        .slope_blend
        .map(compute_slope_blend_rotation)
        .unwrap_or_else(|| compute_slope_rotation(params.slope_type));

    let draw_matrix = voxel_params_draw_rotation(params, facing_step);
    let draw_rotation = Mat3::from_mat4(draw_matrix);
    let model_rotation =
        affine::matrix_product(slope_mat, body_facing).expect("finite voxel rotation");
    let mut limb_data: Vec<LimbRenderData> = Vec::new();
    let mut max_footprint: f32 = 1.0;

    for limb_idx in indices {
        let limb = &vxl.limbs[limb_idx];
        if limb.voxels.is_empty() {
            continue;
        }

        let vpl_pages: [u8; 256] = params.lighting.pages(limb.normals_mode, draw_rotation);

        let sx: f32 = if limb.size_x > 0 {
            (limb.bounds[3] - limb.bounds[0]) / limb.size_x as f32
        } else {
            1.0
        };
        let sy: f32 = if limb.size_y > 0 {
            (limb.bounds[4] - limb.bounds[1]) / limb.size_y as f32
        } else {
            1.0
        };
        let sz: f32 = if limb.size_z > 0 {
            (limb.bounds[5] - limb.bounds[2]) / limb.size_z as f32
        } else {
            1.0
        };

        let section_scale: Mat4 = Mat4::from_scale(Vec3::new(sx, sy, sz));
        let section_translate: Mat4 =
            Mat4::from_translation(Vec3::new(limb.bounds[0], limb.bounds[1], limb.bounds[2]));

        let bone_mat: Mat4 = match hva {
            Some(h) => match h.get_transform(params.frame, limb_idx as u32) {
                Some(raw) => hva_to_mat4(raw, limb.scale),
                None => hva_to_mat4(&limb.transform, limb.scale),
            },
            None => hva_to_mat4(&limb.transform, limb.scale),
        };

        let section_transform: Mat4 = section_translate * bone_mat * section_scale;
        let combined: Mat4 = draw_matrix * section_transform;

        let footprint: f32 = compute_voxel_footprint(&combined, scale);
        if footprint > max_footprint {
            max_footprint = footprint;
        }

        let grid: Vec<PackedVoxel> = build_voxel_grid(limb);

        limb_data.push(LimbRenderData {
            grid,
            combined,
            model_to_world: model_rotation * section_transform,
            vpl_pages,
            normals_mode: limb.normals_mode,
            size_x: limb.size_x,
            size_y: limb.size_y,
            size_z: limb.size_z,
        });
    }

    (limb_data, max_footprint)
}

pub const SHADOW_STENCIL_INDEX: u8 = 1;

const SHADOW_LIGHT_OFFSET_PX: f32 = 3.0;

#[cfg(test)]
pub fn render_vxl_shadow(
    vxl: &VxlFile,
    hva: Option<&HvaFile>,
    params: &VxlRenderParams,
) -> VxlSprite {
    if let Some(sprite) = shadow::render(vxl, hva, params, 0, false) {
        return sprite;
    }
    render_legacy_vxl_shadow(vxl, hva, params)
}

pub(crate) fn render_legacy_vxl_shadow(
    vxl: &VxlFile,
    hva: Option<&HvaFile>,
    params: &VxlRenderParams,
) -> VxlSprite {
    let (limbs, _) = prepare_limb_data(vxl, hva, params);
    if limbs.is_empty() {
        return VxlSprite {
            palette_indices: vec![0u8; 4],
            depth: Vec::new(),
            width: 2,
            height: 2,
            offset_x: 0.0,
            offset_y: 0.0,
            hd: None,
        };
    }
    let scale: f32 = params.scale;
    let shift: Mat4 = Mat4::from_translation(Vec3::new(SHADOW_LIGHT_OFFSET_PX, 0.0, 0.0));
    let camera: Mat4 = voxel_camera_view();

    let flat: Vec<LimbRenderData> = limbs
        .iter()
        .map(|ld| LimbRenderData {
            grid: Vec::new(),
            combined: shift * camera * ld.model_to_world,
            model_to_world: ld.model_to_world,
            vpl_pages: ld.vpl_pages,
            normals_mode: ld.normals_mode,
            size_x: ld.size_x,
            size_y: ld.size_y,
            size_z: 1,
        })
        .collect();
    let mut max_footprint: f32 = 1.0;
    for ld in &flat {
        max_footprint = max_footprint.max(compute_voxel_footprint(&ld.combined, scale));
    }
    let bounds: SpriteBounds = compute_sprite_bounds(&flat, scale, max_footprint);
    let width: u32 = bounds.width;
    let height: u32 = bounds.height;
    let mut stencil: Vec<u8> = vec![0u8; (width * height) as usize];
    let fill_size: i32 = bounds.fill_size;
    let half_fill: i32 = bounds.half_fill;

    for (src, ld) in limbs.iter().zip(flat.iter()) {
        let sy: usize = src.size_y as usize;
        let sz: usize = src.size_z as usize;
        for ix in 0..src.size_x {
            for iy in 0..src.size_y {
                let base: usize = ix as usize * sy * sz + iy as usize * sz;
                if !src.grid[base..base + sz].iter().any(|&v| v != 0) {
                    continue;
                }
                let world: Vec3 = ld
                    .combined
                    .transform_point3(Vec3::new(ix as f32, iy as f32, 0.0));
                let sx_fp: i32 = (world.x * scale * FP_SCALE) as i32;
                let sy_fp: i32 = (-world.y * scale * FP_SCALE) as i32;
                let px: i32 = (sx_fp + bounds.buf_off_x_fp) >> FP_SHIFT;
                let py: i32 = (sy_fp + bounds.buf_off_y_fp) >> FP_SHIFT;
                for dy in -half_fill..=(fill_size - 1 - half_fill) {
                    for dx in -half_fill..=(fill_size - 1 - half_fill) {
                        let fx: i32 = px + dx;
                        let fy: i32 = py + dy;
                        if fx < 0 || fy < 0 || fx >= width as i32 || fy >= height as i32 {
                            continue;
                        }
                        stencil[fy as usize * width as usize + fx as usize] = SHADOW_STENCIL_INDEX;
                    }
                }
            }
        }
    }

    VxlSprite {
        palette_indices: stencil,
        depth: Vec::new(),
        width,
        height,
        offset_x: bounds.offset_x,
        offset_y: bounds.offset_y,
        hd: None,
    }
}

pub fn compute_sprite_bounds(
    limb_data: &[LimbRenderData],
    scale: f32,
    max_footprint: f32,
) -> SpriteBounds {
    let fill_size: i32 = max_footprint.ceil().max(1.0) as i32;
    let half_fill: i32 = fill_size / 2;

    let mut min_x_fp: i32 = i32::MAX;
    let mut max_x_fp: i32 = i32::MIN;
    let mut min_y_fp: i32 = i32::MAX;
    let mut max_y_fp: i32 = i32::MIN;

    for ld in limb_data {
        let gx: f32 = (ld.size_x as i32 - 1).max(0) as f32;
        let gy: f32 = (ld.size_y as i32 - 1).max(0) as f32;
        let gz: f32 = (ld.size_z as i32 - 1).max(0) as f32;
        let corners: [Vec3; 8] = [
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(gx, 0.0, 0.0),
            Vec3::new(0.0, gy, 0.0),
            Vec3::new(gx, gy, 0.0),
            Vec3::new(0.0, 0.0, gz),
            Vec3::new(gx, 0.0, gz),
            Vec3::new(0.0, gy, gz),
            Vec3::new(gx, gy, gz),
        ];
        for corner in &corners {
            let world_pos: Vec3 = ld.combined.transform_point3(*corner);
            let sx_fp: i32 = (world_pos.x * scale * FP_SCALE) as i32;
            let sy_fp: i32 = (-world_pos.y * scale * FP_SCALE) as i32;
            if sx_fp < min_x_fp {
                min_x_fp = sx_fp;
            }
            if sx_fp > max_x_fp {
                max_x_fp = sx_fp;
            }
            if sy_fp < min_y_fp {
                min_y_fp = sy_fp;
            }
            if sy_fp > max_y_fp {
                max_y_fp = sy_fp;
            }
        }
    }

    let width: u32 =
        ((max_x_fp - min_x_fp) >> FP_SHIFT) as u32 + 1 + SPRITE_MARGIN * 2 + fill_size as u32;
    let height: u32 =
        ((max_y_fp - min_y_fp) >> FP_SHIFT) as u32 + 1 + SPRITE_MARGIN * 2 + fill_size as u32;

    let margin_fp: i32 = (SPRITE_MARGIN as i32 + half_fill) << FP_SHIFT;
    let buf_off_x_fp: i32 = -min_x_fp + margin_fp;
    let buf_off_y_fp: i32 = -min_y_fp + margin_fp;

    let offset_x: f32 = (min_x_fp >> FP_SHIFT) as f32 - SPRITE_MARGIN as f32 - half_fill as f32;
    let offset_y: f32 = (min_y_fp >> FP_SHIFT) as f32 - SPRITE_MARGIN as f32 - half_fill as f32;

    SpriteBounds {
        width,
        height,
        fill_size,
        half_fill,
        buf_off_x_fp,
        buf_off_y_fp,
        offset_x,
        offset_y,
    }
}

pub fn render_vxl(
    vxl: &VxlFile,
    hva: Option<&HvaFile>,
    params: &VxlRenderParams,
    vpl: Option<&VplFile>,
) -> VxlSprite {
    render_vxl_on(vxl, hva, params, vpl, None)
}

pub(crate) enum VoxelImage<'a> {
    Cpu(VxlSprite),

    Paint {
        vxl: &'a VxlFile,
        hva: Option<&'a HvaFile>,
        params: VxlRenderParams,
        raster: NativeRaster,
    },

    Stencil {
        vxl: &'a VxlFile,
        raster: shadow::StencilRaster,
    },
}

impl VoxelImage<'_> {

    pub fn render_cpu(self, vpl: Option<&VplFile>) -> Option<VxlSprite> {
        match self {
            Self::Cpu(sprite) => Some(sprite),
            Self::Paint {
                vxl, hva, params, ..
            } => Some(render_vxl(vxl, hva, &params, vpl)),
            Self::Stencil { vxl, raster } => shadow::render_raster(vxl, &raster),
        }
    }

    pub fn frame(&self) -> ([u32; 2], [f32; 2]) {
        let rect_frame = |[x, y, _, _, width, height]: [i32; 6]| {
            ([width as u32, height as u32], [x as f32, y as f32])
        };
        match self {
            Self::Cpu(sprite) => (
                [sprite.width, sprite.height],
                [sprite.offset_x, sprite.offset_y],
            ),
            Self::Paint { raster, .. } => rect_frame(raster.rect),
            Self::Stencil { raster, .. } => rect_frame(raster.rect),
        }
    }
}

pub(crate) fn voxel_image<'a>(
    vxl: &'a VxlFile,
    hva: Option<&'a HvaFile>,
    params: &VxlRenderParams,
    vpl: Option<&VplFile>,
) -> VoxelImage<'a> {
    match native::prepare_raster(vxl, hva, params) {
        Some(raster) => VoxelImage::Paint {
            vxl,
            hva,
            params: params.clone(),
            raster,
        },
        None => VoxelImage::Cpu(render_vxl(vxl, hva, params, vpl)),
    }
}

pub(crate) fn render_vxl_on(
    vxl: &VxlFile,
    hva: Option<&HvaFile>,
    params: &VxlRenderParams,
    vpl: Option<&VplFile>,
    depth: Option<&mut DepthMap>,
) -> VxlSprite {
    if let Some(draw) = prepare_native_draw(vxl, hva, params, vpl, depth)
        && let Some(sprite) = draw.render_cpu()
    {
        return sprite;
    }

    render_vxl_legacy(vxl, hva, params, vpl)
}

fn render_vxl_legacy(
    vxl: &VxlFile,
    hva: Option<&HvaFile>,
    params: &VxlRenderParams,
    vpl: Option<&VplFile>,
) -> VxlSprite {
    let scale: f32 = params.scale;

    let (limb_data, max_footprint) = prepare_limb_data(vxl, hva, params);

    if limb_data.is_empty() {
        return VxlSprite {
            palette_indices: vec![0],
            depth: vec![f32::NEG_INFINITY],
            width: 1,
            height: 1,
            offset_x: 0.0,
            offset_y: 0.0,
            hd: None,
        };
    }

    let bounds: SpriteBounds = compute_sprite_bounds(&limb_data, scale, max_footprint);
    let width: u32 = bounds.width;
    let height: u32 = bounds.height;
    let pixel_count: usize = width as usize * height as usize;

    let mut palette_indices: Vec<u8> = vec![0u8; pixel_count];
    let mut depth_buf: Vec<f32> = vec![f32::NEG_INFINITY; pixel_count];

    let fill_size: i32 = bounds.fill_size;
    let half_fill: i32 = bounds.half_fill;
    let buf_off_x_fp: i32 = bounds.buf_off_x_fp;
    let buf_off_y_fp: i32 = bounds.buf_off_y_fp;

    for ld in &limb_data {

        let depth_x: f32 = ld.combined.transform_vector3(Vec3::X).z;
        let depth_y: f32 = ld.combined.transform_vector3(Vec3::Y).z;
        let depth_z: f32 = ld.combined.transform_vector3(Vec3::Z).z;

        let iter_x: AxisIter = axis_order(ld.size_x, depth_x);
        let iter_y: AxisIter = axis_order(ld.size_y, depth_y);
        let iter_z: AxisIter = axis_order(ld.size_z, depth_z);

        let sy: usize = ld.size_y as usize;
        let sz: usize = ld.size_z as usize;

        for ix in iter_x.iter() {
            for iy in iter_y.iter() {
                for iz in iter_z.iter() {
                    let grid_idx: usize = ix as usize * sy * sz + iy as usize * sz + iz as usize;
                    let packed: PackedVoxel = ld.grid[grid_idx];
                    if packed == 0 {
                        continue;
                    }

                    let color_index: u8 = unpack_color(packed);
                    let normal_index: u8 = unpack_normal(packed);

                    let final_color_index: u8 = match vpl {
                        Some(vpl_file) => {
                            let page: u8 = ld.vpl_pages[normal_index as usize];
                            vpl_file.get_palette_index(page, color_index)
                        }
                        None => color_index,
                    };

                    let final_color_index: u8 = if final_color_index == 0 {
                        color_index
                    } else {
                        final_color_index
                    };

                    let center: Vec3 = Vec3::new(ix as f32, iy as f32, iz as f32);
                    let world_pos: Vec3 = ld.combined.transform_point3(center);
                    let depth: f32 = world_pos.z;

                    let sx_fp: i32 = (world_pos.x * scale * FP_SCALE) as i32;
                    let sy_fp: i32 = (-world_pos.y * scale * FP_SCALE) as i32;
                    let px: i32 = (sx_fp + buf_off_x_fp) >> FP_SHIFT;
                    let py: i32 = (sy_fp + buf_off_y_fp) >> FP_SHIFT;

                    for dy in -half_fill..=(fill_size - 1 - half_fill) {
                        for dx in -half_fill..=(fill_size - 1 - half_fill) {
                            let fx: i32 = px + dx;
                            let fy: i32 = py + dy;
                            if fx < 0 || fy < 0 || fx >= width as i32 || fy >= height as i32 {
                                continue;
                            }
                            let buf_idx: usize = fy as usize * width as usize + fx as usize;
                            if depth < depth_buf[buf_idx] {
                                continue;
                            }
                            depth_buf[buf_idx] = depth;
                            palette_indices[buf_idx] = final_color_index;
                        }
                    }
                }
            }
        }
    }

    VxlSprite {
        palette_indices,
        depth: depth_buf,
        width,
        height,
        offset_x: bounds.offset_x,
        offset_y: bounds.offset_y,
        hd: None,
    }
}

pub fn compute_voxel_footprint(combined: &Mat4, scale: f32) -> f32 {
    let origin: Vec3 = combined.transform_point3(Vec3::ZERO);
    let mut max_dist: f32 = 0.0;
    for axis in &[Vec3::X, Vec3::Y, Vec3::Z] {
        let projected: Vec3 = combined.transform_point3(*axis);
        let dx: f32 = (projected.x - origin.x) * scale;
        let dy: f32 = (projected.y - origin.y) * scale;
        let dist: f32 = (dx * dx + dy * dy).sqrt();
        if dist > max_dist {
            max_dist = dist;
        }
    }
    max_dist
}

pub fn hva_to_mat4(raw: &[f32; 12], limb_scale: f32) -> Mat4 {
    Mat4::from_cols(
        Vec4::new(raw[0], raw[4], raw[8], 0.0),
        Vec4::new(raw[1], raw[5], raw[9], 0.0),
        Vec4::new(raw[2], raw[6], raw[10], 0.0),
        Vec4::new(
            raw[3] * limb_scale,
            raw[7] * limb_scale,
            raw[11] * limb_scale,
            1.0,
        ),
    )
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;
    use crate::assets::vxl_file::{VxlLimb, VxlVoxel};
    use crate::sim::movement::slope_transition::SLOPE_TRANSITION_FRAMES;

    #[test]
    fn native_draw_rectangle_matches_executed_754510_vectors() {

        let vectors = [
            ([-10.25, -6.75, 11.75, 8.5], [-15, -11, 30, 23]),
            ([-0.5, -0.5, 0.5, 0.5], [-4, -4, 9, 9]),
            ([-10.0, -20.0, 10.0, 20.0], [-14, -24, 28, 48]),
            ([-3.9, -2.9, 8.1, 7.1], [-8, -7, 20, 18]),
            ([0.0, 0.0, 30.0, 16.0], [-4, -4, 38, 24]),
            ([-20.0, -11.0, -5.0, -2.0], [-23, -14, 23, 17]),
            ([-1.1, -1.1, 1.0, 1.0], [-5, -5, 10, 10]),
            ([1.1, 1.1, 4.0, 4.0], [-3, -3, 10, 10]),
            ([-16.75, -9.5, 27.5, 21.25], [-21, -14, 52, 38]),
            ([-0.1, -0.1, 0.2, 0.2], [-4, -4, 8, 8]),
        ];
        for ([min_x, min_y, max_x, max_y], expected) in vectors {
            assert_eq!(
                native_draw_bounds_from_extents([min_x, min_y], [max_x, max_y]),
                Some(expected),
                "extents {min_x},{min_y}..{max_x},{max_y}"
            );
        }
    }

    #[test]
    fn native_draw_bounds_use_model_extents_even_when_grid_or_opaque_pixels_change() {
        let mut model = make_test_vxl();
        model.limbs[0].bounds = [-12.0, -8.0, -3.0, 12.0, 8.0, 7.0];
        let params = VxlRenderParams {
            facing: 40,
            slope_type: 3,
            ..Default::default()
        };
        let original = native_vxl_draw_bounds(&model, None, &params).unwrap();

        model.limbs[0].size_x = 4;
        model.limbs[0].size_y = 4;
        model.limbs[0].size_z = 4;
        model.limbs[0].voxels.clear();
        assert_eq!(
            native_vxl_draw_bounds(&model, None, &params),
            Some(original)
        );
        let mut second = make_test_vxl().limbs.remove(0);
        second.bounds = model.limbs[0].bounds;
        second.bounds[1] += 40.0;
        second.bounds[4] += 40.0;
        model.limbs.push(second);
        let expanded = native_vxl_draw_bounds(&model, None, &params).unwrap();
        assert!(expanded[2] > original[2] || expanded[3] > original[3]);
        assert!(native_draw_bounds_from_extents([f32::NAN, 0.0], [1.0, 1.0]).is_none());
    }

    #[test]
    fn blended_rotation_cache_preserves_exact_inputs_and_fallbacks() {
        for blend in [
            VxlSlopeBlend {
                from_slope: 0,
                to_slope: 4,
                phase_num: -1,
                phase_den: 3,
            },
            VxlSlopeBlend {
                from_slope: 0,
                to_slope: 4,
                phase_num: 1,
                phase_den: 3,
            },
            VxlSlopeBlend {
                from_slope: 0,
                to_slope: 4,
                phase_num: 2,
                phase_den: 3,
            },
            VxlSlopeBlend {
                from_slope: 4,
                to_slope: 0,
                phase_num: 1,
                phase_den: 3,
            },
            VxlSlopeBlend {
                from_slope: 99,
                to_slope: 20,
                phase_num: 1,
                phase_den: 0,
            },
        ] {
            for step in 0..32 {
                let expected = voxel_draw_rotation(
                    compute_slope_blend_rotation(blend),
                    voxel_body_facing(step),
                );
                for _ in 0..2 {
                    let actual = voxel_draw_rotation_for_state(0, Some(blend), step);
                    assert_eq!(
                        actual.to_cols_array().map(f32::to_bits),
                        expected.to_cols_array().map(f32::to_bits)
                    );
                }
            }
        }
    }

    fn make_test_vxl() -> VxlFile {
        let identity: [f32; 12] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        VxlFile {
            limb_count: 1,
            body_size: 0,
            palette: vec![[0; 3]; 256],
            limbs: vec![VxlLimb {
                native_spans: None,
                name: "body".to_string(),
                scale: 1.0,
                bounds: [-1.0, -1.0, -1.0, 1.0, 1.0, 1.0],
                transform: identity,
                size_x: 2,
                size_y: 2,
                size_z: 2,
                normals_mode: 4,
                voxels: vec![
                    VxlVoxel {
                        x: 1,
                        y: 1,
                        z: 1,
                        color_index: 10,
                        normal_index: 0,
                    },
                    VxlVoxel {
                        x: 0,
                        y: 0,
                        z: 0,
                        color_index: 20,
                        normal_index: 1,
                    },
                ],
            }],
        }
    }

    #[test]
    fn shadow_marks_every_occupied_column_and_nothing_else() {

        let vxl: VxlFile = make_test_vxl();
        let params: VxlRenderParams = VxlRenderParams::default();
        let shadow: VxlSprite = render_vxl_shadow(&vxl, None, &params);
        let lit: usize = shadow.palette_indices.iter().filter(|&&b| b != 0).count();
        assert!(lit > 0, "shadow must have pixels");
        assert!(
            shadow
                .palette_indices
                .iter()
                .all(|&b| b == 0 || b == SHADOW_STENCIL_INDEX),
            "shadow bytes are a stencil, not palette indices"
        );
        assert!(shadow.depth.is_empty());

        let mut wide: VxlFile = make_test_vxl();
        {
            let limb = &mut wide.limbs[0];
            limb.size_x = 8;
            limb.size_y = 8;
            limb.bounds = [-4.0, -4.0, -1.0, 4.0, 4.0, 1.0];
            limb.voxels[0].x = 7;
            limb.voxels[0].y = 7;
        }
        let shadow_wide: VxlSprite = render_vxl_shadow(&wide, None, &params);
        let lit: usize = shadow_wide
            .palette_indices
            .iter()
            .filter(|&&b| b != 0)
            .count();
        let mut one: VxlFile = make_test_vxl();
        {
            let limb = &mut one.limbs[0];
            limb.size_x = 8;
            limb.size_y = 8;
            limb.bounds = [-4.0, -4.0, -1.0, 4.0, 4.0, 1.0];
            limb.voxels[0].x = 7;
            limb.voxels[0].y = 7;
            limb.voxels.retain(|v| !(v.x == 0 && v.y == 0));
        }
        let shadow_one: VxlSprite = render_vxl_shadow(&one, None, &params);
        let lit_one: usize = shadow_one
            .palette_indices
            .iter()
            .filter(|&&b| b != 0)
            .count();
        assert!(lit_one < lit, "{lit_one} vs {lit}");
    }

    fn assert_mat4_close(actual: Mat4, expected: Mat4, epsilon: f32) {
        let actual_cols = actual.to_cols_array();
        let expected_cols = expected.to_cols_array();
        for (idx, (a, e)) in actual_cols.iter().zip(expected_cols.iter()).enumerate() {
            assert!(
                (*a - *e).abs() <= epsilon,
                "matrix element {} mismatch: got {}, expected {}",
                idx,
                a,
                e
            );
        }
    }

    #[test]
    fn test_vxl_simple_slope_applies_after_body_facing_before_camera() {
        let vxl = make_test_vxl();

        let params = VxlRenderParams {
            facing: 32,
            slope_type: 4,
            ..Default::default()
        };

        let (limbs, _) = prepare_limb_data(&vxl, None, &params);
        let combined = limbs[0].combined;

        let camera_view = voxel_camera_view();
        let body_facing = voxel_body_facing(voxel_facing_step(params.facing));
        let section_transform = Mat4::from_translation(Vec3::new(-1.0, -1.0, -1.0));
        let slope_mat = compute_slope_rotation(params.slope_type);
        let expected = camera_view * slope_mat * body_facing * section_transform;

        assert_mat4_close(combined, expected, 1e-6);

        let old_body_local_order = camera_view * body_facing * slope_mat * section_transform;
        let sample = Vec3::new(0.25, 0.75, -0.5);
        let new_point = combined.transform_point3(sample);
        let old_point = old_body_local_order.transform_point3(sample);
        assert!(
            (new_point - old_point).length() > 0.01,
            "sloped facing 32 must not use the old body-local slope order"
        );
    }

    #[test]
    fn test_voxel_facing_quantizes_to_32_steps_with_round_half_up() {

        assert_eq!(voxel_facing_step(0), 0);
        assert_eq!(voxel_facing_step(3), 0);
        assert_eq!(voxel_facing_step(4), 1, "round-half-up boundary");
        assert_eq!(voxel_facing_step(8), 1);
        assert_eq!(voxel_facing_step(64), 8, "east");
        assert_eq!(voxel_facing_step(128), 16, "south");
        assert_eq!(voxel_facing_step(192), 24, "west");
        assert_eq!(voxel_facing_step(252), 0, "wraps to north, not 32");
        assert_eq!(voxel_facing_step(255), 0);

        for step in 0..32u8 {
            assert_eq!(
                voxel_facing_step(step * 8),
                step,
                "bucket {} representative",
                step
            );
        }

        for facing in 0..=255u8 {
            assert_eq!(
                voxel_facing_step_u16(u16::from(facing) << 8),
                voxel_facing_step(facing),
                "8-bit and 16-bit quantization disagree at facing {}",
                facing
            );
        }
    }

    fn row_major_matrix(words: impl IntoIterator<Item = u32>) -> Mat4 {
        let words: Vec<u32> = words.into_iter().collect();
        assert_eq!(words.len(), 12, "a 3x4 matrix");
        let mut matrix = Mat4::IDENTITY;
        for row in 0..3 {
            for col in 0..4 {
                matrix.col_mut(col)[row] = f32::from_bits(words[row * 4 + col]);
            }
        }
        matrix
    }

    fn native_matrix(bits: &serde_json::Value) -> Mat4 {
        row_major_matrix(
            bits.as_array()
                .unwrap()
                .iter()
                .map(|word| word.as_u64().unwrap() as u32),
        )
    }

    fn native_words(words: &serde_json::Value) -> Mat4 {
        row_major_matrix(
            words
                .as_str()
                .expect("matrix words")
                .split(' ')
                .map(|word| u32::from_str_radix(word, 16).expect("hex word")),
        )
    }

    #[test]
    fn drive_ship_slope_negative_one_third_extrapolates_without_lower_clamp() {
        let negative = compute_slope_blend_rotation(VxlSlopeBlend {
            from_slope: 4,
            to_slope: 8,
            phase_num: -1,
            phase_den: SLOPE_TRANSITION_FRAMES,
        });
        let from = compute_slope_rotation(4);
        let sample = Vec3::new(0.25, 0.75, 1.0);
        assert!(
            (negative.transform_point3(sample) - from.transform_point3(sample)).length() > 0.001,
            "native signed -1/3 phase must reach SLERP instead of clamping to the source"
        );
    }

    #[test]
    fn a_tunnel_dig_pose_rotates_without_the_drive_support_offsets() {
        use std::f32::consts::FRAC_PI_2;
        let half_sizes = [30.0, 20.0];
        let tunnel = GroundPose {
            angles: [0., 0.],
            tunnel_tilt: Some(FRAC_PI_2),
            body_facing: 0,
            slope_blend: None,
            turret_offset: 0,
        };
        let body = ground_unit_pose_matrices(0, tunnel, half_sizes, 0, 0)[0];
        assert_eq!(
            body.w_axis.truncate(),
            glam::Vec3::ZERO,
            "a vertical dig tilt keeps the body's origin on the ground"
        );
        let drive = GroundPose {
            tunnel_tilt: None,
            angles: [0., FRAC_PI_2],
            ..tunnel
        };
        let lifted = ground_unit_pose_matrices(0, drive, half_sizes, 0, 0)[0];
        assert!(
            lifted.w_axis.truncate().length() > 1.0,
            "the Drive arm lifts and shifts the same tilt: {:?}",
            lifted.w_axis
        );
        let level = ground_unit_pose_matrices(
            0,
            GroundPose {
                tunnel_tilt: Some(0.0),
                ..tunnel
            },
            half_sizes,
            0,
            0,
        )[0];
        let plain = affine::matrix_product(voxel_camera_view(), voxel_body_facing(0))
            .expect("finite level body");
        for col in 0..4 {
            for row in 0..3 {
                assert!(
                    (level.col(col)[row] - plain.col(col)[row]).abs() < 1e-6,
                    "a level tunnel draws the plain facing: [{row}][{col}]"
                );
            }
        }
    }
}

#[cfg(all(
    test,
    any(
        tests_render_s_z,
        tests_app_presentation_instances,
        tests_app_presentation_render
    )
))]
#[path = "ship_pose_tests.rs"]
pub(crate) mod ship_pose_tests;
