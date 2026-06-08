use crate::util::native_x87::{NativeF64Bits, X87Chop53 as X, X87Ordering, X87Value};
use crate::util::retail_trig::{AcosTable, TrigTable};

use super::native_math::{
    PI_HALF, apply_pitch, atan, d, f, int, less, round, sqrt, square, store, turn_xy,
};
use super::{ProjectileCoord, ProjectileVelocity};
use crate::sim::rng::SimRng;
use crate::util::direction_tables::{facing16_from_angle, radians_from_facing16};
use crate::util::native_random::RANDOM_RANGED_UNIT_SCALE;

const POSITIVE_HEIGHT_ANGLE: NativeF64Bits = NativeF64Bits::from_bits(0x3fe9_21d9_f4d3_7c12);

const TWO_PI: NativeF64Bits = NativeF64Bits::from_bits(0x4019_21fb_5444_2d18);

const PI: NativeF64Bits = NativeF64Bits::from_bits(0x4009_21fb_5444_2d18);

const SHRAPNEL_PITCH: NativeF64Bits = NativeF64Bits::from_bits(0x3fe9_2164_8732_995c);

fn arc_angle(
    table: &AcosTable,
    range: i32,
    height: i32,
    speed: i32,
    gravity: NativeF64Bits,
    high_root: bool,
) -> Option<NativeF64Bits> {
    if height > 0 {
        return Some(POSITIVE_HEIGHT_ANGLE);
    }
    let zero = X::load_i32(0);
    let h = X::load_i32(height);
    let s = X::load_i32(speed);
    let g = d(gravity);
    let r = X::load_i32(range);
    let speed2 = X::mul(s, s);
    let base = round(X::sub(speed2, X::mul(h, g)));
    let range2 = round(X::mul(r, r));
    let speed4 = X::mul(X::mul(speed2, s), s);
    let cross = X::mul(X::mul(speed2, h), g);
    let discriminant = round(X::sub(
        X::sub(speed4, X::add(cross, cross)),
        X::mul(X::mul(g, g), range2),
    ));
    if less(discriminant, zero) {
        return None;
    }
    if range == 0 {

        if height == 0 {
            return None;
        }
        return Some(store(if speed == 0 {
            table.acos_lookup_nan()
        } else {
            table.acos_lookup(zero).1
        }));
    }
    let ratio = X::div(X::mul(h, h), range2).expect("nonzero squared range");
    let denominator_half = X::add(ratio, X::load_i32(1));
    let denominator = round(X::add(denominator_half, denominator_half));
    let root = sqrt(discriminant);
    let numerator = if high_root {
        X::sub(base, root)
    } else {
        X::add(root, base)
    };
    let quotient = round(X::div(numerator, denominator).expect("positive finite denominator"));
    if less(quotient, zero) {
        return None;
    }
    if speed == 0 {
        return Some(store(table.acos_lookup_nan()));
    }
    let argument = round(X::div(sqrt(quotient), s).expect("nonzero launch speed"));
    Some(store(table.acos_lookup(argument).1))
}

fn fireat_arc_pitch(
    table: &AcosTable,
    range: i32,
    height: i32,
    speed: i32,
    gravity: NativeF64Bits,
    high_root: bool,
) -> Option<u16> {
    let first = d(arc_angle(table, range, height, speed, gravity, high_root)?);
    let invert = !high_root
        && arc_angle(table, range.wrapping_add(1), height, speed, gravity, false)
            .is_none_or(|second| less(d(second), first));
    Some(facing16_from_angle(if invert {
        X::neg(first)
    } else {
        first
    }))
}

pub(crate) fn solve_launch_direction(
    range: i32,
    height: i32,
    speed: i32,
    gravity: NativeF64Bits,
    high_root: bool,
) -> Option<u16> {
    fireat_arc_pitch(
        AcosTable::retail(),
        range,
        height,
        speed,
        gravity,
        high_root,
    )
}

pub(crate) fn emp_cannon_heading(flh: ProjectileCoord, centre: (i32, i32)) -> u16 {
    facing16_from_angle(atan(
        round(X::sub(X::load_i32(flh.y), X::load_i32(centre.1))),
        round(X::sub(X::load_i32(centre.0), X::load_i32(flh.x))),
    ))
}

pub(crate) fn emp_cannon_launch_velocity(
    heading: u16,
    speed: i32,
    pitch: u16,
) -> ProjectileVelocity {
    let trig = TrigTable::embedded();
    let seed = turn_xy(ProjectileVelocity::new(100, 0, 0), heading, trig);
    let scaled = scale_to_speed(seed.native().map(d), speed, |[x, y, z]| {
        X::add(X::add(square(x), square(z)), square(y))
    });
    apply_pitch(
        ProjectileVelocity::from_native(scaled.map(store)),
        pitch,
        [1, 2, 0],
        trig,
    )
}

pub struct FireAtLaunch {
    pub delta: ProjectileCoord,
    pub speed: i32,
    pub vertical: bool,
    pub homing: bool,
    pub heading: Option<u16>,
    pub radial_segments: i32,
    pub radial_index: i32,

    pub body_heading: u16,
    pub arcing: bool,
    pub gravity: NativeF64Bits,
    pub high_root: bool,
    pub voxel_downward: Option<bool>,

    pub building_pitch_height: Option<i32>,
}

pub struct FireAtLaunchResult {
    pub velocity: ProjectileVelocity,
    pub speed: i32,
    #[cfg(any(test, feature = "test-support"))]
    pub before_fire: ProjectileVelocity,
}

const LEAD_SPEED_FACTOR: NativeF64Bits = NativeF64Bits::from_bits(0x3fec_cccc_cccc_cccd);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaunchSpeedProjectile {

    pub rot: i32,

    pub floater: bool,

    pub gravity: Option<NativeF64Bits>,
}

pub fn weapon_launch_speed(
    weapon_speed: i32,
    projectile: Option<LaunchSpeedProjectile>,
    gravity: i32,
    distance: i32,
) -> i32 {
    let Some(projectile) = projectile.filter(|projectile| projectile.rot == 0) else {
        return weapon_speed;
    };
    let gravity = match projectile.gravity {
        Some(bits) => crate::util::native_ballistics::BallisticGravity::Value(bits),
        None => crate::util::native_ballistics::BallisticGravity::Rules(gravity),
    };
    crate::util::native_ballistics::ballistic_launch_speed(distance, gravity, projectile.floater)
}

pub fn fireat_launch_distance(
    source: ProjectileCoord,
    target: ProjectileCoord,
    jim_only_map: bool,
) -> i32 {
    let squared = crate::util::native_coord::squared_xy_leptons_for_map(
        [source.x, source.y],
        [target.x, target.y],
        jim_only_map,
    );
    let squared = if jim_only_map {
        X::load_f64(NativeF64Bits::from_bits((squared as f64).to_bits()))
            .expect("a JIM-only squared distance is finite")
    } else {
        X::load_i32(squared as i32)
    };
    int(sqrt(squared))
}

pub(crate) fn lead_aim(
    aim: ProjectileCoord,
    target_facing: u16,
    distance: i32,
    shot_speed: i32,
    target_speed: i32,
) -> ProjectileCoord {
    let trig = TrigTable::embedded();
    lead_aim_with_table(aim, target_facing, distance, shot_speed, target_speed, trig)
}

fn lead_aim_with_table(
    aim: ProjectileCoord,
    target_facing: u16,
    distance: i32,
    shot_speed: i32,
    target_speed: i32,
    trig: &TrigTable,
) -> ProjectileCoord {

    let lead = crate::util::native_x87::MaskedX87Chop53::ftol_i32_low_masked(
        crate::util::native_x87::MaskedX87Chop53::mul(
            crate::util::native_x87::MaskedX87Chop53::div(
                crate::util::native_x87::MaskedX87Chop53::load_i32(distance),
                crate::util::native_x87::MaskedX87Chop53::mul(
                    crate::util::native_x87::MaskedX87Chop53::load_i32(shot_speed),
                    crate::util::native_x87::MaskedX87Chop53::load_f64(LEAD_SPEED_FACTOR),
                ),
            ),
            crate::util::native_x87::MaskedX87Chop53::load_i32(target_speed),
        ),
    );

    offset_along(aim, radians_from_facing16(target_facing), lead, trig)
}

fn offset_along(
    point: ProjectileCoord,
    angle: NativeF64Bits,
    magnitude: i32,
    trig: &TrigTable,
) -> ProjectileCoord {
    let magnitude = X::load_i32(magnitude);
    let y = int(X::sub(
        X::load_i32(point.y),
        X::mul(trig.sin_from_table(d(angle)), magnitude),
    ));
    let x = int(X::add(
        X::mul(trig.cos_from_table(d(angle)), magnitude),
        X::load_i32(point.x),
    ));
    ProjectileCoord::new(x, y, point.z)
}

pub fn high_arc_root(
    lobber: bool,
    source: ProjectileCoord,
    target: Option<ProjectileCoord>,
) -> bool {
    if lobber {
        return true;
    }
    let Some(target) = target else {
        return false;
    };
    let height = target.z.wrapping_sub(source.z);
    if height <= 0 {
        return false;
    }
    let x = X::load_i32(source.x.wrapping_sub(target.x));
    let y = X::load_i32(source.y.wrapping_sub(target.y));
    int(sqrt(X::add(X::mul(x, x), X::mul(y, y)))) < height
}

pub(crate) fn fireat_launch_scatter(
    delta: ProjectileCoord,
    bounds: (i32, i32),
    weapon_range: i32,
    flak: bool,
    rng: &mut SimRng,
) -> ProjectileCoord {
    let trig = TrigTable::embedded();
    launch_scatter_with(
        delta,
        bounds,
        weapon_range,
        flak,
        |low, high| rng.next_range_i32_inclusive(low, high),
        trig,
    )
}

pub(crate) fn fireat_scatter_bounds(flak: bool, ballistic_scatter: i32) -> (i32, i32) {
    if flak {
        (0, ballistic_scatter)
    } else {
        (ballistic_scatter / 2, ballistic_scatter)
    }
}

fn launch_scatter_with(
    delta: ProjectileCoord,
    bounds: (i32, i32),
    weapon_range: i32,
    flak: bool,
    mut random_ranged: impl FnMut(i32, i32) -> i32,
    trig: &TrigTable,
) -> ProjectileCoord {
    let magnitude = if flak {
        flak_magnitude(delta, bounds, weapon_range, &mut random_ranged)
    } else {
        random_ranged(bounds.0, bounds.1)
    };
    let raw = random_ranged(0, 0x7fff_fffe);
    scatter_delta(delta, magnitude, raw, trig)
}

pub(crate) fn bullet_fire_flak_placement(
    launch: ProjectileCoord,
    target: ProjectileCoord,
    ballistic_scatter: i32,
    weapon_range: i32,
    rng: &mut SimRng,
) -> ProjectileCoord {
    flak_placement_with(
        launch,
        target,
        ballistic_scatter,
        weapon_range,
        |low, high| rng.next_range_i32_inclusive(low, high),
        TrigTable::embedded(),
    )
}

fn flak_placement_with(
    launch: ProjectileCoord,
    target: ProjectileCoord,
    ballistic_scatter: i32,
    weapon_range: i32,
    mut random_ranged: impl FnMut(i32, i32) -> i32,
    trig: &TrigTable,
) -> ProjectileCoord {

    let delta = ProjectileCoord::new(
        launch.x.wrapping_sub(target.x),
        target.y.wrapping_sub(launch.y),
        launch.z.wrapping_sub(target.z),
    );
    let magnitude = flak_magnitude(
        delta,
        (0, ballistic_scatter << 1),
        weapon_range,
        &mut random_ranged,
    );
    let raw = random_ranged(0, 0x7fff_fffe);
    scatter_delta(target, magnitude, raw, trig)
}

fn flak_magnitude(
    delta: ProjectileCoord,
    bounds: (i32, i32),
    range: i32,
    random_ranged: &mut impl FnMut(i32, i32) -> i32,
) -> i32 {
    let distance = flak_scatter_distance(delta);
    random_ranged(bounds.0, bounds.1)
        .wrapping_mul(distance)
        .checked_div(range)
        .unwrap_or(0)
}

fn flak_scatter_distance(delta: ProjectileCoord) -> i32 {
    let float =
        |value: i32| f(X::store_f32(X::load_i32(value)).expect("finite scatter delta component"));
    let (x, y, z) = (float(delta.x), float(delta.y), X::load_i32(delta.z));
    int(sqrt(X::add(
        X::add(X::mul(x, x), X::mul(y, y)),
        X::mul(z, z),
    )))
}

fn scatter_delta(
    point: ProjectileCoord,
    magnitude: i32,
    raw: i32,
    trig: &TrigTable,
) -> ProjectileCoord {
    let angle = radians_from_facing16(facing16_from_angle(X::mul(
        X::mul(X::load_i32(raw), d(RANDOM_RANGED_UNIT_SCALE)),
        d(TWO_PI),
    )));
    offset_along(point, angle, magnitude, trig)
}

const MISSILE_PITCH: NativeF64Bits = NativeF64Bits::from_bits(0x3ff9_21c9_0fe8_fbda);

pub(crate) fn missile_launch_velocity(scale: NativeF64Bits) -> ProjectileVelocity {
    let trig = TrigTable::embedded();
    let (sine, cosine) = (
        trig.sin_from_table(d(MISSILE_PITCH)),
        trig.cos_from_table(d(MISSILE_PITCH)),
    );
    let scale = d(scale);
    ProjectileVelocity::from_native([
        store(X::mul(X::mul(cosine, cosine), scale)),
        store(X::mul(X::mul(cosine, sine), scale)),
        store(X::mul(sine, scale)),
    ])
}

pub(crate) fn airburst_launch_velocity(speed: i32, rng: &mut SimRng) -> ProjectileVelocity {
    const PITCH: NativeF64Bits = NativeF64Bits::from_bits(0x4012_d989_1049_ee22);
    const TURN: NativeF64Bits = NativeF64Bits::from_bits(0xbf19_222d_989f_5e57);
    let draw = rng.next_range_i32_inclusive(0, 32) as u8;
    let angle = i32::from((u16::from(draw) << 8) as i16) - 0x3fff;
    let heading = round(X::mul(X::load_i32(angle), d(TURN)));
    let trig = TrigTable::embedded();
    let sine = round(trig.sin_from_table(heading));
    let cosine = round(trig.cos_from_table(heading));
    let speed = X::load_i32(speed / 10);

    ProjectileVelocity::from_native([
        store(X::mul(X::mul(trig.cos_from_table(d(PITCH)), cosine), speed)),
        store(X::mul(X::mul(trig.cos_from_table(d(PITCH)), sine), speed)),
        store(X::mul(trig.sin_from_table(d(PITCH)), speed)),
    ])
}

pub(crate) fn ares_airburst_launch_velocity(speed: i32, rng: &mut SimRng) -> ProjectileVelocity {
    const TURN: NativeF64Bits = NativeF64Bits::from_bits(0xbf19_2214_7658_a371);
    const ALMOST_DOWN: NativeF64Bits = NativeF64Bits::from_bits(0xbcb1_a5ff_ffff_da55);
    let draw = rng.next_range_i32_inclusive(0, 31);
    let raw = i32::from((draw << 11) as u16 as i16);
    let radians = round(X::mul(X::load_i32(raw - 0x3fff), d(TURN)));
    let trig = TrigTable::embedded();
    let sine = round(trig.sin_from_table(radians));
    let cosine = round(trig.cos_from_table(radians));
    let flat = round(X::mul(X::load_i32(speed), d(ALMOST_DOWN)));
    ProjectileVelocity::from_native([
        store(X::mul(flat, cosine)),
        store(X::mul(flat, sine)),
        store(X::load_i32(speed.wrapping_neg())),
    ])
}

pub(crate) fn shrapnel_launch_velocity(
    origin: ProjectileCoord,
    target: ProjectileCoord,
    speed: i32,
    random_cell: bool,
) -> ProjectileVelocity {
    let trig = TrigTable::embedded();
    shrapnel_launch_with_table(origin, target, speed, random_cell, trig)
}

fn shrapnel_launch_with_table(
    origin: ProjectileCoord,
    target: ProjectileCoord,
    speed: i32,
    random_cell: bool,
    trig: &TrigTable,
) -> ProjectileVelocity {
    let zero = X::load_i32(0);

    let heading = radians_from_facing16(facing16_from_angle(atan(
        round(X::sub(X::load_i32(origin.y), X::load_i32(target.y))),
        round(X::sub(X::load_i32(target.x), X::load_i32(origin.x))),
    )));

    let seed = X::load_i32(100);
    let length = round(sqrt(X::add(square(seed), square(zero))));
    let mut v = [
        round(X::mul(trig.cos_from_table(d(heading)), length)),
        round(X::neg(X::mul(trig.sin_from_table(d(heading)), length))),
        zero,
    ];
    if random_cell {

        v = scale_to_speed(v, speed, |[x, y, z]| {
            X::add(X::add(square(z), square(x)), square(y))
        });
    }

    let [x, y, z] = v;
    let pitch = radians_from_facing16(facing16_from_angle(atan(
        z,
        sqrt(X::add(square(x), square(y))),
    )));
    let magnitude = round(sqrt(if random_cell {
        X::add(X::add(square(y), square(z)), square(x))
    } else {
        X::add(X::add(square(x), square(y)), square(z))
    }));
    if X::compare(d(pitch), zero) != X87Ordering::Equal {
        let cosine = trig.cos_from_table(d(pitch));
        v[0] = round(X::div(v[0], cosine).expect("nonzero existing pitch cosine"));
        v[1] = round(X::div(v[1], cosine).expect("nonzero existing pitch cosine"));
    }

    v = [
        round(X::mul(trig.cos_from_table(d(SHRAPNEL_PITCH)), v[0])),
        round(X::mul(trig.cos_from_table(d(SHRAPNEL_PITCH)), v[1])),
        round(X::mul(trig.sin_from_table(d(SHRAPNEL_PITCH)), magnitude)),
    ];
    if !random_cell {

        v = scale_to_speed(v, speed, |[x, y, z]| {
            X::add(X::add(square(x), square(y)), square(z))
        });
    }
    ProjectileVelocity::from_native(v.map(store))
}

fn scale_to_speed(
    mut v: [X87Value; 3],
    speed: i32,
    length2: impl Fn([X87Value; 3]) -> X87Value,
) -> [X87Value; 3] {
    let zero = X::load_i32(0);
    if v.iter()
        .all(|&axis| X::compare(axis, zero) == X87Ordering::Equal)
    {
        v[0] = X::load_i32(100);
    }
    let factor =
        X::div(X::load_i32(speed), sqrt(length2(v))).expect("positive shrapnel velocity length");
    v.map(|axis| round(X::mul(factor, axis)))
}

pub(crate) fn bullet_fire_homing_velocity(velocity: ProjectileVelocity) -> ProjectileVelocity {
    ProjectileVelocity::from_native(
        scale_to_speed(velocity.native().map(d), 1, |[x, y, z]| {
            X::add(X::add(square(z), square(y)), square(x))
        })
        .map(store),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AircraftBulletCourse {

    Level { apparent_speed: i32, facing: u16 },

    AtTarget {
        from: ProjectileCoord,
        to: ProjectileCoord,
        speed: i32,
    },
}

pub(crate) fn aircraft_bullet_velocity(
    velocity: ProjectileVelocity,
    course: AircraftBulletCourse,
) -> ProjectileVelocity {
    let trig = TrigTable::embedded();
    aircraft_bullet_velocity_with_table(velocity, course, trig)
}

fn aircraft_bullet_velocity_with_table(
    velocity: ProjectileVelocity,
    course: AircraftBulletCourse,
    trig: &TrigTable,
) -> ProjectileVelocity {
    let length3 = |[x, y, z]: [X87Value; 3]| X::add(X::add(square(x), square(y)), square(z));
    let scaled = |v: ProjectileVelocity, speed| {
        ProjectileVelocity::from_native(
            scale_to_speed(v.native().map(d), speed, length3).map(store),
        )
    };
    match course {
        AircraftBulletCourse::Level {
            apparent_speed,
            facing,
        } => {
            let v = scaled(velocity, apparent_speed);
            let v = apply_pitch(v, 0x4000, [0, 1, 2], trig);
            turn_xy(v, facing, trig)
        }
        AircraftBulletCourse::AtTarget { from, to, speed } => {
            let [dx, dy, dz] = [
                to.x.wrapping_sub(from.x),
                to.y.wrapping_sub(from.y),
                to.z.wrapping_sub(from.z),
            ]
            .map(X::load_i32);
            let heading = facing16_from_angle(atan(X::neg(dy), dx));
            let v = turn_xy(velocity, heading, trig);
            let pitch = facing16_from_angle(atan(dz, round(sqrt(X::add(square(dx), square(dy))))));
            let v = apply_pitch(v, pitch, [0, 1, 2], trig);
            scaled(v, speed)
        }
    }
}

pub fn fireat_launch(input: FireAtLaunch) -> Option<FireAtLaunchResult> {
    let trig = TrigTable::embedded();
    let acos_table = AcosTable::retail();
    let x = X::load_i32(input.delta.x);
    let y = X::load_i32(input.delta.y);
    let z = X::load_i32(input.delta.z);
    let x2 = round(X::mul(x, x));
    let distance = int(sqrt(X::add(X::add(X::mul(z, z), X::mul(y, y)), x2)));
    let mut speed = input.speed.min(distance / 2);

    if (input.vertical || input.homing) && input.radial_segments == 0 {
        speed = 1;
    }
    let heading = if input.radial_segments > 0 {

        let step = X::div(d(PI), X::load_i32(input.radial_segments))
            .expect("positive radial segment divisor");
        let offset = round(X::sub(
            X::mul(step, X::load_i32(input.radial_index)),
            d(PI_HALF),
        ));
        facing16_from_angle(X::add(d(radians_from_facing16(input.body_heading)), offset))
    } else {
        input.heading.unwrap_or_else(|| {
            facing16_from_angle(atan(X::load_i32(input.delta.y.wrapping_neg()), x))
        })
    };

    let scale =
        X::div(X::load_i32(speed), sqrt(X::load_i32(10000))).expect("positive native seed norm");
    let mut seed_x = round(X::mul(scale, X::load_i32(100)));
    let seed_y = round(X::mul(scale, X::load_i32(0)));
    if X::compare(seed_x, X::load_i32(0)) == X87Ordering::Equal
        && X::compare(seed_y, X::load_i32(0)) == X87Ordering::Equal
    {
        seed_x = X::load_i32(100);
    }
    let horizontal_seed = round(sqrt(X::add(X::mul(seed_x, seed_x), X::mul(seed_y, seed_y))));
    let heading_radians = radians_from_facing16(heading);
    let mut vx = round(X::mul(
        trig.cos_from_table(d(heading_radians)),
        horizontal_seed,
    ));
    let mut vy = round(X::neg(X::mul(
        trig.sin_from_table(d(heading_radians)),
        horizontal_seed,
    )));
    let vz = X::load_i32(0);
    let horizontal_range = || int(sqrt(X::add(X::mul(y, y), x2)));
    let pitch = if input.arcing {
        fireat_arc_pitch(
            acos_table,
            horizontal_range(),
            input.delta.z,
            speed,
            input.gravity,
            input.high_root,
        )?
    } else if let Some(downward) = input.voxel_downward {
        if downward { 0x8000 } else { 0x4000 }
    } else if input.delta.z.wrapping_abs() > 200 {
        let height = input.building_pitch_height.unwrap_or(input.delta.z);
        let absolute_height = height.wrapping_abs();
        let bias = if input.building_pitch_height.is_some() && absolute_height < 20 {
            0
        } else {
            20
        };
        let range = X::load_i32(horizontal_range());
        let minimum = d(NativeF64Bits::from_bits(0x3fa9_9999_9999_999a));
        let denominator = if less(range, minimum) { minimum } else { range };
        let angle = atan(
            X::sub(X::load_i32(absolute_height), X::load_i32(bias)),
            denominator,
        );
        facing16_from_angle(if height < 0 { X::neg(angle) } else { angle })
    } else {
        0x3fff
    };

    let existing_pitch = radians_from_facing16(facing16_from_angle(atan(
        vz,
        sqrt(X::add(X::mul(vx, vx), X::mul(vy, vy))),
    )));
    let magnitude = round(sqrt(X::add(
        X::add(X::mul(vx, vx), X::mul(vy, vy)),
        X::mul(vz, vz),
    )));
    if X::compare(d(existing_pitch), X::load_i32(0)) != X87Ordering::Equal {
        vx = round(
            X::div(vx, trig.cos_from_table(d(existing_pitch)))
                .expect("nonzero initial pitch cosine"),
        );
        vy = round(
            X::div(vy, trig.cos_from_table(d(existing_pitch)))
                .expect("nonzero initial pitch cosine"),
        );
    }
    let pitch_radians = radians_from_facing16(pitch);
    let velocity = [
        round(X::mul(trig.cos_from_table(d(pitch_radians)), vx)),
        round(X::mul(trig.cos_from_table(d(pitch_radians)), vy)),
        round(X::mul(trig.sin_from_table(d(pitch_radians)), magnitude)),
    ];
    #[cfg(any(test, feature = "test-support"))]
    let before_fire = ProjectileVelocity::from_native(velocity.map(store));

    let velocity = ProjectileVelocity::from_native(velocity.map(store));
    let velocity = if input.homing {
        bullet_fire_homing_velocity(velocity)
    } else {
        velocity
    };
    Some(FireAtLaunchResult {
        velocity,
        speed,
        #[cfg(any(test, feature = "test-support"))]
        before_fire,
    })
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;
    use serde_json::Value;

    fn coord(value: &Value) -> ProjectileCoord {
        let axis = |index: usize| value[index].as_i64().unwrap() as i32;
        ProjectileCoord::new(axis(0), axis(1), axis(2))
    }

    #[cfg(feature = "phobos")]
    #[test]
    fn phobos_type_gravity_changes_the_derived_launch_speed() {
        let projectile = |gravity| LaunchSpeedProjectile {
            rot: 0,
            floater: false,
            gravity,
        };
        let bits = |value: f64| NativeF64Bits::from_bits(value.to_bits());
        let stock = weapon_launch_speed(102, Some(projectile(None)), 6, 500);
        let same = weapon_launch_speed(102, Some(projectile(Some(bits(6.0)))), 6, 500);
        assert_eq!(same, stock);
        let heavy = weapon_launch_speed(102, Some(projectile(Some(bits(12.0)))), 6, 500);
        assert!(heavy > stock, "{heavy} vs {stock}");
    }

    #[test]
    fn jim_only_fireat_distance_uses_the_true_square() {
        let source = ProjectileCoord::new(0, 0, 0);
        let target = ProjectileCoord::new(64_000, 64_000, 0);
        let native = fireat_launch_distance(source, target, false);
        let jim_only = fireat_launch_distance(source, target, true);
        assert!(native < 30_000, "native wrapped distance {native}");
        assert!(
            (90_500..90_520).contains(&jim_only),
            "JIM-only distance {jim_only}"
        );
    }

}
