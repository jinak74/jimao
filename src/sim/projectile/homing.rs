use super::native_math::*;
use super::{
    ProjectileCollisionPolicy, ProjectileCoord as Coord, ProjectileGuidance,
    ProjectileVelocity as Velocity,
};
use crate::util::direction_tables::{facing16_from_angle, round_facing16_to_8};
use crate::util::native_x87::{
    MaskedX87Chop53 as M, MaskedX87Value, NativeF64Bits as D, X87Chop53 as X, X87Ordering,
};
use crate::util::retail_trig::TrigTable;

fn advance(p: Coord, v: Velocity, scale: i32) -> Coord {
    let step = v.integer_projection();
    Coord::new(
        p.x.wrapping_add(step.x.wrapping_mul(scale)),
        p.y.wrapping_add(step.y.wrapping_mul(scale)),
        p.z.wrapping_add(step.z.wrapping_mul(scale)),
    )
}
fn delta(a: Coord, b: Coord) -> Coord {
    Coord::new(
        a.x.wrapping_sub(b.x),
        a.y.wrapping_sub(b.y),
        a.z.wrapping_sub(b.z),
    )
}
fn distance(v: Coord, order: [usize; 3]) -> i32 {
    int(length3(Velocity::new(v.x, v.y, v.z), order))
}

pub(super) fn ramp(mut v: Velocity, g: &mut ProjectileGuidance, frame: i32) -> Velocity {
    let magnitude = round(length3(v, [0, 1, 2]));
    let maximum = X::load_i32(g.max_speed);
    if g.course_lock_duration == 0 {
        if g.max_speed >= 40
            || !less(
                X::add(magnitude, d(D::from_bits(0x3fe0_0000_0000_0000))),
                maximum,
            )
        {
            g.course_locked = false;
        }
    } else if g.course_frames < g.course_lock_duration {
        g.course_frames = g.course_frames.wrapping_add(1);
        if g.course_frames >= g.course_lock_duration {
            g.course_locked = false;
        }
    }
    let acceleration = if g.course_locked && g.course_lock_duration == 0 {
        i32::from(frame % 2 == 0)
    } else {
        g.acceleration
    };
    let next = match X::compare(magnitude, maximum) {
        X87Ordering::Less => {
            let increased = X::add(X::load_i32(acceleration), magnitude);
            round(if less(increased, maximum) {
                increased
            } else {
                maximum
            })
        }
        X87Ordering::Greater => {
            let reduced = X::sub(magnitude, X::load_i32(g.acceleration / 2));
            round(if less(X::load_i32(0), reduced) {
                reduced
            } else {
                X::load_i32(0)
            })
        }
        X87Ordering::Equal => return v,
    };
    if zero(v.x) && zero(v.y) && zero(v.z) {
        v.x = Velocity::new(100, 0, 0).x;
    }
    let scale = X::div(next, length3(v, [2, 1, 0])).expect("seeded native velocity");
    Velocity::from_native(v.native().map(|value| store(X::mul(scale, d(value)))))
}

pub(super) fn turn_word(
    g: &ProjectileGuidance,
    identity: i32,
    frame: i32,
    old: Coord,
    target: Coord,
    trig: &TrigTable,
) -> u16 {
    let phase = identity.wrapping_add(frame) % 15;
    let angle = store(X::mul(
        X::mul(X::load_i32(phase), d(D::from_bits(0x3fb1_1111_1111_1111))),
        d(D::from_bits(0x4019_21fb_5444_2d18)),
    ));
    let variation = M::load_f64(g.missile_rot_var);
    let varied = M::add(
        M::mul(
            MaskedX87Value::from(trig.sin_from_table(d(angle))),
            variation,
        ),
        M::add(variation, M::load_i32(1)),
    );
    let mut rate = M::ftol_i32_low_masked(M::mul(varied, M::load_i32(g.rot)));
    if distance(delta(old, target), [1, 2, 0]) < 256 {
        rate = int(X::mul(
            X::load_i32(rate),
            d(D::from_bits(0x3ff8_0000_0000_0000)),
        ));
    }
    if g.course_locked {
        0
    } else {
        (rate as u16 & 0xff) << 8
    }
}

fn clamp(current: u16, desired: u16, turn: u16) -> u16 {
    let change = desired.wrapping_sub(current) as i16;
    if i32::from(change).abs() <= i32::from(turn as i16).abs() {
        desired
    } else if change < 0 {
        current.wrapping_sub(turn)
    } else {
        current.wrapping_add(turn)
    }
}

pub(super) struct TrackResult {
    pub candidate: Coord,
    pub velocity: Velocity,
    pub reached_distance: i32,
}

pub(super) fn track(
    old: Coord,
    mut velocity: Velocity,
    target: Coord,
    turn: u16,
    g: &ProjectileGuidance,
    kind: &ProjectileCollisionPolicy,
    target_is_aircraft: bool,
    mut floor_with_bridge: impl FnMut(Coord) -> i32,
    trig: &TrigTable,
) -> TrackResult {
    if target == Coord::new(0, 0, 0) {
        let desired = clamp(pitch(velocity), 0x2000, turn);
        velocity = apply_pitch(velocity, desired, [1, 0, 2], trig);
        return TrackResult {
            candidate: advance(old, velocity, 1),
            velocity,
            reached_distance: int(length3(velocity, [2, 0, 1])),
        };
    }
    let mut candidate = advance(old, velocity, 1);
    let mut difference = delta(target, candidate);
    let distance3 = distance(difference, [0, 2, 1]);
    let horizontal = int(sqrt(X::add(
        square(X::load_i32(difference.x)),
        square(X::load_i32(difference.y)),
    )));
    let current_yaw = facing16_from_angle(atan(X::neg(d(velocity.y)), d(velocity.x)));
    let desired_yaw = facing16_from_angle(atan(
        X::neg(X::load_i32(difference.y)),
        X::load_i32(difference.x),
    ));
    velocity = turn_xy(velocity, clamp(current_yaw, desired_yaw, turn), trig);
    let current_pitch = pitch(velocity);
    let mut new_pitch = current_pitch;
    let quantum = round_facing16_to_8(turn);
    if !target_is_aircraft
        && (kind.airburst || horizontal > if g.very_high { 1536 } else { 768 })
        && quantum > 1
    {
        let floor = floor_with_bridge(advance(candidate, velocity, 6));
        let levels = if kind.airburst || g.very_high {
            10
        } else {
            (distance3 / 256).min(5)
        };
        if !kind.level {
            let error = candidate
                .z
                .wrapping_sub(levels.wrapping_mul(104))
                .wrapping_sub(floor);
            if error < -20 {
                candidate.z = candidate.z.wrapping_add(18);
            } else if error > 20 {
                candidate.z = candidate.z.wrapping_sub(18);
            }
            let desired = if error < -52 {
                0x2000
            } else if error > 52 {
                0x4800
            } else {
                0x4000
            };
            new_pitch = clamp(current_pitch, desired, ((turn as i16) / 2) as u16);
        }
    } else if !kind.level {
        let desired = pitch(Velocity::new(difference.x, difference.y, difference.z));
        new_pitch = clamp(
            current_pitch,
            desired,
            ((turn.wrapping_add(0x100) as i16) / 2) as u16,
        );
    }
    velocity = apply_pitch(velocity, new_pitch, [2, 0, 1], trig);

    difference.z = if kind.airburst { 0 } else { difference.z / 4 };
    TrackResult {
        candidate,
        velocity,
        reached_distance: distance(difference, [0, 2, 1]),
    }
}

pub(super) fn closing(
    g: &mut ProjectileGuidance,
    airburst: bool,
    old: Coord,
    candidate: Coord,
    target: Coord,
) -> bool {
    if g.course_locked {
        return false;
    }
    let delta = distance(delta(old, target), [2, 1, 0])
        .wrapping_sub(distance(delta(candidate, target), [2, 1, 0]));
    let accumulator = d(D::from_bits(g.closing_accumulator_bits));
    if g.closing_frames < 60 {
        g.closing_frames = g.closing_frames.wrapping_add(1);
        g.closing_accumulator_bits = store(X::add(X::load_i32(delta), accumulator)).bits();
        false
    } else {
        let value = X::add(
            X::mul(accumulator, d(D::from_bits(0x3fef_7777_7777_7777))),
            X::load_i32(delta),
        );
        g.closing_accumulator_bits = store(value).bits();
        !less(value, X::load_i32(0)) && less(value, X::load_i32(60)) && !airburst && !g.very_high
    }
}

pub(super) struct StepResult {
    pub candidate: Coord,
    pub impact: bool,
    pub reason: super::ProjectileDetonationReason,
}

pub(super) fn step(
    projectile: &mut super::Projectile,
    target_position: Coord,
    binary_frame: i32,
    target_is_aircraft: bool,
    safety_altitude: i32,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &crate::map::resolved_terrain::SharedCellDummy,
) -> StepResult {
    let mut guidance = projectile.guidance.expect("guided branch");
    let kind = projectile.collision;
    let previous_position = projectile.position;
    let mut impact_flag = false;
    let mut impact_reason = super::ProjectileDetonationReason::Collision;
    let trig = TrigTable::embedded();
    let ramped = ramp(projectile.velocity, &mut guidance, binary_frame);
    let turn = turn_word(
        &guidance,
        projectile.native_unique_id,
        binary_frame,
        previous_position,
        target_position,
        trig,
    );
    let tracked = track(
        previous_position,
        ramped,
        target_position,
        turn,
        &guidance,
        &kind,
        target_is_aircraft,
        |coord| {
            let floor = super::projectile_ground_z(terrain, shared_cell_dummy, coord);
            let cell = super::projectile_cell_at(terrain, shared_cell_dummy, coord);
            if super::is_structural_bridge_cell(&cell) {
                super::fixed_deck_z_for_cell_ref(terrain, &cell).unwrap_or_else(|| {
                    crate::sim::movement::ground_pose::z_at_height(floor, 0, true)
                })
            } else {
                floor
            }
        },
        trig,
    );
    let mut candidate = tracked.candidate;

    let candidate_cell = super::projectile_cell_at(terrain, shared_cell_dummy, candidate);
    let candidate_structural = super::is_structural_bridge_cell(&candidate_cell);
    projectile.velocity = tracked.velocity;
    projectile.speed_leptons_per_frame = super::projectile_velocity_magnitude(projectile.velocity)
        .clamp(0.0, f64::from(u16::MAX)) as u16;
    let old_height = previous_position
        .z
        .wrapping_sub(super::projectile_surface_z(
            terrain,
            shared_cell_dummy,
            previous_position,
            projectile.on_bridge,
        ));
    let (admit, snap) = super::homing_impact_admission(
        tracked.reached_distance,
        projectile.velocity,
        old_height,
        kind.airburst,
        target_position != Coord::new(0, 0, 0),
    );
    if admit {
        impact_flag = true;
        impact_reason = if old_height <= 0 {
            super::ProjectileDetonationReason::Collision
        } else {
            super::ProjectileDetonationReason::ReachedTarget
        };
        if snap {
            candidate = target_position;
        }
    }

    if target_position == Coord::new(0, 0, 0) && old_height >= safety_altitude {
        impact_flag = true;
    }
    if closing(
        &mut guidance,
        kind.airburst,
        previous_position,
        candidate,
        target_position,
    ) {
        impact_flag = true;
        impact_reason = super::ProjectileDetonationReason::ReachedTarget;
    }

    if !impact_flag {
        let bridge = if candidate_structural {
            Some(candidate_cell)
        } else {
            let previous_cell =
                super::projectile_cell_at(terrain, shared_cell_dummy, previous_position);
            super::is_structural_bridge_cell(&previous_cell).then_some(previous_cell)
        };
        if let Some(bridge) = bridge {
            let floor = super::projectile_ground_z(terrain, shared_cell_dummy, candidate);
            let deck = super::fixed_deck_z_for_cell_ref(terrain, &bridge)
                .unwrap_or_else(|| crate::sim::movement::ground_pose::z_at_height(floor, 0, true));
            if (previous_position.z < deck && candidate.z > deck)
                || (previous_position.z > deck && candidate.z < deck)
            {
                candidate.z = deck;
                impact_flag = true;
            }
        }
    }
    projectile.guidance = Some(guidance);
    StepResult {
        candidate,
        impact: impact_flag,
        reason: impact_reason,
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;
    use serde_json::Value;

    fn coord(v: &Value) -> Coord {
        Coord::new(
            v[0].as_i64().unwrap() as i32,
            v[1].as_i64().unwrap() as i32,
            v[2].as_i64().unwrap() as i32,
        )
    }
    fn bits(v: &Value) -> [u64; 3] {
        std::array::from_fn(|i| u64::from_str_radix(v[i].as_str().unwrap(), 16).unwrap())
    }

    #[test]
    fn an_infinite_rot_variation_turns_as_native_instead_of_stopping() {
        let g = ProjectileGuidance {
            rot: 60,
            missile_rot_var: D::from_bits(f64::INFINITY.to_bits()),
            course_lock_duration: 0,
            course_frames: 0,
            course_locked: false,
            very_high: false,
            max_speed: 102,
            acceleration: 3,
            closing_frames: 0,
            closing_accumulator_bits: 0,
        };
        let old = Coord::new(0, 0, 0);

        for (frame, target) in [(0, 4096), (4, 4096), (4, 100)] {
            let target = Coord::new(target, 0, 0);
            assert_eq!(
                turn_word(&g, 0, frame, old, target, TrigTable::embedded()),
                0
            );
        }
    }
}
