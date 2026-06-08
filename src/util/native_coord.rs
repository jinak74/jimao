use crate::util::native_x87::{X87Chop53 as Fpu, X87Value};

pub(crate) fn interpolate<const N: usize>(
    first: [i32; N],
    second: [i32; N],
    t: X87Value,
) -> [i32; N] {
    let other = Fpu::sub(Fpu::load_i32(1), t);
    std::array::from_fn(|axis| {
        Fpu::ftol_i64(Fpu::add(
            Fpu::mul(Fpu::load_i32(first[axis]), other),
            Fpu::mul(Fpu::load_i32(second[axis]), t),
        ))
        .expect("finite signed-coordinate interpolation fits i64") as i32
    })
}

pub(crate) fn squared_xy_distance(from: [i32; 2], to: [i32; 2], ares: bool) -> i32 {
    let dx = from[0].wrapping_sub(to[0]);
    let dy = from[1].wrapping_sub(to[1]);
    if ares {
        let (dx, dy) = (i64::from(dx), i64::from(dy));
        i32::try_from(dy * dy + dx * dx).unwrap_or(i32::MAX)
    } else {
        dy.wrapping_mul(dy).wrapping_add(dx.wrapping_mul(dx))
    }
}

pub(crate) fn squared_xy_distance_for_map(
    from: [i32; 2],
    to: [i32; 2],
    ares: bool,
    jim_only_map: bool,
) -> i64 {
    if !jim_only_map {
        return i64::from(squared_xy_distance(from, to, ares));
    }
    squared_xy_leptons_for_map(from, to, true)
}

pub(crate) fn squared_xy_leptons_for_map(from: [i32; 2], to: [i32; 2], jim_only_map: bool) -> i64 {
    if !jim_only_map {
        let dx = from[0].wrapping_sub(to[0]);
        let dy = from[1].wrapping_sub(to[1]);
        return i64::from(dy.wrapping_mul(dy).wrapping_add(dx.wrapping_mul(dx)));
    }
    let dx = i64::from(from[0]) - i64::from(to[0]);
    let dy = i64::from(from[1]) - i64::from(to[1]);
    dx * dx + dy * dy
}

pub(crate) fn squared_xyz_leptons_for_map(
    from: [i32; 3],
    to: [i32; 3],
    jim_only_map: bool,
) -> i64 {
    if !jim_only_map {
        let dx = from[0].wrapping_sub(to[0]);
        let dy = from[1].wrapping_sub(to[1]);
        let dz = from[2].wrapping_sub(to[2]);
        return i64::from(
            dz.wrapping_mul(dz)
                .wrapping_add(dy.wrapping_mul(dy))
                .wrapping_add(dx.wrapping_mul(dx)),
        );
    }
    let [dx, dy, dz] = [
        i64::from(from[0]) - i64::from(to[0]),
        i64::from(from[1]) - i64::from(to[1]),
        i64::from(from[2]) - i64::from(to[2]),
    ];
    (dz * dz + dy * dy) + dx * dx
}
