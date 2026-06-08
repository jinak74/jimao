pub const DEFAULT_Z: i32 = 0x8000;

#[derive(Debug, Default)]
pub struct ZSeed {

    view: Option<[i32; 4]>,

    pan: i32,

    redraw: bool,
}

impl ZSeed {

    pub fn frame(&mut self, view: [i32; 4]) -> i32 {
        let [left, top, width, height] = view;
        let redraw = std::mem::take(&mut self.redraw);
        match self.view {
            Some([last_left, last_top, last_width, last_height])
                if [last_width, last_height] == [width, height] =>
            {
                let [dx, dy] = [left.wrapping_sub(last_left), top.wrapping_sub(last_top)];
                if !redraw && dx.wrapping_abs() < width && dy.wrapping_abs() < height {
                    self.pan = self.pan.wrapping_add(dy);
                }
            }
            Some(_) => self.pan = 0,
            None => {}
        }
        self.view = Some(view);
        self.pan
    }

    pub fn pan(&self) -> i32 {
        self.pan
    }

    pub fn seed(&self) -> i32 {
        DEFAULT_Z.wrapping_sub(self.pan)
    }

    pub fn complete_redraw(&mut self) {
        self.redraw = true;
    }

    pub fn reset(&mut self) {
        self.pan = 0;
        self.redraw = true;
    }
}

pub const STORED_DEPTH_CLEAR: f32 = 1.0;

pub const EMPTY_Z: u16 = u16::MAX;

#[cfg(test)]
pub fn stored_depth(z: u16) -> f32 {
    f32::from(z) / f32::from(u16::MAX)
}

#[cfg(test)]
pub fn stored_z(depth: f32) -> u16 {
    (depth * f32::from(u16::MAX)).round() as u16
}

pub const SHP_DRAW_Z_ADJUST_PX: i32 = -2;

pub const HEIGHT_LEVEL_PX: i32 = crate::map::terrain::HEIGHT_STEP as i32;

pub const TILE_HEIGHT_ROWS: i32 = crate::map::terrain::TILE_HEIGHT as i32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ZGradientEntry {

    pub quantise: i32,

    pub increment: i32,

    pub threshold: i32,

    pub step_dir: i32,

    pub top_seeded: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum ZGradient {

    Flat = 0,

    Moderate = 1,

    Vertical = 2,
}

pub const GRADIENT_TABLE: [ZGradientEntry; 3] = [
    ZGradientEntry {
        quantise: 1,
        increment: 1,
        threshold: 1,
        step_dir: -1,
        top_seeded: true,
    },
    ZGradientEntry {
        quantise: 3,
        increment: 2,
        threshold: 3,
        step_dir: -1,
        top_seeded: true,
    },
    ZGradientEntry {
        quantise: 3,
        increment: 1,
        threshold: 3,
        step_dir: 1,
        top_seeded: false,
    },
];

impl ZGradient {
    pub const fn entry(self) -> ZGradientEntry {
        GRADIENT_TABLE[self as usize]
    }

    pub const fn from_index(index: u32) -> Self {
        match index & 0xFF {
            1 => Self::Moderate,
            2 => Self::Vertical,
            _ => Self::Flat,
        }
    }
}

pub const Z_GRADIENT_ZSHAPE_FLAG: u32 = 0x100;

pub const Z_GRADIENT_ZSHAPE_CLIP_FLAG: u32 = 0x200;

pub const Z_GRADIENT_VOXEL_BRIDGE_SPLIT_FLAG: u32 = 0x400;

pub const Z_GRADIENT_VOXEL_VIEW_CLIP_FLAG: u32 = 0x1000;

pub const fn unit_composite(packed_gradient: u32) -> bool {
    packed_gradient & (Z_GRADIENT_LINEAR_SHAPE_FLAG | Z_GRADIENT_VOXEL_VIEW_CLIP_FLAG)
        == Z_GRADIENT_VOXEL_VIEW_CLIP_FLAG
}

pub const Z_GRADIENT_RAW_FRAME_FLAG: u32 = 0x4000;

pub const fn shp_frame_flag(extended: bool) -> u32 {
    if extended {
        0
    } else {
        Z_GRADIENT_RAW_FRAME_FLAG
    }
}

pub fn shp_seed_rows(rows: [i32; 2], packed_gradient: u32, view: [i32; 2]) -> [i32; 2] {
    let raw = packed_gradient & Z_GRADIENT_RAW_FRAME_FLAG != 0;
    let mut rows = rows;
    if raw || ZGradient::from_index(packed_gradient).entry().top_seeded {
        rows[0] = rows[0].max(view[0]);
    }
    if raw {
        rows[1] = rows[1].min(view[1]);
    }
    rows
}

pub const Z_GRADIENT_LINEAR_SHAPE_FLAG: u32 = 0x800;

pub fn pack_overlay_z_gradient(gradient: ZGradient, slope: u8, stride: u16) -> u32 {
    debug_assert!((1..=4).contains(&slope));
    pack_z_gradient(gradient, true)
        | Z_GRADIENT_LINEAR_SHAPE_FLAG
        | (u32::from(slope - 1) << 12)
        | (u32::from(stride) << 16)
}

pub const fn pack_voxel_z_gradient(gradient: ZGradient, bridge_split: bool) -> u32 {
    gradient as u32
        | Z_GRADIENT_VOXEL_VIEW_CLIP_FLAG
        | if bridge_split {
            Z_GRADIENT_VOXEL_BRIDGE_SPLIT_FLAG
        } else {
            0
        }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoxelDepthRegion {
    pub top: i32,
    pub height: i32,
    pub gradient: ZGradient,
    pub z_adjust: i32,
}

pub fn voxel_depth_region(
    rect: [i32; 2],
    packed_gradient: u32,
    z_adjust: i32,
    world_row: i32,
    clip: [i32; 2],
) -> Option<VoxelDepthRegion> {
    let [mut top, mut height] = rect;
    let mut gradient = ZGradient::from_index(packed_gradient);
    let mut z_adjust = z_adjust;
    if packed_gradient & Z_GRADIENT_VOXEL_BRIDGE_SPLIT_FLAG != 0 {
        if height > 16 {
            let boundary = top + height - 16;
            if world_row < boundary {
                height -= 16;
                gradient = ZGradient::Flat;
                z_adjust -= 5;
            } else {
                top = boundary;
                height = 16;
                gradient = ZGradient::Vertical;
            }
        }
    }
    if packed_gradient & (Z_GRADIENT_VOXEL_BRIDGE_SPLIT_FLAG | Z_GRADIENT_VOXEL_VIEW_CLIP_FLAG) != 0
    {
        let bottom = (top + height).min(clip[1]);
        top = top.max(clip[0]);
        height = bottom - top;
    }
    (height > 0 && world_row >= top && world_row < top + height).then_some(VoxelDepthRegion {
        top,
        height,
        gradient,
        z_adjust,
    })
}

pub(crate) fn shp_candidate_may_be_negative(
    rect: [i32; 2],
    z_adjust: i32,
    z_origin_row: i32,
) -> bool {
    let [top, height] = rect.map(i64::from);

    let first = i64::from(DEFAULT_Z) - (top - i64::from(z_origin_row)) + 1;
    let last = first - height - 1;
    first.div_euclid(0x1_0000) != last.div_euclid(0x1_0000)
        || last.rem_euclid(0x1_0000) + i64::from(z_adjust) - height - 3 - 127 < 0
}

pub(crate) fn voxel_depth_range(
    rect: [i32; 2],
    packed_gradient: u32,
    z_adjust: i32,
    z_origin_row: i32,
    clip: [i32; 2],
) -> Option<[i32; 2]> {
    let [top, height] = rect;
    if height <= 0 {
        return None;
    }
    let bottom = top.checked_add(height)?;

    height.checked_mul(2)?;

    z_adjust.checked_add(i32::from(u16::MAX))?;
    z_adjust.checked_sub(5)?.checked_sub(height)?;
    let split = bottom.checked_sub(16)?;
    let probes = [
        top,
        bottom - 1,
        split.checked_sub(1)?,
        split,
        clip[0],
        clip[1].checked_sub(1)?,
    ];
    let count = if packed_gradient & Z_GRADIENT_VOXEL_BRIDGE_SPLIT_FLAG != 0 {
        probes.len()
    } else if packed_gradient & Z_GRADIENT_VOXEL_VIEW_CLIP_FLAG != 0 {

        probes.len()
    } else {
        1
    };
    let mut range: Option<[i32; 2]> = None;
    for &world_row in &probes[..count] {
        let Some(region) = voxel_depth_region(rect, packed_gradient, z_adjust, world_row, clip)
        else {
            continue;
        };
        let screen_top = region.top.checked_sub(z_origin_row)?;

        DEFAULT_Z
            .checked_sub(region.height)?
            .checked_sub(screen_top)?
            .checked_add(1)?;
        for row in [0, region.height - 1] {
            let value = sprite_row_z(
                region.gradient,
                screen_top,
                region.height,
                region.z_adjust,
                row,
            );
            range = Some(match range {
                Some([min, max]) => [min.min(value), max.max(value)],
                None => [value, value],
            });
        }
    }
    range
}

pub const fn pack_building_z_gradient(zshape: bool, extended: bool) -> u32 {
    pack_z_gradient(ZGradient::Vertical, zshape && extended)
        | if zshape {
            Z_GRADIENT_ZSHAPE_CLIP_FLAG
        } else {
            0
        }
}

pub const fn pack_z_gradient(gradient: ZGradient, zshape: bool) -> u32 {
    (gradient as u32) | if zshape { Z_GRADIENT_ZSHAPE_FLAG } else { 0 }
}

pub fn sprite_seed_z(
    gradient: ZGradient,
    screen_top: i32,
    height: i32,
    z_adjust: i32,
) -> (i32, i32) {
    let entry = gradient.entry();
    if entry.top_seeded {

        let raw = ((DEFAULT_Z - screen_top) & 0xFFFF) + z_adjust;
        ((raw / entry.quantise) * entry.quantise, 0)
    } else {

        let step = entry.threshold / entry.increment;
        let raw = ((DEFAULT_Z - height - screen_top + 1) & 0xFFFF) + z_adjust;
        let mut z = (raw / step) * step - height / step;
        let mut accum = entry.threshold - height % step;
        if accum == entry.threshold {
            accum = 0;
            z += entry.step_dir;
        }
        (z, accum)
    }
}

pub fn sprite_row_z(
    gradient: ZGradient,
    screen_top: i32,
    height: i32,
    z_adjust: i32,
    row: i32,
) -> i32 {
    let entry = gradient.entry();
    let (seed, accum) = sprite_seed_z(gradient, screen_top, height, z_adjust);
    let steps = (accum + row.max(0) * entry.increment) / entry.threshold;
    seed + entry.step_dir * steps
}

#[cfg(test)]
pub fn zshape_seed_z(gradient: ZGradient, screen_top: i32, height: i32, z_adjust: i32) -> i32 {
    if gradient.entry().top_seeded {
        sprite_seed_z(gradient, screen_top, height, z_adjust).0
    } else {
        ((DEFAULT_Z - height - screen_top + 1) & 0xFFFF) + z_adjust
    }
}

#[cfg(test)]
pub fn tile_base_z(screen_top: i32, height_level: i32) -> i32 {
    ((DEFAULT_Z - screen_top - TILE_HEIGHT_ROWS) & 0xFFFF) - (TILE_HEIGHT_ROWS * height_level) / 2
}

pub fn ground_anchored_z_adjust(height_level: i32, class_term: i32) -> i32 {
    class_term - HEIGHT_LEVEL_PX * height_level
}

pub const ZSHAPE_ANCHOR: (i32, i32) = (0xC6, 0x1BE);

pub const FOGGED_ZSHAPE_ANCHOR: (i32, i32) = (0x90, 0xAC);

pub const ZSHAPE_MAX_FOUNDATION_WIDTH: u16 = 7;

pub fn zshape_origin(
    anchor: (i32, i32),
    draw_point: (i32, i32),
    foundation: (u16, u16),
    point_move: (i32, i32),
    frame: (i32, i32),
) -> (i32, i32) {
    let w = i32::from(foundation.0.max(1)) - 1;
    let h = i32::from(foundation.1.max(1)) - 1;

    let far_corner = (
        (w - h) * (crate::map::terrain::TILE_WIDTH as i32 / 2),
        (w + h) * HEIGHT_LEVEL_PX,
    );
    let offset = (
        anchor.0 + point_move.0 - far_corner.0,
        anchor.1 + point_move.1 - far_corner.1,
    );
    (
        draw_point.0 - offset.0 - frame.0,
        draw_point.1 - offset.1 - frame.1,
    )
}

pub fn zshape_lead_skip(view_left: i32, left: f32) -> f32 {
    view_left
        .saturating_sub(left.round_ties_even() as i32)
        .max(0) as f32
}

pub fn zshape_skip_overshoot(row: &[u8], skip: usize) -> u8 {
    let width = row.len();
    if skip == 0 || skip >= width || row[skip - 1] != 0 {
        return 0;
    }

    let start = row[..skip - 1]
        .iter()
        .rposition(|&index| index != 0)
        .map_or(0, |drawn| drawn + 1);
    let run_end = (start + ((skip - 1 - start) / 255 + 1) * 255).min(width);
    let end = row[skip..run_end]
        .iter()
        .position(|&index| index != 0)
        .map_or(run_end, |drawn| skip + drawn);
    (end - skip) as u8
}

pub fn zshape_remap(byte: u8) -> i8 {
    if byte == 0 {
        0
    } else {
        byte.wrapping_sub(0x41) as i8
    }
}

pub const ZSHAPE_TEXEL_BIAS: i32 = 128;

pub fn depth_for_row(row: f32, origin_y: f32, world_height: f32) -> f32 {
    (1.0 - (row - origin_y) / world_height.max(1.0)).clamp(0.001, 0.999)
}

#[cfg(test)]
pub fn depth_for_native_z(z: i32, camera_y: i32, origin_y: f32, world_height: f32) -> f32 {
    depth_for_row((DEFAULT_Z - z + camera_y) as f32, origin_y, world_height)
}

#[cfg(all(test, tests_render_a_r))]
mod tests {

    #[test]
    fn a_skip_ending_inside_a_transparent_run_trails_to_the_runs_end() {
        use super::zshape_skip_overshoot;

        assert_eq!(zshape_skip_overshoot(&[0, 0, 0, 0, 33, 33, 33, 33], 2), 2);

        let mut row = vec![0; 320];
        row[300..].fill(33);
        assert_eq!(zshape_skip_overshoot(&row, 10), 245);

        row[4] = 33;
        assert_eq!(zshape_skip_overshoot(&row, 10), 250);

        assert_eq!(zshape_skip_overshoot(&[33, 0, 0, 33], 1), 0);
        assert_eq!(zshape_skip_overshoot(&[0, 0, 33], 3), 0);
        assert_eq!(zshape_skip_overshoot(&[0, 0, 33], 0), 0);
    }

    #[test]
    fn voxel_candidate_envelope_covers_existing_regions_and_shader_clip_boundaries() {
        for rect in [[43, 15], [43, 48], [-10, 64]] {
            for gradient in [
                pack_voxel_z_gradient(ZGradient::Flat, false),
                pack_voxel_z_gradient(ZGradient::Vertical, false),
                pack_voxel_z_gradient(ZGradient::Vertical, true),
            ] {
                for clip in [[0, 96], [48, 62], [-5, 10], [200, 300]] {
                    for camera in [0, -32725] {
                        let range = voxel_depth_range(rect, gradient, -65, camera, clip);
                        for world_row in rect[0]..rect[0] + rect[1] {
                            if let Some(region) =
                                voxel_depth_region(rect, gradient, -65, world_row, clip)
                            {
                                let value = sprite_row_z(
                                    region.gradient,
                                    region.top - camera,
                                    region.height,
                                    region.z_adjust,
                                    world_row - region.top,
                                );
                                let [min, max] = range.expect("an admitted region has an envelope");
                                assert!(
                                    min <= value && value <= max,
                                    "{rect:?}/{gradient}/{clip:?}/{world_row}: {range:?} misses{value}"
                                );
                            }
                        }
                    }
                }
            }
        }
        assert!(voxel_depth_range([43, 15], 0, -65, 0, [0, 96]).unwrap()[0] >= 0);
        assert!(voxel_depth_range([43, 15], 0, -65, -32725, [-32725, -32629]).unwrap()[1] < 0);
        assert_eq!(voxel_depth_range([i32::MAX, 15], 0, -65, 0, [0, 96]), None);
    }

    #[test]
    fn the_seed_pans_with_small_moves_alone() {
        let mut seed = ZSeed::default();
        let view = |left, top| [left, top, 800, 600];
        assert_eq!(seed.frame(view(0, 1000)), 0);
        assert_eq!(seed.frame(view(30, 1010)), 10);
        assert_eq!(seed.frame(view(30, 1609)), 609);
        assert_eq!(seed.frame(view(30, 2209)), 609, "a whole view's move");
        assert_eq!(seed.frame(view(-770, 2210)), 609, "a whole view's width");
        seed.complete_redraw();
        assert_eq!(seed.frame(view(-770, 2215)), 609);
        assert_eq!(seed.frame(view(-770, 2205)), 599);
        assert_eq!(seed.seed(), DEFAULT_Z - 599);
        seed.reset();
        assert_eq!(seed.frame(view(-770, 2200)), 0);
        assert_eq!(seed.frame(view(-770, 2201)), 1);
        assert_eq!(seed.frame([-770, 2202, 800, 599]), 0, "a new view size");
    }

    #[test]
    fn native_stored_depth_preserves_every_word_and_distinguishes_empty_from_seed() {
        assert_eq!(stored_z(STORED_DEPTH_CLEAR), EMPTY_Z);
        assert_ne!(i32::from(EMPTY_Z), DEFAULT_Z);
        for z in 0..=u16::MAX {
            assert_eq!(stored_z(stored_depth(z)), z);
        }
    }

    use super::*;

    #[test]
    fn voxel_split_selects_original_boundary_then_clips_each_seed_rectangle() {
        let flag = pack_voxel_z_gradient(ZGradient::Moderate, true);
        let upper = voxel_depth_region([-4, 32], flag, 7, 6, [0, 24]).unwrap();
        assert_eq!(
            upper,
            VoxelDepthRegion {
                top: 0,
                height: 12,
                gradient: ZGradient::Flat,
                z_adjust: 2
            }
        );
        let lower = voxel_depth_region([-4, 32], flag, 7, 12, [0, 24]).unwrap();
        assert_eq!(
            lower,
            VoxelDepthRegion {
                top: 12,
                height: 12,
                gradient: ZGradient::Vertical,
                z_adjust: 7
            }
        );
        assert!(voxel_depth_region([-4, 32], flag, 7, 24, [0, 24]).is_none());

        assert_eq!(
            voxel_depth_region([-1, 16], flag, 7, 0, [0, 24])
                .unwrap()
                .gradient,
            ZGradient::Moderate
        );
        assert_eq!(
            voxel_depth_region([-1, 17], flag, 7, 0, [0, 24])
                .unwrap()
                .gradient,
            ZGradient::Vertical
        );

        let ordinary = voxel_depth_region(
            [-4, 32],
            pack_voxel_z_gradient(ZGradient::Moderate, false),
            7,
            6,
            [0, 24],
        )
        .unwrap();
        assert_eq!(ordinary.top, 0);
        assert_eq!(ordinary.height, 24);
        assert_eq!(ordinary.gradient, ZGradient::Moderate);
        assert_eq!(ordinary.z_adjust, 7);
        let shadow = voxel_depth_region([-4, 32], ZGradient::Moderate as u32, 7, 6, [0, 24]);
        assert_eq!(
            shadow.map(|region| [region.top, region.height]),
            Some([-4, 32])
        );
    }

    #[test]
    fn building_shape_uses_unquantised_bottom_seed_and_raw_frames_only_clip() {

        assert_eq!(
            zshape_seed_z(ZGradient::Vertical, 100, 30, -2),
            DEFAULT_Z - 131
        );
        assert_ne!(
            zshape_seed_z(ZGradient::Vertical, 100, 30, -2),
            sprite_row_z(ZGradient::Vertical, 100, 30, -2, 0),
        );
        assert_eq!(
            zshape_seed_z(ZGradient::Vertical, 85, 30, -17),
            zshape_seed_z(ZGradient::Vertical, 100, 30, -2)
        );
        assert_eq!(pack_building_z_gradient(true, true), 0x302);
        assert_eq!(pack_building_z_gradient(true, false), 0x202);
        assert_eq!(pack_building_z_gradient(false, true), 2);
    }

    #[test]
    fn tile_base_z_projects_an_elevated_tile_onto_its_ground_row() {

        let ground = tile_base_z(400, 0);
        let lifted = tile_base_z(400 - 30, 2);
        assert_eq!(ground, DEFAULT_Z - 400 - 30);
        assert_eq!(lifted, ground);

        assert_eq!(tile_base_z(400 - 15, 1), DEFAULT_Z - 385 - 30 - 15);
    }

    #[test]
    fn ground_anchored_adjust_cancels_the_height_lift() {
        assert_eq!(ground_anchored_z_adjust(0, SHP_DRAW_Z_ADJUST_PX), -2);
        assert_eq!(ground_anchored_z_adjust(3, SHP_DRAW_Z_ADJUST_PX), -2 - 45);

        let ground = sprite_row_z(ZGradient::Vertical, 300, 30, -2, 29);
        let lifted = sprite_row_z(ZGradient::Vertical, 300 - 45, 30, -2 - 45, 29);
        assert_eq!(ground, lifted);
    }

    #[test]
    fn zshape_origin_shifts_down_and_across_with_the_foundation() {

        assert_eq!(
            zshape_origin(ZSHAPE_ANCHOR, (1000, 500), (1, 1), (0, 0), (0, 0)),
            (1000 - 0xC6, 500 - 0x1BE)
        );

        assert_eq!(
            zshape_origin(ZSHAPE_ANCHOR, (1000, 500), (3, 3), (0, 0), (0, 0)),
            (1000 - 0xC6, 500 - 0x1BE + 60)
        );

        let (x, y) = zshape_origin(ZSHAPE_ANCHOR, (1000, 500), (4, 2), (30, 15), (0, 0));
        assert_eq!((x, y), (1000 - (0xC6 + 30 - 60), 500 - (0x1BE + 15 - 60)));

        assert_eq!(
            zshape_origin(ZSHAPE_ANCHOR, (1000, 500), (1, 1), (0, 0), (5, -3)),
            (1000 - 0xC6 - 5, 500 - 0x1BE + 3)
        );
    }

    #[test]
    fn zshape_remap_is_signed_minus_0x41_with_zero_kept() {
        assert_eq!(zshape_remap(0), 0);
        assert_eq!(zshape_remap(0x41), 0);
        assert_eq!(zshape_remap(0x40), -1);
        assert_eq!(zshape_remap(0x01), -64);
        assert_eq!(zshape_remap(0xC0), 127);
        assert_eq!(zshape_remap(0xC1), -128);
    }

    #[test]
    fn depth_axis_is_one_world_row_per_native_z_unit() {
        let wh: f32 = 3000.0;
        let a = depth_for_native_z(DEFAULT_Z - 500, 0, 0.0, wh);
        let b = depth_for_native_z(DEFAULT_Z - 501, 0, 0.0, wh);

        assert!(b < a);
        assert!((a - b - 1.0 / wh).abs() < 1e-6);

        let fixed_row_z = |cam: i32| DEFAULT_Z - (700 - cam);
        assert_eq!(
            depth_for_native_z(fixed_row_z(0), 0, 0.0, wh),
            depth_for_native_z(fixed_row_z(120), 120, 0.0, wh)
        );
    }
}
