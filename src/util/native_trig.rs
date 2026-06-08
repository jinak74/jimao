use crate::util::retail_trig::TrigTable;

pub const RETAIL_SINE_TABLE: &[u8; 10241 * 4] = include_bytes!("native_trig_table.bin");

pub const RETAIL_TANGENT_TABLE: &[u8; 4096 * 4] = include_bytes!("native_tangent_table.bin");

pub fn native_tan_from_table(
    radians: crate::util::native_x87::X87Value,
) -> crate::util::native_x87::X87Value {
    use crate::util::native_x87::{NativeF32Bits, NativeF64Bits, X87Chop53 as X};

    let scale = X::load_f64(NativeF64Bits::from_bits(651.8986469044033_f64.to_bits()))
        .expect("finite native tangent scale");
    let index = X::ftol_i32_low_masked(X::mul(radians, scale)).rem_euclid(4096) as usize;
    let offset = index * 4;
    let bits = u32::from_le_bytes(RETAIL_TANGENT_TABLE[offset..offset + 4].try_into().unwrap());
    X::load_f32(NativeF32Bits::from_bits(bits)).expect("finite retail tangent entry")
}

fn walk_table_units(facing: u16) -> i32 {
    const NUMERATOR: i128 = 75_560_166_591_041_506_239_877;
    const DENOMINATOR: i128 = 1 << 78;
    let direction = i128::from(facing as i16) - 0x3FFF;
    (-direction * NUMERATOR / DENOMINATOR) as i32
}

fn advance_integer_coordinate(origin: i32, speed: i32, coefficient: u32) -> i32 {

    if coefficient & 0x7FFF_FFFF == 0 || speed == 0 {
        return origin;
    }
    let exponent = ((coefficient >> 23) & 0xFF) as i32;
    let shift = (150 - exponent) as u32;
    let mantissa = i128::from((coefficient & 0x7F_FFFF) | 0x80_0000);
    let signed = if coefficient >> 31 == 0 {
        mantissa
    } else {
        -mantissa
    };
    let numerator = (i128::from(origin) << shift) + signed * i128::from(speed);
    i32::try_from(numerator / (1_i128 << shift)).expect("facing step world coordinate exceeds i32")
}

pub fn facing_step_world_xy(current: [i32; 2], facing: u16, speed: i32) -> [i32; 2] {
    let table = TrigTable::embedded();
    let units = walk_table_units(facing);
    let bits = |index| table.entry(index).to_bits();
    [
        advance_integer_coordinate(current[0], speed, bits(table.cos_index(units))),
        advance_integer_coordinate(
            current[1],
            speed,
            bits(table.sin_index(units)) ^ 0x8000_0000,
        ),
    ]
}

pub const NATIVE_TRIG_MIN_STEP: i32 = -31;

pub const NATIVE_TRIG_MAX_STEP: i32 = 31;

pub const NATIVE_SIN_BY_STEP: [u32; 63] = [
    0xBE47C5C1, 0xBEC3EF15, 0xBF0E39D9, 0xBF3504F3, 0xBF54DB31, 0xBF6C835E, 0xBF7B14BE, 0xBF800000,
    0xBF7B14BE, 0xBF6C835E, 0xBF54DB31, 0xBF3504F3, 0xBF0E39D9, 0xBEC3EF15, 0xBE47C5C1, 0x250D3000,
    0x3E47C5C1, 0x3EC3EF15, 0x3F0E39D9, 0x3F3504F3, 0x3F54DB31, 0x3F6C835E, 0x3F7B14BE, 0x3F800000,
    0x3F7B14BE, 0x3F6C835E, 0x3F54DB31, 0x3F3504F3, 0x3F0E39D9, 0x3EC3EF15, 0x3E47C5C1, 0x00000000,
    0xBE463B4C, 0xBEC33544, 0xBF0DE638, 0xBF34BDCF, 0xBF54A346, 0xBF6C5CD3, 0xBF7B010E, 0xBF7FFFEC,
    0xBF7B2847, 0xBF6CA9C4, 0xBF5512FA, 0xBF354BFB, 0xBF0E8D65, 0xBEC4A8C7, 0xBE495018, 0xBAC90FD5,
    0x3E463B4C, 0x3EC33544, 0x3F0DE638, 0x3F34BDCF, 0x3F54A346, 0x3F6C5CD3, 0x3F7B010E, 0x3F7FFFEC,
    0x3F7B2847, 0x3F6CA9C4, 0x3F5512FA, 0x3F354BFB, 0x3F0E8D65, 0x3EC4A8C7, 0x3E495018,
];

pub const NATIVE_COS_BY_STEP: [u32; 63] = [
    0x3F7B14BE, 0x3F6C835E, 0x3F54DB31, 0x3F3504F3, 0x3F0E39D9, 0x3EC3EF15, 0x3E47C5C1, 0xA58D3000,
    0xBE47C5C1, 0xBEC3EF15, 0xBF0E39D9, 0xBF3504F3, 0xBF54DB31, 0xBF6C835E, 0xBF7B14BE, 0xBF800000,
    0xBF7B14BE, 0xBF6C835E, 0xBF54DB31, 0xBF3504F3, 0xBF0E39D9, 0xBEC3EF15, 0xBE47C5C1, 0x250D3000,
    0x3E47C5C1, 0x3EC3EF15, 0x3F0E39D9, 0x3F3504F3, 0x3F54DB31, 0x3F6C835E, 0x3F7B14BE, 0x3F800000,
    0x3F7B2847, 0x3F6CA9C4, 0x3F5512FA, 0x3F354BFB, 0x3F0E8D65, 0x3EC4A8C7, 0x3E495018, 0x3AC90FD5,
    0xBE463B4C, 0xBEC33544, 0xBF0DE638, 0xBF34BDCF, 0xBF54A346, 0xBF6C5CD3, 0xBF7B010E, 0xBF7FFFEC,
    0xBF7B2847, 0xBF6CA9C4, 0xBF5512FA, 0xBF354BFB, 0xBF0E8D65, 0xBEC4A8C7, 0xBE495018, 0xBAC90FD5,
    0x3E463B4C, 0x3EC33544, 0x3F0DE638, 0x3F34BDCF, 0x3F54A346, 0x3F6C5CD3, 0x3F7B010E,
];

pub fn native_sin_cos_by_step(step: i32) -> Option<(f32, f32)> {
    if !(NATIVE_TRIG_MIN_STEP..=NATIVE_TRIG_MAX_STEP).contains(&step) {
        return None;
    }
    let idx = (step - NATIVE_TRIG_MIN_STEP) as usize;
    Some((
        f32::from_bits(NATIVE_SIN_BY_STEP[idx]),
        f32::from_bits(NATIVE_COS_BY_STEP[idx]),
    ))
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    #[test]
    fn step_tables_are_the_table_lookups_at_get_flh_angles() {
        use crate::util::native_x87::{NativeF64Bits, X87Chop53 as X};
        let minus_pi_16 = X::load_f64(NativeF64Bits::from_bits(0xBFC9_21FB_5444_2D18)).unwrap();
        let table = TrigTable::embedded();
        for step in NATIVE_TRIG_MIN_STEP..=NATIVE_TRIG_MAX_STEP {
            let product = X::mul(X::load_i32(step), minus_pi_16);
            let double = X::load_f64(X::store_f64(product).unwrap()).unwrap();
            let theta = X::load_f32(X::store_f32(double).unwrap()).unwrap();
            let sin = X::store_f32(table.sin_from_table(theta)).unwrap().bits();
            let cos = X::store_f32(table.cos_from_table(theta)).unwrap().bits();
            let index = (step - NATIVE_TRIG_MIN_STEP) as usize;
            assert_eq!(
                (sin, cos),
                (NATIVE_SIN_BY_STEP[index], NATIVE_COS_BY_STEP[index]),
                "step {step}"
            );
        }
    }

    #[test]
    fn gsi_08_04_table_is_not_odd_symmetric() {
        let (minus_one, _) = native_sin_cos_by_step(-1).expect("in range");
        let (plus_one, _) = native_sin_cos_by_step(1).expect("in range");
        assert_eq!(minus_one.to_bits(), 0x3E47_C5C1);
        assert_eq!(plus_one.to_bits(), 0xBE46_3B4C);
        assert_ne!(plus_one, -minus_one);
    }

    #[test]
    fn gsi_08_04_rotate_z_matches_the_native_matrix_layout() {
        let point = glam::Vec3::new(190.0, 25.0, 120.0);
        let turned_by = |step| {
            let (sin, cos) = native_sin_cos_by_step(step).expect("in range");
            crate::util::native_affine::rotate_z(glam::Mat4::IDENTITY, sin, cos)
                .transform_point3(point)
        };
        assert_eq!(turned_by(0), point);

        let (sin_neg, cos_neg) = native_sin_cos_by_step(-8).expect("in range");
        assert_eq!(
            sin_neg.to_bits(),
            0x3F80_0000,
            "step -8 sine is exactly 1.0"
        );
        assert_eq!(
            cos_neg.to_bits(),
            0x250D_3000,
            "step -8 cosine is retail's ~0"
        );

        let (sin_pos, cos_pos) = native_sin_cos_by_step(8).expect("in range");
        assert_eq!(
            sin_pos.to_bits(),
            0xBF7F_FFEC,
            "step +8 sine is NOT exactly -1"
        );
        assert_eq!(
            cos_pos.to_bits(),
            0x3AC9_0FD5,
            "step +8 cosine is NOT exactly 0"
        );

        let turned = turned_by(8);
        assert!((turned.x - 25.0).abs() < 0.5, "x={}", turned.x);
        assert!((turned.y + 190.0).abs() < 0.5, "y={}", turned.y);
        assert_eq!(turned.z, 120.0, "Z is carried through untouched");
    }
}
