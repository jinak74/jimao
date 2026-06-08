pub fn flh_lateral_for_burst(lateral: i32, burst_index: u8) -> i32 {
    if burst_index % 2 == 1 {
        -lateral
    } else {
        lateral
    }
}

#[derive(Clone, Copy)]
pub struct FlhFacings {
    pub aim: u16,
    pub body: u16,
    pub matrix: u16,
}

#[derive(Clone, Copy)]
pub enum FlhBasis {
    NoLocomotor,
    Locomotor(Option<glam::Mat4>),
}

pub fn native_flh_world_delta(
    forward: i32,
    lateral: i32,
    height: i32,
    turret_offset: i32,
    facings: FlhFacings,
    burst_index: u8,
    basis: FlhBasis,
) -> Option<(i32, i32, i32)> {
    use crate::util::direction_tables::step32_from_facing16;
    use crate::util::native_affine::{rotate_z, translate_xyz};
    use crate::util::native_trig::native_sin_cos_by_step;
    use crate::util::native_x87::X87Chop53;

    let aim_step = i32::from(step32_from_facing16(facings.aim));
    let body_step = i32::from(step32_from_facing16(facings.body));
    let matrix_step = i32::from(step32_from_facing16(facings.matrix));

    let (basis, relative_step) = match basis {

        FlhBasis::NoLocomotor => (glam::Mat4::IDENTITY, aim_step - 8),
        FlhBasis::Locomotor(Some(basis)) => (basis, aim_step - body_step),
        FlhBasis::Locomotor(None) => {
            let (sin, cos) = native_sin_cos_by_step(matrix_step - 8)?;
            (
                rotate_z(glam::Mat4::IDENTITY, sin, cos),
                aim_step - body_step,
            )
        }
    };
    let matrix = translate_xyz(basis, [turret_offset as f32, 0., 0.]);
    let (sin, cos) = native_sin_cos_by_step(relative_step)?;
    let matrix = rotate_z(matrix, sin, cos);
    let matrix = translate_xyz(
        matrix,
        [
            forward as f32,
            flh_lateral_for_burst(lateral, burst_index) as f32,
            height as f32,
        ],
    );
    let world = matrix.w_axis;

    let ftol = |value: f32| X87Chop53::ftol_f64_low_masked(f64::from(value));
    Some((ftol(world.x), ftol(-world.y), ftol(world.z)))
}

pub fn native_building_barrel_world_delta(
    building_pivot: [i32; 3],
    rotate_pivot: [i32; 3],
    pitch_pivot: [i32; 3],
    facing16: u16,
    elevation16: u16,
) -> Option<(i32, i32, i32)> {
    use crate::util::direction_tables::quantize::step32_from_facing16;
    use crate::util::native_affine::{rotate_y, rotate_z, translate_axis};
    use crate::util::native_trig::native_sin_cos_by_step;
    use crate::util::native_x87::X87Chop53;

    let mut matrix = glam::Mat4::IDENTITY;
    for (axis, pivot) in building_pivot.into_iter().enumerate() {
        matrix = translate_axis(matrix, axis, pivot as f32);
    }

    let theta_z = i32::from(step32_from_facing16(facing16)) - 8;
    let (sin_z, cos_z) = native_sin_cos_by_step(theta_z)?;
    let matrix = rotate_z(matrix, sin_z, cos_z);

    let mut matrix = matrix;
    for (axis, pivot) in rotate_pivot.into_iter().enumerate() {
        matrix = translate_axis(matrix, axis, pivot as f32);
    }

    let theta_y = i32::from(step32_from_facing16(elevation16)) - 8;
    let (sin_y, cos_y) = native_sin_cos_by_step(-theta_y)?;
    let matrix = rotate_y(matrix, sin_y, cos_y);

    let mut matrix = matrix;
    for (axis, pivot) in pitch_pivot.into_iter().enumerate() {
        matrix = translate_axis(matrix, axis, pivot as f32);
    }

    let origin = matrix.col(3);

    let ftol = |value: f32| X87Chop53::ftol_f64_low_masked(f64::from(value));
    Some((ftol(origin.x), ftol(-origin.y), ftol(origin.z)))
}
