use glam::{IVec3, Mat4, Vec3};
use serde::{Deserialize, Serialize};

use crate::sim::rng::{SimRng, abs_before_modulo};
use crate::util::native_quaternion::quaternion_to_matrix;
use crate::util::native_x87::{
    NativeF32Bits, NativeF64Bits, NativeX87Error, X87Chop53, X87Ordering, X87Value, sqrt_approx_f32,
};

pub(crate) struct MeteorLaunch {
    pub start: IVec3,
    pub velocity: [NativeF32Bits; 3],

    pub duration: i32,
}

pub(crate) fn meteor_launch(
    origin: IVec3,
    lifetime: i32,
    min_z: NativeF64Bits,
    max_xy: NativeF64Bits,
    rng: &mut SimRng,
) -> Result<MeteorLaunch, NativeX87Error> {
    let y_draw = rng.next_u32();
    let x_draw = rng.next_u32();
    let max_xy = X87Chop53::load_f64(max_xy)?;
    let divisor = X87Chop53::ftol_i64(X87Chop53::add(max_xy, max_xy))? as i32;
    let axis = |draw| {
        X87Chop53::store_f32(X87Chop53::sub(
            X87Chop53::load_i32(abs_before_modulo(draw, divisor)),
            max_xy,
        ))
    };
    let mut y = axis(y_draw)?;
    let mut x = axis(x_draw)?;
    let z = X87Chop53::store_f32(X87Chop53::load_f64(min_z)?)?;
    if X87Chop53::compare(
        X87Chop53::load_f32(x)?,
        X87Chop53::neg(X87Chop53::load_f32(y)?),
    ) == X87Ordering::Less
    {
        x = NativeF32Bits::from_bits(x.bits() ^ 0x8000_0000);
        y = NativeF32Bits::from_bits(y.bits() ^ 0x8000_0000);
    }
    let duration = lifetime.wrapping_sub(rng.next_raw_abs_modulo(20) as i32);
    let place = |coord, velocity| -> Result<i32, NativeX87Error> {
        Ok(X87Chop53::ftol_i64(X87Chop53::sub(
            X87Chop53::load_i32(coord),
            X87Chop53::mul(
                X87Chop53::load_i32(duration),
                X87Chop53::load_f32(velocity)?,
            ),
        ))? as i32)
    };
    Ok(MeteorLaunch {
        start: IVec3::new(
            place(origin.x, x)?,
            place(origin.y, y)?,
            place(origin.z, z)?,
        ),
        velocity: [x, y, z],
        duration,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BounceState {

    elasticity: NativeF64Bits,

    gravity: NativeF64Bits,

    angular_velocity_magnitude: NativeF64Bits,

    position: [NativeF32Bits; 3],

    velocity: [NativeF32Bits; 3],

    orientation: [NativeF32Bits; 4],

    rotation: [NativeF32Bits; 4],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BounceOutcome {

    Falling,

    Bounced,

    Stopped,
}

impl BounceState {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn from_native_for_test(
        elasticity: NativeF64Bits,
        gravity: NativeF64Bits,
        angular_velocity_magnitude: NativeF64Bits,
        position: [NativeF32Bits; 3],
        velocity: [NativeF32Bits; 3],
        orientation: [NativeF32Bits; 4],
        rotation: [NativeF32Bits; 4],
    ) -> Self {
        Self {
            elasticity,
            gravity,
            angular_velocity_magnitude,
            position,
            velocity,
            orientation,
            rotation,
        }
    }

    pub const fn elasticity(&self) -> NativeF64Bits {
        self.elasticity
    }

    pub const fn gravity(&self) -> NativeF64Bits {
        self.gravity
    }

    pub const fn angular_velocity_magnitude(&self) -> NativeF64Bits {
        self.angular_velocity_magnitude
    }

    pub const fn position(&self) -> [NativeF32Bits; 3] {
        self.position
    }

    pub const fn velocity(&self) -> [NativeF32Bits; 3] {
        self.velocity
    }

    pub const fn orientation(&self) -> [NativeF32Bits; 4] {
        self.orientation
    }

    pub const fn rotation(&self) -> [NativeF32Bits; 4] {
        self.rotation
    }

    pub(crate) fn compensate_meteor_gravity(&mut self) -> Result<(), NativeX87Error> {
        self.velocity[2] = X87Chop53::store_f32(X87Chop53::add(
            X87Chop53::load_f32(self.velocity[2])?,
            X87Chop53::load_f64(self.gravity)?,
        ))?;
        Ok(())
    }

    pub(crate) fn hash_bits(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.elasticity.bits().hash(hasher);
        self.gravity.bits().hash(hasher);
        self.angular_velocity_magnitude.bits().hash(hasher);
        for axis in 0..3 {
            self.position[axis].bits().hash(hasher);
            self.velocity[axis].bits().hash(hasher);
        }
        for component in self.orientation.iter().chain(&self.rotation) {
            component.bits().hash(hasher);
        }
    }

    pub fn position_leptons(&self) -> IVec3 {
        IVec3::new(
            f32::from_bits(self.position[0].bits()) as i32,
            f32::from_bits(self.position[1].bits()) as i32,
            f32::from_bits(self.position[2].bits()) as i32,
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn velocity_f32(&self) -> [f32; 3] {
        [
            f32::from_bits(self.velocity[0].bits()),
            f32::from_bits(self.velocity[1].bits()),
            f32::from_bits(self.velocity[2].bits()),
        ]
    }
}

const AXIS_DRAW_MIN: i32 = -0xFFFF;
const AXIS_DRAW_MAX: i32 = 0xFFFF;

const AXIS_DRAW_SCALE: NativeF32Bits = NativeF32Bits::from_bits(0x3780_0080);

impl BounceState {

    pub fn init(
        start_coord: IVec3,
        elasticity: NativeF64Bits,
        gravity: NativeF64Bits,
        angular_velocity_magnitude: NativeF64Bits,
        start_velocity: [NativeF32Bits; 3],
        rotation_angle_per_tick: NativeF64Bits,
        rng: &mut SimRng,
    ) -> Result<Self, NativeX87Error> {

        let position = [
            X87Chop53::store_f32(X87Chop53::load_i32(start_coord.x))?,
            X87Chop53::store_f32(X87Chop53::load_i32(start_coord.y))?,
            X87Chop53::store_f32(X87Chop53::load_i32(start_coord.z))?,
        ];

        let scale = X87Chop53::load_f32(AXIS_DRAW_SCALE)?;
        let mut draws = [NativeF32Bits::POSITIVE_ZERO; 3];
        for component in draws.iter_mut() {
            let drawn = ranged_i32(rng, AXIS_DRAW_MIN, AXIS_DRAW_MAX);
            *component = X87Chop53::store_f32(X87Chop53::mul(X87Chop53::load_i32(drawn), scale))?;
        }
        let mut axis = [draws[2], draws[1], draws[0]];

        let x = X87Chop53::load_f32(axis[0])?;
        let y = X87Chop53::load_f32(axis[1])?;
        let z = X87Chop53::load_f32(axis[2])?;
        let magnitude = sqrt_approx_f32(X87Chop53::add(
            X87Chop53::add(X87Chop53::mul(y, y), X87Chop53::mul(z, z)),
            X87Chop53::mul(x, x),
        ))?;
        if magnitude != NativeF32Bits::POSITIVE_ZERO {
            let divisor = X87Chop53::load_f32(magnitude)?;
            for component in axis.iter_mut() {
                *component = X87Chop53::store_f32(X87Chop53::div(
                    X87Chop53::load_f32(*component)?,
                    divisor,
                )?)?;
            }
        }
        let angle = X87Chop53::store_f32(X87Chop53::load_f64(rotation_angle_per_tick)?)?;

        Ok(Self {
            elasticity,
            gravity,
            angular_velocity_magnitude,
            position,
            velocity: start_velocity,
            orientation: IDENTITY_QUATERNION,
            rotation: quaternion_from_axis_angle(axis, angle)?,
        })
    }

    pub fn drawing_matrix(&self) -> Result<[NativeF32Bits; 12], NativeX87Error> {
        quaternion_to_matrix(self.orientation)
    }
}

const IDENTITY_QUATERNION: [NativeF32Bits; 4] = [
    NativeF32Bits::POSITIVE_ZERO,
    NativeF32Bits::POSITIVE_ZERO,
    NativeF32Bits::POSITIVE_ZERO,
    NativeF32Bits::ONE,
];

const HALF: NativeF32Bits = NativeF32Bits::from_bits(0x3F00_0000);

fn load_all<const N: usize>(bits: [NativeF32Bits; N]) -> Result<[X87Value; N], NativeX87Error> {
    let mut values = [X87Chop53::load_i32(0); N];
    for (value, bits) in values.iter_mut().zip(bits) {
        *value = X87Chop53::load_f32(bits)?;
    }
    Ok(values)
}

fn stored(value: X87Value) -> Result<X87Value, NativeX87Error> {
    X87Chop53::load_f32(X87Chop53::store_f32(value)?)
}

fn quaternion_from_axis_angle(
    axis: [NativeF32Bits; 3],
    angle: NativeF32Bits,
) -> Result<[NativeF32Bits; 4], NativeX87Error> {
    let [x, y, z] = load_all(axis)?;
    let length = sqrt_approx_f32(X87Chop53::add(
        X87Chop53::add(X87Chop53::mul(z, z), X87Chop53::mul(y, y)),
        X87Chop53::mul(x, x),
    ))?;
    let mut normal = axis;
    if length != NativeF32Bits::POSITIVE_ZERO {
        let divisor = X87Chop53::load_f32(length)?;
        for component in normal.iter_mut() {
            *component =
                X87Chop53::store_f32(X87Chop53::div(X87Chop53::load_f32(*component)?, divisor)?)?;
        }
    }
    let half = X87Chop53::load_f64(X87Chop53::store_f64(X87Chop53::mul(
        X87Chop53::load_f32(angle)?,
        X87Chop53::load_f32(HALF)?,
    ))?)?;
    let table = crate::util::retail_trig::TrigTable::embedded();
    let sin = table.sin_from_table(half);
    let cos = table.cos_from_table(half);
    let [nx, ny, nz] = load_all(normal)?;
    Ok([
        X87Chop53::store_f32(X87Chop53::mul(nx, sin))?,
        X87Chop53::store_f32(X87Chop53::mul(ny, sin))?,
        X87Chop53::store_f32(X87Chop53::mul(nz, sin))?,
        X87Chop53::store_f32(cos)?,
    ])
}

fn quaternion_multiply(
    a: [NativeF32Bits; 4],
    b: [NativeF32Bits; 4],
) -> Result<[NativeF32Bits; 4], NativeX87Error> {
    let [ax, ay, az, aw] = load_all(a)?;
    let [bx, by, bz, bw] = load_all(b)?;
    let mul = X87Chop53::mul;
    let ax_bw = mul(ax, bw);
    let ay_bw = stored(mul(ay, bw))?;
    let az_bw = stored(mul(az, bw))?;
    let aw_bx = stored(mul(aw, bx))?;
    let by_aw = stored(mul(by, aw))?;
    let bz_aw = stored(mul(bz, aw))?;
    let cross_x = X87Chop53::sub(mul(ay, bz), mul(az, by));
    let cross_y = stored(X87Chop53::sub(mul(az, bx), mul(bz, ax)))?;
    let cross_z = stored(X87Chop53::sub(mul(by, ax), mul(ay, bx)))?;
    let product = [
        X87Chop53::store_f32(X87Chop53::add(X87Chop53::add(cross_x, aw_bx), ax_bw))?,
        X87Chop53::store_f32(X87Chop53::add(X87Chop53::add(ay_bw, by_aw), cross_y))?,
        X87Chop53::store_f32(X87Chop53::add(X87Chop53::add(az_bw, bz_aw), cross_z))?,
        X87Chop53::store_f32(X87Chop53::sub(
            mul(aw, bw),
            X87Chop53::add(X87Chop53::add(mul(az, bz), mul(ay, by)), mul(ax, bx)),
        ))?,
    ];
    let [rx, ry, rz, rw] = load_all(product)?;
    let norm = X87Chop53::add(
        X87Chop53::add(X87Chop53::add(mul(rz, rz), mul(ry, ry)), mul(rw, rw)),
        mul(rx, rx),
    );
    if X87Chop53::compare(norm, X87Chop53::load_i32(0)) == X87Ordering::Equal {
        return Ok(product);
    }
    let mut out = product;
    for component in out.iter_mut() {
        *component = X87Chop53::store_f32(X87Chop53::div(X87Chop53::load_f32(*component)?, norm)?)?;
    }
    Ok(out)
}

const FLAT_RAMP: u8 = 0;

const DECK_RISE_DROP_LEPTONS: i32 = 20;

const GROUND_CLAMP_WINDOW_LEPTONS: i32 = 100;

const BUILDING_LOOKUP_PROXIMITY_LEPTONS: f32 = 150.0;

const STOP_MAGNITUDE_THRESHOLD: f32 = 2.5;

const CLIFF_FALLING_VZ: NativeF64Bits = NativeF64Bits::from_bits((-0.0002f64).to_bits());
const CLIFF_RISING_VZ: NativeF64Bits = NativeF64Bits::from_bits((-0.0003f64).to_bits());
const CLIFF_RISE_MARGIN: NativeF32Bits = NativeF32Bits::from_bits(1.0f32.to_bits());

const CLIFF_FACE_LEVELS: i32 = 2;

pub trait BounceTerrain {

    type Cell;
    fn select_cell(&self, coord: IVec3) -> Self::Cell;
    fn selected_is_bridge(&self, cell: &Self::Cell) -> bool;

    fn ground_height_leptons(&self, coord: IVec3) -> i32;

    fn selected_fixed_deck_z(&self, _cell: &Self::Cell) -> Option<i32> {
        None
    }

    fn cell_height_level(&self, coord: IVec3) -> i32;

    fn ramp(&self, coord: IVec3) -> u8;

    fn cliff_face_direction(&self, coord: IVec3, previous: IVec3) -> Option<u8>;

    fn has_bounce_surface(&self, cell: &Self::Cell) -> bool;

    fn is_water(&self, coord: IVec3) -> bool;
}

fn ftol_coord(position: [NativeF32Bits; 3]) -> Result<IVec3, NativeX87Error> {
    Ok(IVec3::new(
        X87Chop53::ftol_i64(X87Chop53::load_f32(position[0])?)? as i32,
        X87Chop53::ftol_i64(X87Chop53::load_f32(position[1])?)? as i32,
        X87Chop53::ftol_i64(X87Chop53::load_f32(position[2])?)? as i32,
    ))
}

fn f32_of(bits: NativeF32Bits) -> f32 {
    f32::from_bits(bits.bits())
}

impl BounceState {

    pub fn reflect_off_ground(
        velocity: [NativeF32Bits; 3],
        elasticity: NativeF64Bits,
        ramp: u8,
    ) -> Result<Option<[NativeF32Bits; 3]>, NativeX87Error> {
        let scale = X87Chop53::store_f32(X87Chop53::load_f64(elasticity)?)?;
        if ramp != FLAT_RAMP {
            let Some(matrix) = crate::map::voxel_slope::slope_matrix(ramp) else {
                return Ok(None);
            };
            return crate::sim::particles::spark::reflect_slope_vector_with_elasticity(
                velocity, matrix, scale,
            )
            .map(Some);
        }
        let scale = X87Chop53::load_f32(scale)?;

        let mut out = [NativeF32Bits::POSITIVE_ZERO; 3];
        for (axis, component) in velocity.iter().enumerate() {
            let scaled = X87Chop53::mul(scale, X87Chop53::load_f32(*component)?);

            out[axis] = X87Chop53::store_f32(if axis == 2 {
                X87Chop53::neg(scaled)
            } else {
                scaled
            })?;
        }
        Ok(Some(out))
    }

    fn reflect_off_ground_or_flat(
        velocity: [NativeF32Bits; 3],
        elasticity: NativeF64Bits,
        ramp: u8,
    ) -> Result<[NativeF32Bits; 3], NativeX87Error> {
        if let Some(reflected) = Self::reflect_off_ground(velocity, elasticity, ramp)? {
            return Ok(reflected);
        }
        Ok(Self::reflect_off_ground(velocity, elasticity, FLAT_RAMP)?
            .expect("the flat ramp is always modelled"))
    }

    fn stop_magnitude(&self, terrain: &impl BounceTerrain) -> Result<i32, NativeX87Error> {
        let coord = ftol_coord(self.position)?;
        let ground = terrain.ground_height_leptons(coord);

        let z = X87Chop53::load_f32(self.position[2])?;
        let height_above_surface = |surface| {
            X87Chop53::ftol_i64(X87Chop53::sub(z, X87Chop53::load_i32(surface)))
                .map(|height| height as i32)
        };
        let mut height_above = height_above_surface(ground)?;
        let cell = terrain.select_cell(coord);
        if terrain.selected_is_bridge(&cell) {
            if let Some(deck) = terrain.selected_fixed_deck_z(&cell) {
                if X87Chop53::compare(z, X87Chop53::load_i32(deck))
                    != crate::util::native_x87::X87Ordering::Less
                {
                    height_above = height_above_surface(deck)?;
                }
            } else if height_above >= crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS {
                height_above -= crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS;
            }
        }
        let vx = X87Chop53::ftol_i64(X87Chop53::load_f32(self.velocity[0])?)? as i32;
        let vy = X87Chop53::ftol_i64(X87Chop53::load_f32(self.velocity[1])?)? as i32;
        let predictive_z = X87Chop53::ftol_i64(X87Chop53::add(
            X87Chop53::mul(
                X87Chop53::load_i32(height_above),
                X87Chop53::load_f64(self.gravity)?,
            ),
            X87Chop53::load_f32(self.velocity[2])?,
        ))? as i32;

        let pz = X87Chop53::load_i32(predictive_z);
        let fx = X87Chop53::load_i32(vx);
        let fy = X87Chop53::load_i32(vy);
        let root = sqrt_approx_f32(X87Chop53::add(
            X87Chop53::add(X87Chop53::mul(pz, pz), X87Chop53::mul(fx, fx)),
            X87Chop53::mul(fy, fy),
        ))?;
        Ok(X87Chop53::ftol_i64(X87Chop53::load_f32(root)?)? as i32)
    }

    pub fn update(
        &mut self,
        terrain: &impl BounceTerrain,
    ) -> Result<BounceOutcome, NativeX87Error> {

        let snapshot = (self.position, self.velocity);
        self.velocity[2] = X87Chop53::store_f32(X87Chop53::sub(
            X87Chop53::load_f32(self.velocity[2])?,
            X87Chop53::load_f64(self.gravity)?,
        ))?;

        let old_coord = ftol_coord(self.position)?;
        for axis in 0..3 {
            self.position[axis] = X87Chop53::store_f32(X87Chop53::add(
                X87Chop53::load_f32(self.position[axis])?,
                X87Chop53::load_f32(self.velocity[axis])?,
            ))?;
        }
        let new_coord = ftol_coord(self.position)?;

        let ground = terrain.ground_height_leptons(new_coord);
        let new_cell = terrain.select_cell(new_coord);

        let old_cell;
        let bridge_cell = if terrain.selected_is_bridge(&new_cell) {
            Some(&new_cell)
        } else {
            old_cell = terrain.select_cell(old_coord);
            terrain.selected_is_bridge(&old_cell).then_some(&old_cell)
        };
        let deck = bridge_cell
            .and_then(|cell| terrain.selected_fixed_deck_z(cell))
            .unwrap_or_else(|| {
                ground.wrapping_add(crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS)
            });

        let mut fell_through_deck = false;
        let mut rose_through_deck = false;
        if bridge_cell.is_some() {
            if new_coord.z < deck {
                fell_through_deck = deck <= old_coord.z;
            } else {
                rose_through_deck = old_coord.z < deck;
            }
        }

        let position_z = f32_of(self.position[2]);
        let ground_f = ground as f32;

        let building_surface = !fell_through_deck
            && !rose_through_deck
            && ground_f <= position_z
            && position_z - BUILDING_LOOKUP_PROXIMITY_LEPTONS < ground_f
            && terrain.has_bounce_surface(&new_cell);

        let clamp_to_surface = |state: &mut Self| {
            let clamp_floor = (ground - GROUND_CLAMP_WINDOW_LEPTONS) as f32;
            if clamp_floor < f32_of(state.position[2]) {
                state.position[2] = NativeF32Bits::from_bits(ground_f.to_bits());
            }
        };
        if position_z < ground_f {
            if fell_through_deck {
                self.position[2] = NativeF32Bits::from_bits((deck as f32).to_bits());
            } else if rose_through_deck {
                self.position[2] =
                    NativeF32Bits::from_bits(((deck - DECK_RISE_DROP_LEPTONS) as f32).to_bits());
            } else {
                clamp_to_surface(self);
            }
        } else if fell_through_deck {
            self.position[2] = NativeF32Bits::from_bits((deck as f32).to_bits());
        } else if rose_through_deck {
            self.position[2] =
                NativeF32Bits::from_bits(((deck - DECK_RISE_DROP_LEPTONS) as f32).to_bits());
        } else if !building_surface {

            return self.finish_tick(terrain, BounceOutcome::Falling);
        } else {
            clamp_to_surface(self);
        }

        self.velocity = Self::reflect_off_ground_or_flat(
            self.velocity,
            self.elasticity,
            terrain.ramp(new_coord),
        )?;

        for component in &mut self.rotation[..3] {
            *component = NativeF32Bits::from_bits(component.bits() ^ 0x8000_0000);
        }

        let old_level = terrain.cell_height_level(old_coord);
        let post_snap_coord = ftol_coord(self.position)?;
        let new_level = terrain.cell_height_level(post_snap_coord);
        if new_level.wrapping_sub(old_level) >= CLIFF_FACE_LEVELS
            && Self::enters_cliff_face(snapshot, self.position[2])?
        {
            (self.position, self.velocity) = snapshot;
            if let Some(direction) = terrain.cliff_face_direction(post_snap_coord, old_coord) {
                self.velocity = Self::reflect_off_cliff(self.velocity, self.elasticity, direction)?;
            }
        }

        self.finish_tick(terrain, BounceOutcome::Bounced)
    }

    fn reflect_off_cliff(
        velocity: [NativeF32Bits; 3],
        elasticity: NativeF64Bits,
        direction: u8,
    ) -> Result<[NativeF32Bits; 3], NativeX87Error> {
        const ROWS: [[f32; 12]; 5] = [
            [1., 0., 0., 0., 0., -1., 0., 0., 0., 0., 1., 0.],
            [0., 1., 0., 0., 1., 0., 0., 0., 0., 0., 1., 0.],
            [-1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.],
            [0., -1., 0., 0., -1., 0., 0., 0., 0., 0., 1., 0.],
            [0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0., 0.],
        ];

        let index = if direction >= 4 {
            direction - 4
        } else {
            direction
        };
        let row = ROWS
            .get(usize::from(index))
            .expect("Cell4848B0 cliff direction must be in0..8");
        let matrix = Mat4::from_cols_array_2d(&[
            [row[0], row[4], row[8], 0.],
            [row[1], row[5], row[9], 0.],
            [row[2], row[6], row[10], 0.],
            [row[3], row[7], row[11], 1.],
        ]);

        let transformed = crate::util::native_affine::transform_point(
            matrix,
            Vec3::from_array(velocity.map(f32_of)),
        )
        .ok_or(NativeX87Error::NonFiniteInput { format: "f32" })?;
        let scale = X87Chop53::load_f64(elasticity)?;
        let mut result = [NativeF32Bits::POSITIVE_ZERO; 3];
        for (axis, component) in transformed.to_array().into_iter().enumerate() {
            result[axis] = X87Chop53::store_f32(X87Chop53::mul(
                scale,
                X87Chop53::load_f32(NativeF32Bits::from_bits(component.to_bits()))?,
            ))?;
        }
        Ok(result)
    }

    fn enters_cliff_face(
        (position, velocity): ([NativeF32Bits; 3], [NativeF32Bits; 3]),
        now_z: NativeF32Bits,
    ) -> Result<bool, NativeX87Error> {
        use crate::util::native_x87::X87Ordering::{Greater, Less};
        let vz = X87Chop53::load_f32(velocity[2])?;
        let was_z = X87Chop53::load_f32(position[2])?;
        let now_z = X87Chop53::load_f32(now_z)?;
        if X87Chop53::compare(vz, X87Chop53::load_f64(CLIFF_FALLING_VZ)?) == Less
            && X87Chop53::compare(now_z, was_z) == Greater
        {
            return Ok(true);
        }
        if X87Chop53::compare(vz, X87Chop53::load_f64(CLIFF_RISING_VZ)?) == Less {
            return Ok(false);
        }
        let risen = X87Chop53::add(
            X87Chop53::add(vz, was_z),
            X87Chop53::load_f32(CLIFF_RISE_MARGIN)?,
        );
        Ok(X87Chop53::compare(risen, now_z) == Less)
    }

    fn finish_tick(
        &mut self,
        terrain: &impl BounceTerrain,
        contact: BounceOutcome,
    ) -> Result<BounceOutcome, NativeX87Error> {
        self.orientation = quaternion_multiply(self.orientation, self.rotation)?;
        let magnitude = self.stop_magnitude(terrain)?;
        if (magnitude as f32) < STOP_MAGNITUDE_THRESHOLD {
            return Ok(BounceOutcome::Stopped);
        }
        Ok(contact)
    }
}

fn ranged_i32(rng: &mut SimRng, low: i32, high: i32) -> i32 {
    let span = (high as i64 - low as i64) as u32;
    let drawn = rng.next_range_u32_inclusive(0, span);
    (low as i64 + drawn as i64) as i32
}

#[cfg(all(test, tests_sim_a_b))]
mod tests {
    use super::*;

    fn f64bits(value: f64) -> NativeF64Bits {
        NativeF64Bits::from_bits(value.to_bits())
    }

    fn f32bits(value: f32) -> NativeF32Bits {
        NativeF32Bits::from_bits(value.to_bits())
    }

    fn init_at(coord: IVec3, elasticity: f64, rng: &mut SimRng) -> BounceState {
        BounceState::init(
            coord,
            f64bits(elasticity),
            f64bits(1.4),
            NativeF64Bits::POSITIVE_ZERO,
            [f32bits(3.0), f32bits(-4.0), f32bits(12.0)],
            f64bits(0.2),
            rng,
        )
        .expect("init stays inside the verified x87 domain")
    }

    #[test]
    fn gsi_05_14_flat_reflection_flips_z_and_damps_all_three() {

        let v = [f32bits(3.0), f32bits(-4.0), f32bits(12.0)];
        let out = BounceState::reflect_off_ground(v, f64bits(0.5), 0)
            .expect("flat reflection stays in the x87 domain")
            .expect("ramp 0 is modelled");
        let got = [
            f32::from_bits(out[0].bits()),
            f32::from_bits(out[1].bits()),
            f32::from_bits(out[2].bits()),
        ];
        assert_eq!(got, [1.5, -2.0, -6.0]);
    }

    #[test]
    fn gsi_05_14_zero_elasticity_kills_the_bounce() {

        let v = [f32bits(3.0), f32bits(-4.0), f32bits(12.0)];
        let out = BounceState::reflect_off_ground(v, NativeF64Bits::POSITIVE_ZERO, 0)
            .expect("zero elasticity is in domain")
            .expect("ramp 0 is modelled");
        for component in out {
            assert_eq!(f32::from_bits(component.bits()).abs(), 0.0);
        }
    }

    #[test]
    fn a_tire_rebounds_down_a_sloped_cell() {

        let velocity = [f32bits(5.0), f32bits(4.0), f32bits(-26.4)];
        let reflected = BounceState::reflect_off_ground(velocity, f64bits(f64::from(0.8_f32)), 1)
            .unwrap()
            .expect("stock ramp");
        assert_eq!(raw(reflected), [0xc17f_2e14, 0x404c_cccb, 0x4166_958a]);
    }

    #[test]
    fn gsi_05_14_elasticity_is_narrowed_to_f32_before_scaling() {

        let v = [
            f32bits(1.0),
            NativeF32Bits::POSITIVE_ZERO,
            NativeF32Bits::POSITIVE_ZERO,
        ];
        let out = BounceState::reflect_off_ground(v, f64bits(0.1), 0)
            .expect("in domain")
            .expect("ramp 0 is modelled");
        assert_eq!(
            out[0].bits(),
            0x3DCC_CCCC,
            "the chopped narrowing of 0.1, not the rounded one"
        );
        assert_ne!(
            out[0].bits(),
            (0.1_f64 as f32).to_bits(),
            "Rust's `as f32` rounds to nearest and would give 0x3DCCCCCD"
        );
    }

    #[test]
    fn gsi_05_14_init_takes_exactly_three_axis_draws() {

        let mut rng = SimRng::new(77);
        let _ = init_at(IVec3::new(1024, 2048, 96), 0.8, &mut rng);

        let mut expected = SimRng::new(77);
        for _ in 0..3 {
            expected.next_range_u32_inclusive(0, (0xFFFF - -0xFFFF) as u32);
        }
        assert_eq!(rng.logical_view(), expected.logical_view());
    }

    fn bits<const N: usize>(value: &serde_json::Value) -> [NativeF32Bits; N] {
        std::array::from_fn(|i| NativeF32Bits::from_bits(value[i].as_u64().unwrap() as u32))
    }

    fn raw<const N: usize>(values: [NativeF32Bits; N]) -> [u32; N] {
        values.map(NativeF32Bits::bits)
    }

    fn hex_bytes(hex: &str) -> Vec<u8> {
        (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap())
            .collect()
    }
}
