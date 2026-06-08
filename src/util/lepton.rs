use crate::util::fixed_math::SimFixed;

pub const LEPTONS_PER_CELL_I32: i32 = 256;

pub const MODEL_UNITS_PER_LEPTON_BITS: u64 = 0x3FC5_3694_862E_9021;

pub const CELL_CENTER_LEPTON: SimFixed = SimFixed::lit("128");

pub const CELL_CENTER_LEPTON_I32: i32 = 128;

pub(crate) const WORLD_ROW_BIAS_PX: i32 = 15;

const SIM_FIXED_SCALE: i64 = 1 << 16;

pub const SUBCELL_OFFSETS: [(i32, i32); 5] =
    [(128, 128), (64, 64), (192, 64), (64, 192), (192, 192)];

pub const LEPTONS_PER_LEVEL: i64 = 104;

pub const GROUND_LEVEL_HEIGHT_LEPTONS: i32 = LEPTONS_PER_LEVEL as i32;

pub const WEAPON_RANGE_ALWAYS_IN_RANGE_LEPTONS: i64 = -512;

pub const HIGH_FLIGHT_THRESHOLD_LEPTONS: i64 = 2 * LEPTONS_PER_LEVEL;

pub const fn lepton_to_cell(v: i32) -> i32 {
    (v + ((v >> 31) & 0xFF)) >> 8
}

pub const fn lepton_to_cell_packed(v: i32) -> i16 {
    lepton_to_cell(v) as i16
}

pub(crate) fn split_lepton_axis(leptons: i32) -> (u16, SimFixed) {
    let cell = lepton_to_cell(leptons);
    (
        cell as i16 as u16,
        SimFixed::from_num(leptons - cell * LEPTONS_PER_CELL_I32),
    )
}

pub const BRIDGE_DECK_HEIGHT_LEVELS: i32 = 4;

pub const BRIDGE_DECK_HEIGHT_LEPTONS: i32 = BRIDGE_DECK_HEIGHT_LEVELS * GROUND_LEVEL_HEIGHT_LEPTONS;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnsupportedGroundSlope(pub u8);

const fn ground_slope_records(g: i32) -> [(i32, i32, i32, i32, i32); 21] {
    [
        (0, 0, 0, 0, 0),
        (1, 0, 0, g, 0),
        (0, 1, 0, g, 0),
        (-1, 0, g, g, 0),
        (0, -1, g, g, 0),
        (1, 1, -g, g, 0),
        (-1, 1, 0, g, 0),
        (-1, -1, g, g, 0),
        (1, -1, 0, g, 0),
        (1, 1, 0, g, 0),
        (-1, 1, g, g, 0),
        (-1, -1, 2 * g, g, 0),
        (1, -1, g, g, 0),
        (1, 1, 0, 2 * g, 0),
        (-1, 1, g, 2 * g, 0),
        (-1, -1, 2 * g, 2 * g, 0),
        (1, -1, g, 2 * g, 0),
        (0, 0, 0, g / 2, g / 2),
        (0, 0, g, g / 2, -g / 2),
        (0, 0, 0, g / 2, g / 2),
        (0, 0, g, g / 2, -g / 2),
    ]
}

const GROUND_SLOPE_RECORDS: [(i32, i32, i32, i32, i32); 21] =
    ground_slope_records(GROUND_LEVEL_HEIGHT_LEPTONS);

pub fn ground_height_leptons(
    level_byte: u8,
    slope: u8,
    world_x: i32,
    world_y: i32,
) -> Result<i32, UnsupportedGroundSlope> {
    ground_height_with_level_height(
        level_byte,
        slope,
        world_x,
        world_y,
        GROUND_LEVEL_HEIGHT_LEPTONS,
        &GROUND_SLOPE_RECORDS,
    )
}

fn ground_height_with_level_height(
    level_byte: u8,
    slope: u8,
    world_x: i32,
    world_y: i32,
    level_height: i32,
    records: &[(i32, i32, i32, i32, i32); 21],
) -> Result<i32, UnsupportedGroundSlope> {
    let signed_level = i32::from(level_byte as i8);
    let level_numerator = signed_level.wrapping_mul(level_height).wrapping_mul(256);
    let base = level_numerator.wrapping_add(128) / 256;
    if slope == 0 {
        return Ok(base);
    }
    let Some(&(coefficient_x, coefficient_y, bias_a, maximum, bias_b)) =
        records.get(slope as usize)
    else {
        return Err(UnsupportedGroundSlope(slope));
    };
    let local_x = (world_x as u32 & 0xff) as i32;
    let local_y = (world_y as u32 & 0xff) as i32;
    let slope_numerator = local_y
        .wrapping_mul(coefficient_y)
        .wrapping_add(local_x.wrapping_mul(coefficient_x))
        .wrapping_mul(level_height)
        .wrapping_add(bias_a.wrapping_add(bias_b).wrapping_mul(256))
        .clamp(0, maximum.wrapping_mul(256));
    Ok(base.wrapping_mul(256).wrapping_add(slope_numerator) / 256)
}

const PIXEL_HEIGHT_SCALE_SIGNIFICAND: i128 = 0x1B_DFB5_9E46_3B4E;

pub const fn native_pixel_height_leptons(pixels: i32) -> i32 {
    let product = (2 * pixels as i128 - 1) * PIXEL_HEIGHT_SCALE_SIGNIFICAND;
    (product / (1 << 51)) as i64 as i32
}

pub fn subcell_offset(spot: u8) -> (i32, i32) {
    SUBCELL_OFFSETS
        .get(usize::from(spot))
        .copied()
        .unwrap_or(SUBCELL_OFFSETS[0])
}

pub fn subcell_lepton_offset(sub_cell: Option<u8>) -> (SimFixed, SimFixed) {
    let (x, y) = subcell_offset(sub_cell.unwrap_or(0));
    (SimFixed::from_num(x), SimFixed::from_num(y))
}

pub fn project_absolute_lepton_xy(world_x_leptons: i32, world_y_leptons: i32) -> (i32, i32) {
    let world_x = i64::from(world_x_leptons);
    let world_y = i64::from(world_y_leptons);
    let screen_x_numerator = world_x * 60 / 2 + world_y * -60 / 2;
    let screen_y_numerator = world_x * 30 / 2 + world_y * 30 / 2;
    (
        (screen_x_numerator / 256) as i32,
        (screen_y_numerator / 256) as i32,
    )
}

pub fn absolute_leptons_to_screen(
    world_x_leptons: i32,
    world_y_leptons: i32,
    world_z_leptons: i32,
) -> (f32, f32) {
    let (screen_x, screen_y) = project_absolute_lepton_xy(world_x_leptons, world_y_leptons);

    let lift = if world_z_leptons == 0 {
        0
    } else {
        crate::util::native_x87::adjust_for_z_standard(world_z_leptons)
    };
    let screen_y = screen_y + WORLD_ROW_BIAS_PX - lift;
    (screen_x as f32, screen_y as f32)
}

pub(crate) fn absolute_lepton_axis(cell: u16, sub_cell: SimFixed) -> i32 {
    let absolute_fixed =
        i64::from(cell as i16) * 256 * SIM_FIXED_SCALE + i64::from(sub_cell.to_bits());
    (absolute_fixed / SIM_FIXED_SCALE) as i32
}

pub fn lepton_to_screen_exact_z(
    rx: u16,
    ry: u16,
    sub_x: SimFixed,
    sub_y: SimFixed,
    world_z_leptons: i32,
) -> (f32, f32) {

    let world_x = absolute_lepton_axis(rx, sub_x);
    let world_y = absolute_lepton_axis(ry, sub_y);
    absolute_leptons_to_screen(world_x, world_y, world_z_leptons)
}

pub fn lepton_to_screen(rx: u16, ry: u16, sub_x: SimFixed, sub_y: SimFixed, z: u8) -> (f32, f32) {
    lepton_to_screen_exact_z(
        rx,
        ry,
        sub_x,
        sub_y,
        i32::from(z as i8) * GROUND_LEVEL_HEIGHT_LEPTONS,
    )
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;
    use crate::util::fixed_math::SIM_ZERO;

    #[test]
    fn zero_height_projection_matches_the_native_x87_path() {
        assert_eq!(crate::util::native_x87::adjust_for_z_standard(0), 0);
        for (x, y) in [
            (i32::MIN, -1),
            (-257, 255),
            (0, 0),
            (256, 4097),
            (i32::MAX, 8_388_607),
        ] {
            let (sx, sy) = project_absolute_lepton_xy(x, y);
            assert_eq!(
                absolute_leptons_to_screen(x, y, 0),
                (sx as f32, (sy + WORLD_ROW_BIAS_PX) as f32),
                "{x},{y}"
            );
        }
    }

    #[test]
    fn lepton_to_cell_truncates_toward_zero_and_packs_to_16_bits() {
        for (leptons, cell) in [
            (256, 1),
            (-256, -1),
            (255, 0),
            (-1, 0),
            (-255, 0),
            (-257, -1),
            (384, 1),
            (-384, -1),
        ] {
            assert_eq!(lepton_to_cell(leptons), cell, "{leptons}");
        }
        assert_eq!(lepton_to_cell_packed(0x0100_0000), 0);
    }

    use crate::map::terrain;

    #[test]
    fn gsi_13_02_signed_projection_truncates_toward_zero_at_pixel_boundaries() {
        assert_eq!(project_absolute_lepton_xy(5, 0).0, 0);
        assert_eq!(project_absolute_lepton_xy(-5, 0).0, 0);
        assert_eq!(project_absolute_lepton_xy(9, 0).0, 1);
        assert_eq!(project_absolute_lepton_xy(-9, 0).0, -1);
    }

    #[test]
    fn gsi_13_02_absolute_subcell_projection_matches_retail_fixtures() {
        assert_eq!(
            lepton_to_screen(10, 10, SimFixed::from_num(133), SimFixed::from_num(128), 0,),
            (0.0, 330.0),
        );
        assert_eq!(
            lepton_to_screen(10, 10, SimFixed::from_num(123), SimFixed::from_num(128), 0,),
            (0.0, 329.0),
        );
    }

    #[test]
    fn gsi_13_02_util_and_terrain_share_the_exact_absolute_projector() {
        for spot in 0..SUBCELL_OFFSETS.len() as u8 {
            let (sub_x, sub_y) = subcell_lepton_offset(Some(spot));
            let util = lepton_to_screen(10, 4, sub_x, sub_y, 2);
            let absolute = absolute_leptons_to_screen(
                absolute_lepton_axis(10, sub_x),
                absolute_lepton_axis(4, sub_y),
                2 * GROUND_LEVEL_HEIGHT_LEPTONS,
            );
            assert_eq!(util, absolute, "canonical subcell ({sub_x}, {sub_y})");
        }

        let negative = lepton_to_screen(0, 0, SimFixed::from_num(-9), SimFixed::from_num(5), 0);
        assert_eq!(negative, absolute_leptons_to_screen(-9, 5, 0));

        let crossing = lepton_to_screen(1, 0, SimFixed::lit("-0.5"), SIM_ZERO, 0);
        assert_eq!(crossing, (29.0, 29.0));
        assert_eq!(
            crossing,
            absolute_leptons_to_screen(255, 0, 0),
            "the complete 255.5-lepton absolute coordinate chops to 255",
        );
    }

    #[test]
    fn gsi_04_03b_ground_height_matches_all_verified_slope_records() {
        let expected = [
            208, 234, 286, 286, 234, 208, 260, 208, 208, 312, 312, 312, 260, 312, 364, 312, 260,
            260, 260, 260, 260,
        ];
        for (slope, expected) in expected.into_iter().enumerate() {
            assert_eq!(
                ground_height_leptons(2, slope as u8, 64, 192),
                Ok(expected),
                "slope {slope}",
            );
        }
        assert_eq!(
            ground_height_leptons(0, 21, 0, 0),
            Err(UnsupportedGroundSlope(21))
        );
    }

    #[test]
    fn gsi_04_03b_ground_height_signed_level_and_ftol_chop() {
        assert_eq!(ground_height_leptons(0xff, 0, 0, 0), Ok(-103));
        assert_eq!(ground_height_leptons(0xff, 1, 1, 0), Ok(-102));
    }

    #[test]
    fn gsi_04_03_cellclass_ground_height_uses_the_104_lepton_surface_domain() {
        let center_contributions = [
            0, 52, 52, 52, 52, 0, 0, 0, 0, 104, 104, 104, 104, 104, 104, 104, 104, 52, 52, 52, 52,
        ];
        for (slope, contribution) in center_contributions.into_iter().enumerate() {
            assert_eq!(
                ground_height_leptons(2, slope as u8, 128, 128),
                Ok(208 + contribution),
                "active retail slope {slope}",
            );
        }
        assert_eq!(ground_height_leptons(0, 0, 128, 128), Ok(0));
        assert_eq!(ground_height_leptons(1, 0, 128, 128), Ok(104));
        assert_eq!(ground_height_leptons(2, 0, 128, 128), Ok(208));
        assert_eq!(
            ground_height_leptons(0xff, 0, 128, 128),
            Ok(-103),
            "0x0047B3A0 adds 0.5 then chops the signed base toward zero",
        );
        assert_eq!(
            ground_height_leptons(0, 21, 128, 128),
            Err(UnsupportedGroundSlope(21)),
        );
    }

    #[test]
    fn gsi_04_03b_lepton_projection_sign_extends_raw_level() {
        let (_, sy_zero) = lepton_to_screen(0, 0, CELL_CENTER_LEPTON, CELL_CENTER_LEPTON, 0);
        let (_, sy_minus_one) =
            lepton_to_screen(0, 0, CELL_CENTER_LEPTON, CELL_CENTER_LEPTON, 0xff);
        assert_eq!(sy_zero, 30.0);
        assert_eq!(sy_minus_one, 44.0);
        assert_eq!(sy_minus_one - sy_zero, 14.0);
    }

    #[test]
    fn cell_centre_is_the_tile_diamond_centre() {
        for rx in [0u16, 5, 10, 50] {
            for ry in [0u16, 3, 10, 50] {
                for z in [0u8, 2, 4] {
                    let (corner_sx, corner_sy) = terrain::iso_to_screen(rx, ry, z);
                    let (actual_sx, actual_sy) =
                        lepton_to_screen(rx, ry, CELL_CENTER_LEPTON, CELL_CENTER_LEPTON, z);
                    assert!(
                        (actual_sx - (corner_sx + terrain::TILE_WIDTH / 2.0)).abs() < 0.01,
                        "X at ({rx}, {ry}, z={z}): expected {}, got {actual_sx}",
                        corner_sx + terrain::TILE_WIDTH / 2.0,
                    );
                    assert!(
                        (actual_sy - (corner_sy + terrain::TILE_HEIGHT / 2.0)).abs() < 0.01,
                        "Y at ({rx}, {ry}, z={z}): expected {}, got {actual_sy}",
                        corner_sy + terrain::TILE_HEIGHT / 2.0,
                    );
                }
            }
        }
    }

    #[test]
    fn matching_lepton_projections_agree() {
        for (rx, ry) in [(0u16, 0u16), (10, 4), (7, 19), (63, 1)] {
            for sub_x in [0i32, 64, 128, 192, 255] {
                for sub_y in [0i32, 64, 128, 192, 255] {
                    let (ax, ay) = lepton_to_screen(
                        rx,
                        ry,
                        SimFixed::from_num(sub_x),
                        SimFixed::from_num(sub_y),
                        0,
                    );
                    let (bx, by) = absolute_leptons_to_screen(
                        i32::from(rx) * 256 + sub_x,
                        i32::from(ry) * 256 + sub_y,
                        0,
                    );
                    assert!(
                        (ax - bx).abs() < 0.01 && (ay - by).abs() < 0.01,
                        "cell ({rx},{ry}) sub ({sub_x},{sub_y}): util {:?} vs absolute {:?}",
                        (ax, ay),
                        (bx, by),
                    );
                }
            }
        }
    }

    #[test]
    fn subcell_lookup_returns_correct_positions() {
        let lit = |x: &str, y: &str| (SimFixed::lit(x), SimFixed::lit(y));
        assert_eq!(subcell_lepton_offset(None), lit("128", "128"));
        assert_eq!(subcell_lepton_offset(Some(0)), lit("128", "128"));
        assert_eq!(subcell_lepton_offset(Some(1)), lit("64", "64"));
        assert_eq!(subcell_lepton_offset(Some(2)), lit("192", "64"));
        assert_eq!(subcell_lepton_offset(Some(3)), lit("64", "192"));
        assert_eq!(subcell_lepton_offset(Some(4)), lit("192", "192"));
        assert_eq!(subcell_lepton_offset(Some(5)), lit("128", "128"));
        assert_eq!(subcell_offset(3), (64, 192));
        assert_eq!(subcell_offset(255), (128, 128));
    }

    #[test]
    fn absolute_leptons_to_screen_sub_cell_offset_is_iso_subdivided() {

        let (sx, sy) = absolute_leptons_to_screen(128, 0, 0);
        assert_eq!((sx, sy), (15.0, 22.0));
    }

    #[test]
    fn adjust_for_z_lepton_projection_matches_retail_fixtures_and_boundary() {
        let (_, baseline) = absolute_leptons_to_screen(0, 0, 0);
        for (z, expected_lift) in [
            (104, 15.0),
            (208, 30.0),
            (256, 37.0),
            (727, 104.0),
            (728, 105.0),
            (1_500, 216.0),
            (-400, -56.0),
        ] {
            let (_, projected) = absolute_leptons_to_screen(0, 0, z);
            assert_eq!(baseline - projected, expected_lift, "z={z}");
        }
    }
}
