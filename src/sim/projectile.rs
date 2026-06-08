mod homing;
pub mod launch;
pub(crate) mod native_math;

use std::collections::BTreeMap;

use crate::map::resolved_terrain::{ResolvedTerrainGrid, SharedCellDummy};
use crate::sim::anim_class::AnimId;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::rng::SimRng;
use crate::sim::touch_log::{TouchLogs, Touched};

const NUKE_WARHEAD: &str = "NUKE";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ProjectileCoord {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ProjectileVelocity {
    pub x: crate::util::native_x87::NativeF64Bits,
    pub y: crate::util::native_x87::NativeF64Bits,
    pub z: crate::util::native_x87::NativeF64Bits,
}

impl ProjectileVelocity {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        use crate::util::native_x87::NativeF64Bits;

        Self {
            x: NativeF64Bits::from_bits((x as f64).to_bits()),
            y: NativeF64Bits::from_bits((y as f64).to_bits()),
            z: NativeF64Bits::from_bits((z as f64).to_bits()),
        }
    }

    pub const fn from_native(components: [crate::util::native_x87::NativeF64Bits; 3]) -> Self {
        Self {
            x: components[0],
            y: components[1],
            z: components[2],
        }
    }

    pub const fn native(self) -> [crate::util::native_x87::NativeF64Bits; 3] {
        [self.x, self.y, self.z]
    }

    pub fn integer_projection(self) -> ProjectileCoord {
        let [x, y, z] = ProjectileCollisionMotion::quantized(self.native());
        ProjectileCoord::new(x, y, z)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ProjectileTrajectory {
    Straight,
    Ballistic,

    Vertical {
        detonation_altitude: i32,
        acceleration: i32,
        max_speed: i32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ProjectileGuidance {
    pub rot: i32,
    pub missile_rot_var: crate::util::native_x87::NativeF64Bits,

    pub course_lock_duration: i32,
    pub course_frames: i32,
    pub course_locked: bool,
    pub very_high: bool,

    pub max_speed: i32,
    pub acceleration: i32,

    pub closing_frames: i32,
    pub closing_accumulator_bits: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ProjectileVisualState {
    pub anim_low: u8,
    pub anim_high: u8,
    pub anim_rate: u8,
    pub runtime_frame: u8,
    pub runtime_countdown: u8,
}

impl ProjectileVisualState {
    pub const fn new(anim_low: u8, anim_high: u8, anim_rate: u8) -> Self {
        Self {
            anim_low,
            anim_high,
            anim_rate,
            runtime_frame: 0,
            runtime_countdown: anim_rate,
        }
    }

    pub fn advance(&mut self) {
        if self.anim_low == 0 && self.anim_high == 0 {
            return;
        }
        self.runtime_countdown = self.runtime_countdown.wrapping_sub(1);
        if self.runtime_countdown != 0 {
            return;
        }
        self.runtime_countdown = self.anim_rate;
        self.runtime_frame = self.runtime_frame.wrapping_add(1);
        if self.runtime_frame > self.anim_high {
            self.runtime_frame = self.anim_low;
        }
    }
}

impl ProjectileCoord {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }

    pub(crate) fn distance_from_squared(self, other: Self) -> f64 {
        let dx = f64::from(self.x.wrapping_sub(other.x));
        let dy = f64::from(self.y.wrapping_sub(other.y));
        let dz = f64::from(self.z.wrapping_sub(other.z));
        dx * dx + dy * dy + dz * dz
    }
}

pub(crate) fn cell_ground_coord(
    terrain: Option<&ResolvedTerrainGrid>,
    rx: u16,
    ry: u16,
) -> ProjectileCoord {
    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    let point = crate::sim::movement::target_cell_coord(rx, ry, cells.as_ref());
    ProjectileCoord::new(point.x, point.y, point.z)
}

pub(crate) fn cell_target_coord(
    terrain: Option<&ResolvedTerrainGrid>,
    rx: u16,
    ry: u16,
) -> ProjectileCoord {
    let cell = crate::sim::cell_rect::get_cellclass_fallback(terrain, i32::from(rx), i32::from(ry));
    cell_ref_target_coord(terrain, &cell)
}

pub(crate) fn cell_ref_target_coord(
    terrain: Option<&ResolvedTerrainGrid>,
    cell: &crate::sim::cell_rect::CellRef<'_>,
) -> ProjectileCoord {
    let ground = cell.get_coords();
    let mut coord = ProjectileCoord::new(ground.x, ground.y, ground.z);
    if is_structural_bridge_cell(cell) {
        coord.z = fixed_deck_z_for_cell_ref(terrain, cell)
            .unwrap_or_else(|| crate::sim::movement::ground_pose::z_at_height(ground.z, 0, true));
    }
    coord
}

pub(crate) fn fixed_deck_z_for_cell_ref(
    terrain: Option<&ResolvedTerrainGrid>,
    cell: &crate::sim::cell_rect::CellRef<'_>,
) -> Option<i32> {
    let crate::sim::cell_rect::CellRef::Real(cell) = cell else {
        return None;
    };
    let terrain = terrain?;
    let index = terrain.native_fixed_cell_index(cell.rx as i16, cell.ry as i16)?;
    crate::sim::movement::ground_pose::corrected_deck_z(
        terrain,
        crate::map::cell_index::NativeCellIdentity::Real(index),
    )
}

pub(crate) fn dummy_cell_ground_coord(dummy: &SharedCellDummy) -> ProjectileCoord {
    let point = crate::sim::cell_rect::CellRef::Dummy {
        cell: dummy.clone(),
    }
    .get_coords();
    ProjectileCoord::new(point.x, point.y, point.z)
}

pub(crate) fn dummy_cell_target_coord(dummy: &SharedCellDummy) -> ProjectileCoord {
    cell_ref_target_coord(
        None,
        &crate::sim::cell_rect::CellRef::Dummy {
            cell: dummy.clone(),
        },
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ProjectileTarget {
    Entity(u64),

    Cell {
        rx: u16,
        ry: u16,
    },

    None,

    DummyCell,

    Terrain(u64),
}

impl ProjectileTarget {

    pub(crate) fn looked_up_cell(terrain: Option<&ResolvedTerrainGrid>, rx: u16, ry: u16) -> Self {
        if terrain.is_none() {
            return Self::Cell { rx, ry };
        }
        Self::of_cell(&crate::sim::cell_rect::get_cellclass_fallback(
            terrain,
            i32::from(rx),
            i32::from(ry),
        ))
    }

    pub(crate) fn of_cell(cell: &crate::sim::cell_rect::CellRef<'_>) -> Self {
        match cell {
            crate::sim::cell_rect::CellRef::Real(cell) => Self::Cell {
                rx: cell.rx,
                ry: cell.ry,
            },
            crate::sim::cell_rect::CellRef::Dummy { .. } => Self::DummyCell,
        }
    }

    pub(crate) fn object_id(self) -> Option<u64> {
        match self {
            Self::Entity(id) | Self::Terrain(id) => Some(id),
            Self::Cell { .. } | Self::None | Self::DummyCell => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum TargetExpiryPolicy {

    Expire,

    DetonateAtLastKnown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProjectileCollisionPolicy {

    pub level: bool,

    pub subject_to_walls: bool,

    pub native_cell_collision: bool,

    pub dropping: bool,
    pub subject_to_cliffs: bool,
    pub flak_scatter: bool,
    pub anti_air: bool,

    pub airburst: bool,

    #[serde(default)]
    pub explodes_airburst: Option<bool>,
    pub inaccurate: bool,

    pub floater: bool,

    #[cfg(feature = "phobos")]
    #[serde(default)]
    pub gravity: Option<crate::util::native_x87::NativeF64Bits>,

    pub elasticity_bits: u64,

    #[serde(default)]
    pub arcing: bool,

    #[serde(default)]
    pub subject_to_solid: bool,
}

impl ProjectileCollisionPolicy {
    pub const NONE: Self = Self {
        level: false,
        subject_to_walls: false,
        native_cell_collision: false,
        dropping: false,
        subject_to_cliffs: false,
        flak_scatter: false,
        anti_air: false,
        airburst: false,
        explodes_airburst: None,
        inaccurate: false,
        floater: false,
        #[cfg(feature = "phobos")]
        gravity: None,
        elasticity_bits: 0x3fe8_0000_0000_0000,
        arcing: false,
        subject_to_solid: false,
    };

    pub const fn explodes_airburst(&self) -> bool {
        match self.explodes_airburst {
            Some(value) => value,
            None => self.airburst,
        }
    }

    #[cfg(feature = "phobos")]
    pub(crate) const fn gravity(&self) -> Option<crate::util::native_x87::NativeF64Bits> {
        self.gravity
    }

    #[cfg(not(feature = "phobos"))]
    pub(crate) const fn gravity(&self) -> Option<crate::util::native_x87::NativeF64Bits> {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectileBridgeCrossing {
    None,
    Up,
    Down,
}

pub fn projectile_bridge_crossing(
    previous_z: i32,
    candidate_z: i32,
    surface_z: i32,
) -> ProjectileBridgeCrossing {
    if previous_z < surface_z && candidate_z >= surface_z {
        ProjectileBridgeCrossing::Up
    } else if previous_z >= surface_z && candidate_z < surface_z {
        ProjectileBridgeCrossing::Down
    } else {
        ProjectileBridgeCrossing::None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectileCollisionResponse {
    TargetZClamp(ProjectileCoord),

    Ordinary {
        candidate: ProjectileCoord,
        velocity: ProjectileVelocity,
        impact: bool,
        near_target: bool,
        left_map: bool,
    },

    ImpactLadder(ImpactLadderWorld),

    AresFirestorm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProjectileTargetQuery {
    GetCoords,
    TargetAim,
    GuidanceAim,
}

#[derive(Debug, Clone, Copy)]
pub enum ProjectileCollisionPhase {
    Ordinary {

        persistent_velocity: ProjectileVelocity,
        motion: ProjectileCollisionMotion,
    },
    Shared,

    ImpactLadder,

    AresFirestorm,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImpactLadderTarget {

    pub coords: ProjectileCoord,

    pub aim: ProjectileCoord,

    pub offset_coords: ProjectileCoord,

    pub in_air: bool,

    pub ground_layer: bool,

    pub distance: i32,

    pub building_offset: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ImpactLadderWorld {

    pub target: Option<ImpactLadderTarget>,

    pub em_effect: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImpactLadderBullet {

    pub location: ProjectileCoord,

    pub reference: ProjectileCoord,

    pub impact_flag: bool,
    pub inaccurate: bool,
    pub airburst: bool,
    pub arcing: bool,

    pub homing: bool,
}

pub fn resolve_impact_coord(
    bullet: &ImpactLadderBullet,
    world: &ImpactLadderWorld,
) -> ProjectileCoord {
    let mut coord = bullet.location;
    if bullet.inaccurate {
        return coord;
    }
    if let Some(target) = world.target
        && coord_distance(bullet.location, target.coords) < 0x20
        && !bullet.airburst
    {
        coord = target.coords;
    }
    if world.em_effect || bullet.airburst {
        return coord;
    }
    if !bullet.impact_flag
        && !bullet.arcing
        && !bullet.homing
        && bullet.reference != ProjectileCoord::new(0, 0, 0)
    {
        coord = bullet.reference;
    }
    let Some(target) = world.target else {
        return coord;
    };
    if target.in_air && !target.ground_layer {
        if target.distance < 0x80 {
            coord = target.offset_coords;
        }
    } else if target.distance < 0x2A {
        coord = if target.building_offset {
            target.offset_coords
        } else {
            target.aim
        };
    }
    coord
}

#[derive(Debug, Clone, Copy)]
pub struct ProjectileCollisionMotion {
    pub candidate: [crate::util::native_x87::NativeF64Bits; 3],
    pub velocity: [crate::util::native_x87::NativeF64Bits; 3],
}

impl ProjectileCollisionMotion {
    pub fn from_coordinate(candidate: ProjectileCoord, velocity: ProjectileVelocity) -> Self {
        use crate::util::native_x87::NativeF64Bits;
        Self {
            candidate: [candidate.x, candidate.y, candidate.z]
                .map(|value| NativeF64Bits::from_bits(f64::from(value).to_bits())),
            velocity: velocity.native(),
        }
    }

    pub fn candidate_coord(&self) -> ProjectileCoord {
        let [x, y, z] = Self::quantized(self.candidate);
        ProjectileCoord::new(x, y, z)
    }

    pub fn quantized(values: [crate::util::native_x87::NativeF64Bits; 3]) -> [i32; 3] {
        use crate::util::native_x87::X87Chop53;
        values.map(|value| {
            X87Chop53::ftol_i64(X87Chop53::load_f64(value).expect("finite collision input"))
                .expect("representable collision coordinate") as i32
        })
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn projectile_slope_reflect_with_elasticity(
    velocity: ProjectileVelocity,
    slope_type: u8,
    elasticity_bits: u64,
) -> Option<ProjectileVelocity> {
    let input = ProjectileCollisionMotion::from_coordinate(ProjectileCoord::new(0, 0, 0), velocity)
        .velocity;
    let reflected = projectile_slope_reflect_double(input, slope_type, elasticity_bits)?;
    Some(ProjectileVelocity::from_native(reflected))
}

pub(crate) fn projectile_slope_reflect_double(
    velocity: [crate::util::native_x87::NativeF64Bits; 3],
    slope_type: u8,
    elasticity_bits: u64,
) -> Option<[crate::util::native_x87::NativeF64Bits; 3]> {
    use crate::util::native_x87::{NativeF64Bits, X87Chop53};
    let matrix = crate::map::voxel_slope::slope_matrix(slope_type)?;
    let mut vector = [crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO; 3];
    for (out, input) in vector.iter_mut().zip(velocity) {
        *out = X87Chop53::store_f32(X87Chop53::load_f64(input).ok()?).ok()?;
    }
    let elasticity =
        X87Chop53::store_f32(X87Chop53::load_f64(NativeF64Bits::from_bits(elasticity_bits)).ok()?)
            .ok()?;
    let reflected = crate::sim::particles::spark::reflect_slope_vector_with_elasticity(
        vector, matrix, elasticity,
    )
    .ok()?;
    Some(
        reflected.map(|value| {
            NativeF64Bits::from_bits(f64::from(f32::from_bits(value.bits())).to_bits())
        }),
    )
}

pub fn projectile_next_cluster_coord(
    grid: crate::map::cell_index::CellGrid,
    impact: ProjectileCoord,
    scenario_rng: &mut SimRng,
) -> ProjectileCoord {
    let distance = scenario_rng.next_range_i32_inclusive(0x100, 0x200);
    let (x, y) = crate::sim::combat::inviso_scatter::random_direction_coord(
        grid,
        scenario_rng,
        impact.x,
        impact.y,
        distance,
        crate::sim::combat::inviso_scatter::RandomDirectionSnap::Preserve,
    );
    ProjectileCoord::new(x, y, impact.z)
}

pub fn projectile_random_shrapnel_cell(
    center_rx: i32,
    center_ry: i32,
    scenario_rng: &mut SimRng,
) -> (i32, i32) {
    let dx = scenario_rng.next_range_u32_inclusive(0, 4) as i32 - 2;
    let dy = scenario_rng.next_range_u32_inclusive(0, 4) as i32 - 2;
    (center_rx + dx, center_ry + dy)
}

pub fn projectile_shrapnel_count(
    configured_count: i32,
    has_firer: bool,
    distance_to_firer_cells: i32,
) -> Option<u32> {
    if configured_count >= 0 {
        return Some(configured_count as u32);
    }
    if !has_firer {
        return Some(3);
    }
    let count = configured_count
        .saturating_neg()
        .saturating_sub(distance_to_firer_cells);
    (count > 0).then_some(count as u32)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpecialDetonationAction {

    MindControl,

    IvanBomb,

    ElectricAssault,

    Parasite,

    Temporal,

    Locomotor,

    Airstrike,

    DirectRocker,

    BombDisarm,

    MakesDisguise,

    NukeMaker,

    OrdinaryDamage,
}

impl SpecialDetonationAction {

    #[cfg(test)]
    pub fn suppresses_ordinary_damage(self) -> bool {
        self != SpecialDetonationAction::OrdinaryDamage
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SpecialDetonationFlags {
    pub mind_control: bool,
    pub ivan_bomb: bool,
    pub electric_assault: bool,
    pub parasite: bool,
    pub temporal: bool,
    pub is_locomotor: bool,
    pub airstrike: bool,
    pub direct_rocker: bool,
    pub bomb_disarm: bool,
    pub makes_disguise: bool,
    pub nuke_maker: bool,
}

impl SpecialDetonationFlags {

    pub fn of(warhead: &crate::rules::warhead_type::WarheadType) -> Self {
        Self {
            mind_control: warhead.mind_control,
            ivan_bomb: warhead.ivan_bomb,
            electric_assault: warhead.electric_assault,
            parasite: warhead.parasite,
            temporal: warhead.temporal,
            is_locomotor: warhead.is_locomotor,
            airstrike: warhead.airstrike,
            direct_rocker: warhead.direct_rocker,
            bomb_disarm: warhead.bomb_disarm,
            makes_disguise: warhead.makes_disguise,
            nuke_maker: warhead.nuke_maker,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SpecialDetonationTarget {

    pub is_unit: bool,
}

pub fn projectile_special_detonation_action(
    flags: SpecialDetonationFlags,
    target: SpecialDetonationTarget,
) -> SpecialDetonationAction {
    if flags.mind_control {
        SpecialDetonationAction::MindControl
    } else if flags.ivan_bomb {
        SpecialDetonationAction::IvanBomb
    } else if flags.electric_assault {
        SpecialDetonationAction::ElectricAssault
    } else if flags.parasite {
        SpecialDetonationAction::Parasite
    } else if flags.temporal {
        SpecialDetonationAction::Temporal
    } else if flags.is_locomotor {
        SpecialDetonationAction::Locomotor
    } else if flags.airstrike {

        SpecialDetonationAction::Airstrike
    } else if flags.direct_rocker && target.is_unit {

        SpecialDetonationAction::DirectRocker
    } else if flags.bomb_disarm {
        SpecialDetonationAction::BombDisarm
    } else if flags.makes_disguise {
        SpecialDetonationAction::MakesDisguise
    } else if flags.nuke_maker {
        SpecialDetonationAction::NukeMaker
    } else {
        SpecialDetonationAction::OrdinaryDamage
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProjectilePayload {

    pub base_damage: i32,
    pub warhead: InternedId,

    projectile_type: Option<InternedId>,

    installed_weapon: Option<InternedId>,

    bright: bool,

    #[cfg(feature = "phobos")]
    #[serde(default = "default_firepower_multiplier")]
    firepower_multiplier: crate::util::native_x87::NativeF64Bits,

    #[cfg(feature = "phobos")]
    #[serde(default)]
    source_house: Option<InternedId>,

    damage_multiplier: i32,

    #[serde(default)]
    ares_range: Option<i32>,
}

#[cfg(feature = "phobos")]
fn default_firepower_multiplier() -> crate::util::native_x87::NativeF64Bits {
    crate::util::native_x87::NativeF64Bits::ONE
}

impl ProjectilePayload {

    pub const UNSCALED: i32 = 256;

    pub fn new(
        base_damage: i32,
        warhead: InternedId,
        projectile_type: Option<InternedId>,
        bright: bool,
    ) -> Self {
        Self {
            base_damage,
            warhead,
            projectile_type,
            installed_weapon: None,
            bright,
            damage_multiplier: Self::UNSCALED,
            #[cfg(feature = "phobos")]
            firepower_multiplier: crate::util::native_x87::NativeF64Bits::ONE,
            #[cfg(feature = "phobos")]
            source_house: None,
            ares_range: None,
        }
    }

    pub fn projectile_type(&self) -> Option<InternedId> {
        self.projectile_type
    }

    pub fn installed_weapon(&self) -> Option<InternedId> {
        self.installed_weapon
    }

    pub fn bright(&self) -> bool {
        self.bright
    }

    pub(crate) fn with_ares_range(self, ares_range: Option<i32>) -> Self {
        Self { ares_range, ..self }
    }

    pub(crate) fn with_projectile_type(self, projectile_type: Option<InternedId>) -> Self {
        Self {
            projectile_type,
            ..self
        }
    }

    pub fn with_installed_weapon(mut self, weapon: Option<InternedId>) -> Self {
        self.installed_weapon = weapon;
        self
    }

    pub fn with_damage_multiplier(self, damage_multiplier: i32) -> Self {
        Self {
            damage_multiplier,
            ..self
        }
    }

    pub fn damage_multiplier(&self) -> i32 {
        self.damage_multiplier
    }

    #[cfg(feature = "phobos")]
    pub const fn firepower_multiplier(&self) -> crate::util::native_x87::NativeF64Bits {
        self.firepower_multiplier
    }

    #[cfg(feature = "phobos")]
    pub fn with_firepower_multiplier(
        mut self,
        firepower_multiplier: crate::util::native_x87::NativeF64Bits,
    ) -> Self {
        self.firepower_multiplier = firepower_multiplier;
        self
    }

    #[cfg(feature = "phobos")]
    pub fn source_house(&self) -> Option<InternedId> {
        self.source_house
    }

    #[cfg(feature = "phobos")]
    pub fn with_source_house(mut self, house: Option<InternedId>) -> Self {
        self.source_house = house;
        self
    }

    pub fn area_damage(&self) -> i32 {
        self.damage_multiplier.wrapping_mul(self.base_damage) >> 8
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProjectileLineTrail {
    pub color: [u8; 3],
    pub decrement: i32,
}

impl ProjectileLineTrail {
    pub(crate) fn from_type(
        kind: &crate::rules::projectile_type::ProjectileType,
        override_color: [u8; 3],
    ) -> Option<Self> {
        kind.use_line_trail.then_some(Self {
            color: if override_color.iter().any(|&c| c != 0) {
                override_color
            } else {
                kind.line_trail_color
            },
            decrement: kind.line_trail_color_decrement,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProjectileSpawn {

    pub native_unique_id: i32,
    pub line_trail: Option<ProjectileLineTrail>,

    pub flat: bool,
    pub source_id: u64,

    pub origin: ProjectileCoord,
    pub target: ProjectileTarget,

    pub initial_target_position: ProjectileCoord,
    pub payload: ProjectilePayload,

    pub speed_leptons_per_frame: u16,
    pub velocity: ProjectileVelocity,
    pub trajectory: ProjectileTrajectory,

    pub guidance: Option<ProjectileGuidance>,
    pub visual: ProjectileVisualState,

    pub arm_frames: i32,

    pub fuse_frames: Option<u16>,

    pub ranged_fuse: bool,

    pub tracks_target: bool,
    pub target_expiry: TargetExpiryPolicy,
    pub collision: ProjectileCollisionPolicy,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Projectile {
    id: u64,
    native_unique_id: i32,

    #[serde(skip)]
    in_logic_vector: bool,
    source_id: u64,
    position: ProjectileCoord,

    launch_origin: ProjectileCoord,
    launch_target: ProjectileCoord,

    previous_cell: (i16, i16),
    target: ProjectileTarget,
    last_target_position: ProjectileCoord,
    payload: ProjectilePayload,
    speed_leptons_per_frame: u16,
    velocity: ProjectileVelocity,
    trajectory: ProjectileTrajectory,
    guidance: Option<ProjectileGuidance>,
    visual: ProjectileVisualState,

    arm_timer: crate::sim::timer::CdTimer,
    fuse_frames_remaining: Option<u16>,
    ranged_fuse: bool,

    proximity_reference: ProjectileCoord,
    last_distance_half: i32,
    tracks_target: bool,
    target_expiry: TargetExpiryPolicy,
    collision: ProjectileCollisionPolicy,

    #[serde(default)]
    on_bridge: bool,

    #[serde(default)]
    firer_house: Option<InternedId>,

    #[cfg(feature = "phobos")]
    #[serde(default)]
    phobos_firer_house: Option<InternedId>,

    #[serde(default)]
    ares_nuke_sw: Option<InternedId>,

    #[serde(default)]
    awaiting_anim: bool,

    #[serde(default)]
    awaited_anim: Option<AnimId>,
}

impl Projectile {
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_arm_timer_for_test(&mut self, value: crate::sim::timer::CdTimer) {
        self.arm_timer = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_in_logic_vector_for_test(&mut self, value: bool) {
        self.in_logic_vector = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_last_distance_half_for_test(&mut self, value: i32) {
        self.last_distance_half = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_on_bridge_for_test(&mut self, value: bool) {
        self.on_bridge = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_payload_for_test(&mut self, value: ProjectilePayload) {
        self.payload = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_position_for_test(&mut self, value: ProjectileCoord) {
        self.position = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_previous_cell_for_test(&mut self, value: (i16, i16)) {
        self.previous_cell = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_proximity_reference_for_test(&mut self, value: ProjectileCoord) {
        self.proximity_reference = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_source_id_for_test(&mut self, value: u64) {
        self.source_id = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_speed_leptons_per_frame_for_test(&mut self, value: u16) {
        self.speed_leptons_per_frame = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_target_for_test(&mut self, value: ProjectileTarget) {
        self.target = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_velocity_for_test(&mut self, value: ProjectileVelocity) {
        self.velocity = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn collision_mut_for_test(&mut self) -> &mut ProjectileCollisionPolicy {
        &mut self.collision
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn guidance_mut_for_test(&mut self) -> &mut Option<ProjectileGuidance> {
        &mut self.guidance
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn velocity_mut_for_test(&mut self) -> &mut ProjectileVelocity {
        &mut self.velocity
    }

    pub(crate) fn mark_logic_membership(&mut self, member: bool) {
        self.in_logic_vector = member;
    }

    pub const fn id(&self) -> u64 {
        self.id
    }

    pub const fn native_unique_id(&self) -> i32 {
        self.native_unique_id
    }

    pub const fn in_logic_vector(&self) -> bool {
        self.in_logic_vector
    }

    pub const fn source_id(&self) -> u64 {
        self.source_id
    }

    pub const fn position(&self) -> ProjectileCoord {
        self.position
    }

    pub const fn launch_origin(&self) -> ProjectileCoord {
        self.launch_origin
    }

    pub const fn launch_target(&self) -> ProjectileCoord {
        self.launch_target
    }

    pub const fn previous_cell(&self) -> (i16, i16) {
        self.previous_cell
    }

    pub const fn target(&self) -> ProjectileTarget {
        self.target
    }

    pub const fn last_target_position(&self) -> ProjectileCoord {
        self.last_target_position
    }

    pub const fn payload(&self) -> ProjectilePayload {
        self.payload
    }

    pub const fn speed_leptons_per_frame(&self) -> u16 {
        self.speed_leptons_per_frame
    }

    pub const fn velocity(&self) -> ProjectileVelocity {
        self.velocity
    }

    pub const fn trajectory(&self) -> ProjectileTrajectory {
        self.trajectory
    }

    pub const fn guidance(&self) -> Option<ProjectileGuidance> {
        self.guidance
    }

    pub const fn visual(&self) -> &ProjectileVisualState {
        &self.visual
    }

    pub const fn arm_timer(&self) -> &crate::sim::timer::CdTimer {
        &self.arm_timer
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn arm_timer_mut_for_test(&mut self) -> &mut crate::sim::timer::CdTimer {
        &mut self.arm_timer
    }

    pub const fn fuse_frames_remaining(&self) -> Option<u16> {
        self.fuse_frames_remaining
    }

    pub const fn ranged_fuse(&self) -> bool {
        self.ranged_fuse
    }

    pub const fn proximity_reference(&self) -> ProjectileCoord {
        self.proximity_reference
    }

    pub const fn last_distance_half(&self) -> i32 {
        self.last_distance_half
    }

    pub const fn tracks_target(&self) -> bool {
        self.tracks_target
    }

    pub const fn target_expiry(&self) -> TargetExpiryPolicy {
        self.target_expiry
    }

    pub const fn collision(&self) -> ProjectileCollisionPolicy {
        self.collision
    }

    pub const fn on_bridge(&self) -> bool {
        self.on_bridge
    }

    pub(crate) fn expiry_names(&self) -> [Option<u64>; 3] {
        [
            (self.source_id != crate::sim::combat::RAD_NO_ATTACKER).then_some(self.source_id),
            self.target.object_id(),
            self.awaited_anim,
        ]
    }

    pub fn firer_house(&self) -> Option<InternedId> {
        self.firer_house
    }

    #[cfg(feature = "phobos")]
    pub fn phobos_firer_house(&self) -> Option<InternedId> {
        self.phobos_firer_house
    }

    pub(crate) fn ares_nuke_sw(&self) -> Option<InternedId> {
        self.ares_nuke_sw
    }

    pub fn awaiting_anim(&self) -> bool {
        self.awaiting_anim
    }

    pub fn awaited_anim(&self) -> Option<AnimId> {
        self.awaited_anim
    }

    pub(crate) fn nuke_impact(
        &mut self,
        nuke: &NukeImpactContext<'_>,
        terrain: Option<&ResolvedTerrainGrid>,
        shared_cell_dummy: &SharedCellDummy,
        candidate: ProjectileCoord,
    ) -> Option<ProjectileNukeImpact> {

        if let Some(ares) = nuke.ares {
            let ball = ares(self.payload.warhead, self.ares_nuke_sw);
            if !ball.sw_bullet && ball.flash.is_none() && !ball.pre_impact_anim {
                return None;
            }
            if ball.sw_bullet {
                self.position =
                    raise_to_ground(self.position, terrain, shared_cell_dummy, self.on_bridge);
            }
            let waits = ball.pre_impact_anim;
            if waits {
                self.awaiting_anim = true;
                self.awaited_anim = None;
                self.previous_cell = ((candidate.x / 256) as i16, (candidate.y / 256) as i16);
            }
            return Some(ProjectileNukeImpact {
                projectile_id: self.id,
                waits,
                ares: Some(ball),
            });
        }
        if !nuke
            .interner
            .resolve(self.payload.warhead)
            .eq_ignore_ascii_case(NUKE_WARHEAD)
        {
            return None;
        }
        self.position = raise_to_ground(self.position, terrain, shared_cell_dummy, self.on_bridge);
        let waits = (nuke.nuke_ball_type)();
        if waits {
            self.awaiting_anim = true;
            self.awaited_anim = None;
            self.previous_cell = ((candidate.x / 256) as i16, (candidate.y / 256) as i16);
        }
        Some(ProjectileNukeImpact {
            projectile_id: self.id,
            waits,
            ares: None,
        })
    }

    pub(crate) fn impact_ladder_bullet(&self, impact_flag: bool) -> ImpactLadderBullet {
        ImpactLadderBullet {
            location: self.position,
            reference: self.proximity_reference,
            impact_flag,
            inaccurate: self.collision.inaccurate,
            airburst: self.collision.explodes_airburst(),
            arcing: self.collision.arcing,
            homing: self.tracks_target,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ProjectileDetonationReason {
    ReachedTarget,
    Fuse,
    Collision,
    TargetExpired,

    DeathWeapon,

    AttachEffectShot,

    AnimEnded,

    CritWarhead,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProjectileDetonation {
    pub projectile_id: u64,
    pub source_id: u64,
    pub target: ProjectileTarget,
    pub impact: ProjectileCoord,
    pub payload: ProjectilePayload,
    pub reason: ProjectileDetonationReason,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProjectileNukeImpact {
    projectile_id: u64,
    waits: bool,

    ares: Option<AresNukeBall>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AresNukeBall {
    pub(crate) sw_bullet: bool,
    pub(crate) radar: bool,
    pub(crate) flash: Option<i32>,
    pub(crate) pre_impact_anim: bool,
    pub(crate) nuke_sw: Option<InternedId>,
}

impl ProjectileNukeImpact {
    pub(crate) fn projectile_id(self) -> u64 {
        self.projectile_id
    }

    pub(crate) fn waits(self) -> bool {
        self.waits
    }

    pub(crate) fn ares(self) -> Option<AresNukeBall> {
        self.ares
    }
}

pub struct NukeImpactContext<'a> {
    interner: &'a StringInterner,
    nuke_ball_type: &'a dyn Fn() -> bool,
    ares: Option<&'a dyn Fn(InternedId, Option<InternedId>) -> AresNukeBall>,
}

impl<'a> NukeImpactContext<'a> {

    pub(crate) fn new(interner: &'a StringInterner, nuke_ball_type: &'a dyn Fn() -> bool) -> Self {
        Self {
            interner,
            nuke_ball_type,
            ares: None,
        }
    }

    pub(crate) fn with_ares(
        self,
        ares: &'a dyn Fn(InternedId, Option<InternedId>) -> AresNukeBall,
    ) -> Self {
        Self {
            ares: Some(ares),
            ..self
        }
    }
}

#[cfg(all(test, tests_sim_p_s))]
#[path = "projectile/trailer_tests.rs"]
mod trailer_tests;

pub(crate) struct ProjectileAiHead {
    id: u64,
    phase: ProjectileAiPhase,
}

enum ProjectileAiPhase {
    Waiting,
    AnimEnded,
    Flight(ProjectileCoord),
}

impl ProjectileStore {

    pub(crate) fn trailer<'a>(
        &self,
        head: &ProjectileAiHead,
        kind: &'a crate::rules::projectile_type::ProjectileType,
        binary_frame: u32,
    ) -> Option<(&'a str, ProjectileCoord)> {
        let ProjectileAiPhase::Flight(position) = head.phase else {
            return None;
        };
        let name = kind.trailer.as_deref()?;

        let scaled = self
            .get(head.id)
            .and_then(|bullet| bullet.payload.projectile_type())
            .map_or(0, |kind| self.scaled_spawn_delay(kind));
        let delay = if scaled != 0 {
            scaled
        } else {
            kind.spawn_delay
        };

        let Some(remainder) = (binary_frame as i32).checked_rem(delay) else {
            log::warn!("Bullet Trailer [{name}] not spawned: SpawnDelay={delay} cannot divide");
            return None;
        };
        (remainder == 0).then_some((name, position))
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ProjectileAdvanceResult {
    pub detonations: Vec<ProjectileDetonation>,
    pub expired: Vec<u64>,
    nuke_impacts: Vec<ProjectileNukeImpact>,

    pub(crate) ares_firestormed: bool,
}

impl ProjectileAdvanceResult {

    pub(crate) fn nuke_impacts(&self) -> &[ProjectileNukeImpact] {
        &self.nuke_impacts
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ProjectileStore {
    projectiles: BTreeMap<u64, Projectile>,

    scalable_members: Vec<u64>,

    scaled_spawn_delays: BTreeMap<InternedId, i32>,

    #[serde(skip)]
    touched: TouchLogs<1>,
}

impl ProjectileStore {

    pub(crate) fn init_scalable(
        &mut self,
        id: u64,
        kind: &crate::rules::projectile_type::ProjectileType,
    ) {
        let Some(type_id) = self
            .get(id)
            .and_then(|bullet| bullet.payload.projectile_type())
        else {
            return;
        };
        if !kind.scalable {
            return;
        }
        self.scalable_members.push(id);

        let count =
            i32::try_from(self.scalable_members.len()).expect("native scalable vector count");
        let delay = kind
            .spawn_delay
            .wrapping_add(count.wrapping_sub(5).max(0) / 3);
        self.set_scaled_spawn_delay(type_id, delay);
    }

    fn set_scaled_spawn_delay(&mut self, type_id: InternedId, delay: i32) {
        if delay == 0 {
            self.scaled_spawn_delays.remove(&type_id);
        } else {
            self.scaled_spawn_delays.insert(type_id, delay);
        }
    }

    pub(crate) fn scaled_spawn_delay(&self, type_id: InternedId) -> i32 {
        self.scaled_spawn_delays.get(&type_id).copied().unwrap_or(0)
    }

    pub(crate) fn scalable_enrolled(&self, id: u64) -> bool {
        self.scalable_members.contains(&id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn scalable_members(&self) -> &[u64] {
        &self.scalable_members
    }

    pub(crate) fn hash_scalable_runtime(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        if !self.scalable_members.is_empty() || !self.scaled_spawn_delays.is_empty() {
            b"bullet-scalable-runtime-v1".hash(hasher);
            self.scalable_members.hash(hasher);
            self.scaled_spawn_delays.hash(hasher);
        }
    }

    pub(crate) fn validate_scalable_runtime(
        &self,
        interner: &crate::sim::intern::StringInterner,
    ) -> Result<(), &'static str> {
        for id in &self.scalable_members {
            let Some(type_id) = self
                .get(*id)
                .and_then(|bullet| bullet.payload.projectile_type())
            else {
                return Err("scalable member must reference a stored typed Bullet");
            };
            if interner.try_resolve(type_id).is_none() {
                return Err("scalable member type must resolve in the interner");
            }
        }
        for (&type_id, &delay) in &self.scaled_spawn_delays {
            if interner.try_resolve(type_id).is_none() {
                return Err("scaled delay type must resolve in the interner");
            }
            if delay == 0 {
                return Err("zero scaled delay must use the constructor default");
            }
        }
        Ok(())
    }

    pub(crate) fn restore_scalable_after_load(&mut self) {
        self.scalable_members.clear();
    }

    pub(crate) fn restart_arm_timers_after_load(&mut self, frame: i32) {
        for projectile in self.projectiles.values_mut() {
            projectile.arm_timer.start(frame, 0);
        }
    }

    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.projectiles.len()
    }

    pub fn is_empty(&self) -> bool {
        self.projectiles.is_empty()
    }

    pub fn get(&self, id: u64) -> Option<&Projectile> {
        self.projectiles.get(&id)
    }

    pub(crate) fn neuter(&mut self, id: u64) {
        if let Some(bullet) = self.get_mut(id) {
            bullet.payload.base_damage = 0;
            bullet.payload.damage_multiplier = 0;
        }
    }

    pub(crate) fn current_detonation(&self, request: ProjectileDetonation) -> ProjectileDetonation {
        self.get(request.projectile_id).map_or(request, |bullet| {
            detonation(bullet, request.impact, request.reason)
        })
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Projectile> {
        let stored = self.projectiles.len();
        let projectile = self.projectiles.get_mut(&id)?;
        self.touched.note(id, stored);
        Some(projectile)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&u64, &Projectile)> {
        self.projectiles.iter()
    }

    pub(crate) fn iter_mut(&mut self) -> impl Iterator<Item = (&u64, &mut Projectile)> {
        self.touched.note_all();
        self.projectiles.iter_mut()
    }

    pub(crate) fn remove(&mut self, id: u64) -> Option<Projectile> {
        let removed = self.projectiles.remove(&id);
        if removed.is_some() {
            self.touched.note(id, self.projectiles.len());
        }
        removed
    }

    pub(crate) fn take_touched(&mut self) -> Touched {
        self.touched.take(0)
    }

    pub(crate) fn lose_targets(&mut self, target_id: u64, replacement: ProjectileTarget) {
        let stored = self.projectiles.len();
        for (&id, projectile) in self.projectiles.iter_mut().rev() {
            if projectile.target.object_id() == Some(target_id) {
                projectile.target = replacement;
                self.touched.note(id, stored);
            }
        }
    }

    pub(crate) fn pointer_expired(
        &mut self,
        projectile_id: u64,
        expired_id: u64,
        replacement_target: ProjectileTarget,
        expired_scalable_bullet_uninit: bool,
    ) -> Option<(bool, bool)> {
        let projectile = self.get_mut(projectile_id)?;
        let mut changed = false;
        if projectile.source_id == expired_id {
            changed |= expired_id != crate::sim::combat::RAD_NO_ATTACKER;
            projectile.source_id = crate::sim::combat::RAD_NO_ATTACKER;
        }
        if projectile.target.object_id() == Some(expired_id) {
            projectile.target = replacement_target;
            changed = true;
        }

        if projectile.awaited_anim == Some(expired_id) {
            projectile.awaited_anim = None;
            changed = true;
        }

        if expired_scalable_bullet_uninit
            && let Some(index) = self
                .scalable_members
                .iter()
                .position(|&id| id == expired_id)
        {
            self.scalable_members.remove(index);

            return Some((
                changed,
                self.scalable_members[index..].contains(&expired_id),
            ));
        }
        Some((changed, false))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn spawn(&mut self, id: u64, spawn: ProjectileSpawn) -> u64 {
        self.spawn_at(id, 0, spawn, spawn.origin)
    }

    pub(crate) fn construct(
        &mut self,
        id: u64,
        native_unique_id: i32,
        binary_frame: u32,
        source_id: u64,
        target: ProjectileTarget,
        payload: ProjectilePayload,
    ) -> u64 {
        let zero = ProjectileCoord::new(0, 0, 0);
        assert!(
            !self.projectiles.contains_key(&id),
            "duplicate Bullet identity {id}"
        );
        self.touched.note(id, self.projectiles.len());
        self.projectiles.insert(
            id,
            Projectile {
                id,
                native_unique_id,
                in_logic_vector: false,
                source_id,
                position: zero,
                launch_origin: zero,
                launch_target: zero,
                previous_cell: (-1, -1),
                target,
                last_target_position: zero,
                payload,
                speed_leptons_per_frame: 0,
                velocity: ProjectileVelocity::new(0, 0, 0),
                trajectory: ProjectileTrajectory::Straight,
                guidance: None,
                visual: ProjectileVisualState::new(0, 0, 0),
                arm_timer: crate::sim::timer::CdTimer::started(binary_frame as i32, 0),
                fuse_frames_remaining: None,
                ranged_fuse: false,
                proximity_reference: zero,
                last_distance_half: 0,
                tracks_target: false,
                target_expiry: TargetExpiryPolicy::DetonateAtLastKnown,
                collision: ProjectileCollisionPolicy::NONE,
                on_bridge: false,
                firer_house: None,
                #[cfg(feature = "phobos")]
                phobos_firer_house: None,
                ares_nuke_sw: None,
                awaiting_anim: false,
                awaited_anim: None,
            },
        );
        id
    }

    pub(crate) fn spawn_at(
        &mut self,
        id: u64,
        binary_frame: u32,
        spawn: ProjectileSpawn,
        location: ProjectileCoord,
    ) -> u64 {
        self.construct(
            id,
            spawn.native_unique_id,
            binary_frame,
            spawn.source_id,
            spawn.target,
            spawn.payload,
        );

        let projectile = self.get_mut(id).expect("constructed Bullet");
        projectile.position = location;
        projectile.launch_origin = spawn.origin;
        projectile.launch_target = spawn.initial_target_position;
        projectile.previous_cell = ((spawn.origin.x / 256) as i16, (spawn.origin.y / 256) as i16);
        projectile.last_target_position = spawn.initial_target_position;
        projectile.speed_leptons_per_frame = spawn.speed_leptons_per_frame;
        projectile.velocity = spawn.velocity;
        projectile.trajectory = spawn.trajectory;
        projectile.guidance = spawn.guidance;
        projectile.visual = spawn.visual;
        projectile.arm_timer =
            crate::sim::timer::CdTimer::started(binary_frame as i32, spawn.arm_frames);
        projectile.fuse_frames_remaining = spawn.fuse_frames;
        projectile.ranged_fuse = spawn.ranged_fuse;
        projectile.proximity_reference = spawn.initial_target_position;

        projectile.last_distance_half =
            proximity_initial_distance(location, spawn.initial_target_position);
        projectile.tracks_target = spawn.tracks_target;
        projectile.target_expiry = spawn.target_expiry;
        projectile.collision = spawn.collision;
        id
    }

    pub(crate) fn await_anim(&mut self, id: u64, anim: Option<AnimId>) {
        if let Some(projectile) = self.get_mut(id) {
            projectile.awaited_anim = anim;
        }
    }

    pub(crate) fn set_firer_house(&mut self, id: u64, house: Option<InternedId>) {
        if let Some(projectile) = self.get_mut(id) {
            projectile.firer_house = house;
        }
    }

    pub(crate) fn follow_awaited_anim(
        &mut self,
        id: u64,
        at: ProjectileCoord,
        target: ProjectileTarget,
    ) {
        if let Some(projectile) = self.get_mut(id)
            && projectile.awaiting_anim
            && projectile.awaited_anim.is_some()
        {
            projectile.position = at;
            projectile.target = target;
        }
    }

    pub(crate) fn set_ares_nuke_sw(&mut self, id: u64, sw_type: Option<InternedId>) {
        if let Some(projectile) = self.get_mut(id) {
            projectile.ares_nuke_sw = sw_type;
        }
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn set_phobos_firer_house(&mut self, id: u64, house: Option<InternedId>) {
        if let Some(projectile) = self.get_mut(id) {
            projectile.phobos_firer_house = house;
        }
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn set_phobos_firepower_multiplier_if_default(
        &mut self,
        id: u64,
        value: crate::util::native_x87::NativeF64Bits,
    ) {
        if let Some(projectile) = self.get_mut(id)
            && projectile.payload.firepower_multiplier
                == crate::util::native_x87::NativeF64Bits::ONE
        {
            projectile.payload.firepower_multiplier = value;
        }
    }

    pub(crate) fn ares_firestorm_retarget(&mut self, id: u64, target: ProjectileTarget) {
        if let Some(projectile) = self.get_mut(id) {
            projectile.target = target;
        }
    }

    pub(crate) fn set_owner(&mut self, id: u64, owner: u64) {
        if let Some(projectile) = self.get_mut(id) {
            projectile.source_id = owner;
        }
    }

    pub fn redirect(&mut self, id: u64, velocity: ProjectileVelocity) {
        if let Some(projectile) = self.get_mut(id) {
            projectile.velocity = velocity;
            projectile.speed_leptons_per_frame =
                projectile_velocity_magnitude(velocity).clamp(0.0, f64::from(u16::MAX)) as u16;
        }
    }

    pub(crate) fn fire_inviso(&mut self, id: u64, placement: ProjectileCoord, on_bridge: bool) {
        let Some(projectile) = self.get_mut(id) else {
            return;
        };
        projectile.position = placement;
        projectile.speed_leptons_per_frame = 0;
        projectile.velocity = if projectile.guidance.is_some() {
            ProjectileVelocity::new(1, 0, 0)
        } else {
            ProjectileVelocity::new(0, 0, 0)
        };
        if let Some(guidance) = projectile.guidance.as_mut() {
            guidance.max_speed = 0;
        }
        projectile.proximity_reference = placement;
        projectile.last_distance_half = proximity_initial_distance(placement, placement);
        projectile.on_bridge = on_bridge;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn advance(
        &mut self,
        binary_frame: u32,
        target_positions: &BTreeMap<u64, ProjectileCoord>,
        terrain: Option<&ResolvedTerrainGrid>,
        shared_cell_dummy: &SharedCellDummy,
        mut collides_at: impl FnMut(&Projectile, ProjectileCoord) -> Option<ProjectileCollisionResponse>,
    ) -> ProjectileAdvanceResult {
        let ids: Vec<u64> = self.projectiles.keys().copied().collect();
        let mut result = ProjectileAdvanceResult::default();
        for id in ids {
            let Some(mut advanced) = self.advance_one(
                id,
                binary_frame,
                |id| target_positions.get(&id).copied(),
                terrain,
                shared_cell_dummy,
                crate::rules::ruleset::GeneralRules::default().gravity,
                false,
                false,
                crate::rules::ruleset::GeneralRules::default().safety_altitude,
                |projectile, candidate, phase| match phase {
                    ProjectileCollisionPhase::Ordinary { .. } => None,
                    ProjectileCollisionPhase::Shared => collides_at(projectile, candidate),
                    ProjectileCollisionPhase::ImpactLadder => None,
                    ProjectileCollisionPhase::AresFirestorm => None,
                },
                None,
            ) else {
                continue;
            };
            result.detonations.append(&mut advanced.detonations);
            result.expired.append(&mut advanced.expired);
            result.nuke_impacts.append(&mut advanced.nuke_impacts);
        }
        for id in result.expired.iter().chain(
            result
                .detonations
                .iter()
                .map(|detonation| &detonation.projectile_id),
        ) {
            self.remove(*id);
        }
        result
    }

    pub(crate) fn begin_ai_visit(&mut self, id: u64) -> Option<ProjectileAiHead> {
        let projectile = self.get_mut(id)?;
        let phase = if projectile.awaiting_anim {
            if projectile.awaited_anim.is_some() {
                ProjectileAiPhase::Waiting
            } else {
                projectile.awaiting_anim = false;
                ProjectileAiPhase::AnimEnded
            }
        } else {
            projectile.visual.advance();
            ProjectileAiPhase::Flight(projectile.position)
        };
        Some(ProjectileAiHead { id, phase })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn advance_one(
        &mut self,
        id: u64,
        binary_frame: u32,
        mut target_position: impl FnMut(u64) -> Option<ProjectileCoord>,
        terrain: Option<&ResolvedTerrainGrid>,
        shared_cell_dummy: &SharedCellDummy,
        rules_gravity: i32,
        source_is_jumpjet: bool,
        target_is_aircraft: bool,
        safety_altitude: i32,
        collides_at: impl FnMut(
            &Projectile,
            ProjectileCoord,
            ProjectileCollisionPhase,
        ) -> Option<ProjectileCollisionResponse>,
        nuke: Option<&NukeImpactContext<'_>>,
    ) -> Option<ProjectileAdvanceResult> {
        let head = self.begin_ai_visit(id)?;
        self.advance_after_head(
            head,
            binary_frame,
            |target, _query| target.object_id().and_then(&mut target_position),
            terrain,
            shared_cell_dummy,
            rules_gravity,
            source_is_jumpjet,
            target_is_aircraft,
            safety_altitude,
            false,
            collides_at,
            nuke,
        )
    }


    pub(crate) fn advance_after_head(
        &mut self,
        head: ProjectileAiHead,
        binary_frame: u32,
        mut resolve_target_position: impl FnMut(
            ProjectileTarget,
            ProjectileTargetQuery,
        ) -> Option<ProjectileCoord>,
        terrain: Option<&ResolvedTerrainGrid>,
        shared_cell_dummy: &SharedCellDummy,
        rules_gravity: i32,
        source_is_jumpjet: bool,
        target_is_aircraft: bool,
        safety_altitude: i32,
        degenerates: bool,
        mut collides_at: impl FnMut(
            &Projectile,
            ProjectileCoord,
            ProjectileCollisionPhase,
        ) -> Option<ProjectileCollisionResponse>,
        nuke: Option<&NukeImpactContext<'_>>,
    ) -> Option<ProjectileAdvanceResult> {
        let mut result = ProjectileAdvanceResult::default();

        let id = head.id;
        let projectile = self.get_mut(id)?;
        match head.phase {
            ProjectileAiPhase::Waiting => return Some(result),
            ProjectileAiPhase::AnimEnded => {
                result.detonations.push(ladder_detonation(
                    projectile,
                    false,
                    ProjectileDetonationReason::AnimEnded,
                    &mut collides_at,
                ));
                return Some(result);
            }
            ProjectileAiPhase::Flight(_) => {}
        }

        let target_position = match projectile.target {
            ProjectileTarget::Cell { rx, ry } => cell_target_coord(terrain, rx, ry),

            ProjectileTarget::None => ProjectileCoord::new(0, 0, 0),
            ProjectileTarget::DummyCell => dummy_cell_target_coord(shared_cell_dummy),

            target @ (ProjectileTarget::Entity(_) | ProjectileTarget::Terrain(_)) => {
                match resolve_target_position(
                    target,
                    if projectile.tracks_target {
                        ProjectileTargetQuery::GuidanceAim
                    } else {
                        ProjectileTargetQuery::TargetAim
                    },
                ) {
                    Some(position) => {
                        if projectile.tracks_target {
                            projectile.last_target_position = position;
                        }
                        projectile.last_target_position
                    }
                    None => match projectile.target_expiry {
                        TargetExpiryPolicy::Expire => {
                            result.expired.push(id);
                            return Some(result);
                        }

                        TargetExpiryPolicy::DetonateAtLastKnown => {
                            result.detonations.push(detonation(
                                projectile,
                                projectile.last_target_position,
                                ProjectileDetonationReason::TargetExpired,
                            ));
                            return Some(result);
                        }
                    },
                }
            }
        };

        if let Some(fuse) = projectile.fuse_frames_remaining.as_mut() {
            if *fuse == 0 {
                result.detonations.push(detonation(
                    projectile,
                    projectile.position,
                    ProjectileDetonationReason::Fuse,
                ));
                return Some(result);
            }
            *fuse -= 1;
        }

        let previous_position = projectile.position;
        let previous_velocity = projectile.velocity;

        let mut impact_flag = false;

        let mut impact_reason = ProjectileDetonationReason::Collision;

        let mut left_the_map = false;
        let mut snap_impact: Option<ProjectileCoord> = None;
        let mut near_target = false;

        let mut ordinary_motion = None;

        let mut candidate = if projectile.guidance.is_some() {
            let step = homing::step(
                projectile,
                target_position,
                binary_frame as i32,
                target_is_aircraft,
                safety_altitude,
                terrain,
                shared_cell_dummy,
            );
            impact_flag = step.impact;
            impact_reason = step.reason;
            step.candidate
        } else {
            match projectile.trajectory {
                ProjectileTrajectory::Straight => {
                    let candidate = step_toward(
                        projectile.position,
                        target_position,
                        i32::from(projectile.speed_leptons_per_frame),
                    );
                    projectile.velocity = ProjectileVelocity::new(
                        candidate.x - projectile.position.x,
                        candidate.y - projectile.position.y,
                        candidate.z - projectile.position.z,
                    );
                    candidate
                }
                ProjectileTrajectory::Ballistic => {
                    let motion = ordinary_motion_candidate(
                        projectile.position,
                        projectile.velocity,
                        rules_gravity,
                        projectile.collision.floater,
                        projectile.collision.gravity(),
                    );
                    let candidate = motion.candidate_coord();
                    ordinary_motion = Some(motion);
                    candidate
                }

                ProjectileTrajectory::Vertical {
                    detonation_altitude,
                    acceleration,
                    max_speed,
                } => {
                    projectile.velocity =
                        vertical_velocity_ramp(projectile.velocity, acceleration, max_speed);

                    projectile.speed_leptons_per_frame =
                        projectile_velocity_magnitude(projectile.velocity)
                            .clamp(0.0, f64::from(u16::MAX)) as u16;
                    let step = projectile.velocity.integer_projection();
                    let candidate = ProjectileCoord::new(
                        projectile.position.x.wrapping_add(step.x),
                        projectile.position.y.wrapping_add(step.y),
                        projectile.position.z.wrapping_add(step.z),
                    );

                    if candidate.z > detonation_altitude
                        || previous_position.z.wrapping_sub(projectile_ground_z(
                            terrain,
                            shared_cell_dummy,
                            previous_position,
                        )) < 0
                    {
                        impact_flag = true;
                    } else if let Some(surface) =
                        bridge_surface_z(terrain, shared_cell_dummy, previous_position, candidate)
                        && projectile_bridge_crossing(previous_position.z, candidate.z, surface)
                            != ProjectileBridgeCrossing::None
                    {
                        impact_flag = true;
                    }
                    candidate
                }
            }
        };

        if projectile.guidance.is_none()
            && let Some(ProjectileCollisionResponse::Ordinary {
                candidate: selected,
                velocity,
                impact,
                near_target: near,
                left_map,
            }) = collides_at(
                projectile,
                candidate,
                ProjectileCollisionPhase::Ordinary {
                    persistent_velocity: if matches!(projectile.trajectory, ProjectileTrajectory::Vertical { .. })
                    {
                        projectile.velocity
                    } else {
                        previous_velocity
                    },
                    motion: ordinary_motion.unwrap_or_else(|| {
                        ProjectileCollisionMotion::from_coordinate(candidate, projectile.velocity)
                    }),
                },
            )
        {
            candidate = selected;
            projectile.velocity = velocity;
            impact_flag |= impact;
            near_target = near;
            left_the_map = left_map;
        } else if projectile.guidance.is_none()
            && let Some(motion) = ordinary_motion
        {

            projectile.velocity = ProjectileVelocity::from_native(motion.velocity);
        }

        if left_the_map {
            result.expired.push(id);
            return Some(result);
        }

        let selected_candidate = snap_impact.unwrap_or(candidate);

        if let Some(range) = projectile.payload.ares_range.as_mut() {
            let square = |a: i32, b: i32| {
                let delta = f64::from(a.wrapping_sub(b));
                delta * delta
            };
            let distance = (square(selected_candidate.x, projectile.position.x)
                + square(selected_candidate.y, projectile.position.y)
                + square(selected_candidate.z, projectile.position.z))
            .sqrt();
            *range = range.wrapping_sub(crate::util::native_x87::X87Chop53::ftol_f64_low_masked(
                distance,
            ));
            if *range <= 0 {
                impact_flag = true;
            }
        }
        projectile.position = selected_candidate;

        if collides_at(
            projectile,
            selected_candidate,
            ProjectileCollisionPhase::AresFirestorm,
        )
        .is_some()
        {
            result.ares_firestormed = true;
            result.expired.push(id);
            return Some(result);
        }
        let collision_impact = (!impact_flag)
            .then(|| {
                collides_at(
                    projectile,
                    selected_candidate,
                    ProjectileCollisionPhase::Shared,
                )
            })
            .flatten()
            .map(|response| match response {
                ProjectileCollisionResponse::TargetZClamp(impact) => impact,
                ProjectileCollisionResponse::AresFirestorm => {
                    unreachable!("only the shared probe answers here")
                }
                ProjectileCollisionResponse::Ordinary { .. }
                | ProjectileCollisionResponse::ImpactLadder(_) => {
                    unreachable!("only the shared probe answers here")
                }
            });
        if let Some(impact) = collision_impact {
            impact_flag = true;
            impact_reason = ProjectileDetonationReason::Collision;
            snap_impact = Some(impact);
        }

        let mut impact = snap_impact.unwrap_or(candidate);
        if impact_flag {

            impact = raise_to_ground(impact, terrain, shared_cell_dummy, projectile.on_bridge);
        }

        let mut fuse_mode = 0;
        if projectile.ranged_fuse && projectile.arm_timer.expired(binary_frame as i32) {
            let distance =
                proximity_check_distance(selected_candidate, projectile.proximity_reference);
            let (mode, next_distance) =
                ranged_fuse_distance_step(distance, projectile.last_distance_half);
            projectile.last_distance_half = next_distance;
            fuse_mode = mode;
        }

        fuse_mode = projectile_fuse_mode(fuse_mode, source_is_jumpjet);

        if !projectile_impact_admitted(impact_flag, fuse_mode, projectile.collision.dropping) {

            if degenerates && projectile.payload.base_damage > 5 {
                projectile.payload.base_damage -= 1;
            }
            projectile.position = candidate;
            projectile.previous_cell = ((candidate.x / 256) as i16, (candidate.y / 256) as i16);
            return Some(result);
        }

        {

            if (fuse_mode == 1 || near_target)
                && !projectile.collision.airburst
                && !projectile.collision.inaccurate
            {

                let aim = match projectile.target {
                    target @ (ProjectileTarget::Entity(_) | ProjectileTarget::Terrain(_)) => {
                        resolve_target_position(target, ProjectileTargetQuery::TargetAim)
                    }
                    ProjectileTarget::Cell { rx, ry } => Some(cell_target_coord(terrain, rx, ry)),
                    ProjectileTarget::DummyCell => Some(dummy_cell_target_coord(shared_cell_dummy)),
                    ProjectileTarget::None => None,
                };
                let snap = aim.is_some_and(|aim| {
                    projectile_final_snap_admitted(
                        selected_candidate,
                        aim,
                        projectile.velocity,
                        fuse_mode,
                        near_target,
                    )
                });
                let location = match projectile.target {
                    _ if !snap => None,
                    target @ (ProjectileTarget::Entity(_) | ProjectileTarget::Terrain(_)) => {
                        resolve_target_position(target, ProjectileTargetQuery::GetCoords)
                    }
                    ProjectileTarget::Cell { rx, ry } => Some(cell_ground_coord(terrain, rx, ry)),
                    ProjectileTarget::DummyCell => Some(dummy_cell_ground_coord(shared_cell_dummy)),
                    ProjectileTarget::None => None,
                };
                if let Some(location) = location {
                    impact = location;
                }
            }
        }
        let reason = if impact_flag {
            impact_reason
        } else {
            ProjectileDetonationReason::Fuse
        };
        projectile.position = impact;
        if let Some(nuke) = nuke
            && let Some(nuke_impact) =
                projectile.nuke_impact(nuke, terrain, shared_cell_dummy, candidate)
        {
            result.nuke_impacts.push(nuke_impact);
            if nuke_impact.waits {
                return Some(result);
            }
        }

        result.detonations.push(ladder_detonation(
            projectile,
            impact_flag,
            reason,
            &mut collides_at,
        ));
        Some(result)
    }
}

fn projectile_impact_admitted(impact: bool, detector_mode: i32, dropping: bool) -> bool {
    impact || (!dropping && detector_mode != 0)
}

pub fn ranged_fuse_distance_step(distance_fistp: i32, last_distance: i32) -> (i32, i32) {
    let distance_half = (distance_fistp - (distance_fistp >> 31)) >> 1;
    if distance_half < 0x20 {
        (1, last_distance)
    } else if distance_half < 0x100 && distance_half > last_distance {
        (2, last_distance)
    } else {
        (0, distance_half)
    }
}

pub(crate) fn coord_distance(a: ProjectileCoord, b: ProjectileCoord) -> i32 {
    native_vector_magnitude([
        a.x.wrapping_sub(b.x),
        a.z.wrapping_sub(b.z),
        a.y.wrapping_sub(b.y),
    ]) as i32
}

fn proximity_initial_distance(a: ProjectileCoord, b: ProjectileCoord) -> i32 {
    crate::util::native_x87::distance_3d_leptons([a.x, a.z, a.y], [b.x, b.z, b.y])
}

fn proximity_check_distance(a: ProjectileCoord, b: ProjectileCoord) -> i32 {
    crate::util::native_x87::distance_3d_leptons([a.x, a.y, a.z], [b.x, b.y, b.z])
}

pub(crate) fn projectile_ground_z(
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    coord: ProjectileCoord,
) -> i32 {
    let ground = if let Some(terrain) = terrain {
        crate::sim::movement::ground_pose::query_ground_height(
            &crate::map::resolved_terrain::NativeCellQuery::canonical(terrain),
            crate::sim::components::DriveCoord {
                x: coord.x,
                y: coord.y,
                z: coord.z,
            },
        )
    } else {
        shared_cell_dummy.stamp_coord(coord.x / 256, coord.y / 256);
        let snapshot = shared_cell_dummy.snapshot();
        crate::util::lepton::ground_height_leptons(
            snapshot.level as u8,
            snapshot.slope_type,
            coord.x,
            coord.y,
        )
        .map_err(|error| format!("{error:?}"))
    };
    ground.expect("projectile ground probe requires a supported CellClass slope")
}

pub(crate) fn projectile_surface_z(
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    coord: ProjectileCoord,
    on_bridge: bool,
) -> i32 {
    if on_bridge && let Some(terrain) = terrain {
        return crate::sim::movement::ground_pose::query_surface_z(
            &crate::map::resolved_terrain::NativeCellQuery::canonical(terrain),
            crate::sim::components::DriveCoord {
                x: coord.x,
                y: coord.y,
                z: coord.z,
            },
            true,
        )
        .expect("projectile surface probe requires a supported CellClass slope");
    }
    crate::sim::movement::ground_pose::z_at_height(
        projectile_ground_z(terrain, shared_cell_dummy, coord),
        0,
        on_bridge,
    )
}

pub(crate) fn bullet_unlimbo_coord(
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    mut origin: ProjectileCoord,
) -> ProjectileCoord {
    let floor = projectile_ground_z(terrain, shared_cell_dummy, origin);
    if origin.z <= floor {
        origin.z = floor.wrapping_add(1);
    }
    origin
}

fn homing_impact_admission(
    distance: i32,
    velocity: ProjectileVelocity,
    old_height: i32,
    airburst: bool,
    nonzero_target: bool,
) -> (bool, bool) {
    let half_speed = projectile_velocity_magnitude(velocity) * 0.5;
    let impact = f64::from(distance) <= half_speed || old_height <= 0;
    (
        impact,
        impact && old_height > 0 && !airburst && nonzero_target,
    )
}

fn projectile_fuse_mode(detector_mode: i32, source_is_jumpjet: bool) -> i32 {
    if source_is_jumpjet && detector_mode == 2 {
        1
    } else {
        detector_mode
    }
}

pub(crate) fn projectile_final_snap_admitted(
    candidate: ProjectileCoord,
    target_aim: ProjectileCoord,
    velocity: ProjectileVelocity,
    fuse_mode: i32,
    near_target: bool,
) -> bool {
    let midpoint = target_aim.z.wrapping_add(candidate.z) / 2;
    let distance = coord_distance(
        ProjectileCoord::new(candidate.x, candidate.y, midpoint),
        target_aim,
    );
    let distance = if near_target { distance / 3 } else { distance };
    fuse_mode == 1
        || f64::from(distance) <= (projectile_velocity_magnitude(velocity) * 2.0).max(128.0)
}

pub fn projectile_gravity(
    rules_gravity: i32,
    type_gravity: Option<crate::util::native_x87::NativeF64Bits>,
    floater: bool,
) -> crate::util::native_x87::NativeF64Bits {
    use crate::util::native_x87::{NativeF64Bits, X87Chop53};
    let gravity = match type_gravity {
        Some(bits) => {
            X87Chop53::load_f64(bits).expect("the Phobos Gravity= reader drops a non-finite value")
        }
        None => X87Chop53::load_i32(rules_gravity),
    };
    let gravity = if floater {
        X87Chop53::mul(gravity, X87Chop53::load_f64(NativeF64Bits::HALF).unwrap())
    } else {
        gravity
    };
    X87Chop53::store_f64(gravity).expect("finite projectile gravity")
}

fn ordinary_motion_candidate(
    position: ProjectileCoord,
    velocity: ProjectileVelocity,
    rules_gravity: i32,
    floater: bool,
    type_gravity: Option<crate::util::native_x87::NativeF64Bits>,
) -> ProjectileCollisionMotion {
    use crate::util::native_x87::X87Chop53;
    let mut motion = ProjectileCollisionMotion::from_coordinate(position, velocity);

    let type_gravity = type_gravity.filter(|_| !floater);
    let gravity = projectile_gravity(rules_gravity, type_gravity, floater);
    motion.velocity[2] = X87Chop53::store_f64(X87Chop53::sub(
        X87Chop53::load_f64(motion.velocity[2]).expect("finite velocity"),
        X87Chop53::load_f64(gravity).expect("finite gravity"),
    ))
    .expect("finite gravity-adjusted velocity");
    for (position, velocity) in motion.candidate.iter_mut().zip(motion.velocity) {
        *position = X87Chop53::store_f64(X87Chop53::add(
            X87Chop53::load_f64(*position).expect("finite position"),
            X87Chop53::load_f64(velocity).expect("finite velocity"),
        ))
        .expect("finite ordinary candidate");
    }
    motion
}

fn vertical_velocity_ramp(
    velocity: ProjectileVelocity,
    acceleration: i32,
    max_speed: i32,
) -> ProjectileVelocity {
    use crate::util::native_x87::{NativeF64Bits, X87Chop53};
    let speed = X87Chop53::ftol_i64(
        X87Chop53::load_f64(NativeF64Bits::from_bits(
            projectile_velocity_magnitude(velocity).to_bits(),
        ))
        .unwrap(),
    )
    .expect("finite native Vertical speed conversion") as i32;
    if speed >= max_speed {
        return velocity;
    }
    let next_speed = speed.wrapping_add(acceleration);
    let mut components = velocity.native();
    if components
        .iter()
        .all(|component| component.bits() & 0x7fff_ffff_ffff_ffff == 0)
    {
        components[0] = NativeF64Bits::from_bits(100.0f64.to_bits());
    }
    let denominator =
        projectile_velocity_magnitude_double([components[2], components[1], components[0]]);
    let scale = X87Chop53::div(
        X87Chop53::load_i32(next_speed),
        X87Chop53::load_f64(NativeF64Bits::from_bits(denominator.to_bits())).unwrap(),
    )
    .expect("nonzero native Vertical denominator");
    ProjectileVelocity::from_native(components.map(|component| {
        X87Chop53::store_f64(X87Chop53::mul(
            scale,
            X87Chop53::load_f64(component).expect("finite Vertical velocity"),
        ))
        .expect("finite ramped Vertical velocity")
    }))
}

pub(crate) fn projectile_velocity_magnitude(velocity: ProjectileVelocity) -> f64 {
    projectile_velocity_magnitude_double(velocity.native())
}

fn native_vector_magnitude(ordered_components: [i32; 3]) -> f64 {
    use crate::util::native_x87::NativeF64Bits;
    projectile_velocity_magnitude_double(
        ordered_components.map(|value| NativeF64Bits::from_bits(f64::from(value).to_bits())),
    )
}

pub(crate) fn projectile_velocity_magnitude_double(
    components: [crate::util::native_x87::NativeF64Bits; 3],
) -> f64 {
    use crate::util::native_x87::{X87Chop53, sqrt_approx_f32};
    let terms = components.map(|component| {
        let value = X87Chop53::load_f64(component).expect("finite velocity");
        X87Chop53::mul(value, value)
    });
    let squared = X87Chop53::add(X87Chop53::add(terms[0], terms[1]), terms[2]);
    let bits = sqrt_approx_f32(squared).expect("finite represented projectile vector");
    f64::from(f32::from_bits(bits.bits()))
}

pub(crate) fn projectile_cell_at<'a>(
    terrain: Option<&'a ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    coord: ProjectileCoord,
) -> crate::sim::cell_rect::CellRef<'a> {
    use crate::sim::cell_rect::{CellRef, get_cellclass_fallback_leptons};
    if terrain.is_some() {
        get_cellclass_fallback_leptons(terrain, coord.x, coord.y)
    } else {
        shared_cell_dummy.stamp_coord(coord.x / 256, coord.y / 256);
        CellRef::Dummy {
            cell: shared_cell_dummy.clone(),
        }
    }
}

pub(crate) fn is_structural_bridge_cell(cell: &crate::sim::cell_rect::CellRef<'_>) -> bool {
    cell.bridge_flags_0x1180() & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL != 0
}

fn bridge_surface_z(
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    previous: ProjectileCoord,
    candidate: ProjectileCoord,
) -> Option<i32> {
    let floor = projectile_ground_z(terrain, shared_cell_dummy, candidate);
    let cell = projectile_cell_at(terrain, shared_cell_dummy, candidate);
    let bridge = if is_structural_bridge_cell(&cell) {
        cell
    } else {
        let previous = projectile_cell_at(terrain, shared_cell_dummy, previous);
        if !is_structural_bridge_cell(&previous) {
            return None;
        }
        previous
    };
    Some(
        fixed_deck_z_for_cell_ref(terrain, &bridge)
            .unwrap_or_else(|| crate::sim::movement::ground_pose::z_at_height(floor, 0, true)),
    )
}

pub fn projectile_shp_frame(
    projectile: &Projectile,
    projectile_type: &crate::rules::projectile_type::ProjectileType,
    frame: u32,
    ares: bool,
) -> u16 {
    let velocity = projectile.velocity;
    if projectile.visual.anim_low != 0 || projectile.visual.anim_high != 0 {
        return u16::from(projectile.visual.runtime_frame);
    }

    if projectile_type.rotates {
        return 0;
    }
    use crate::util::direction_tables::DRAGON_FRAME_TABLE;
    use crate::util::direction_tables::{facing16_from_angle, step32_from_facing16};
    use crate::util::native_x87::X87Chop53 as X;
    use native_math::{atan, d};

    let angle = atan(X::neg(d(velocity.y)), d(velocity.x));
    let facing = if ares {

        const ARES_FACING_SCALE: crate::util::native_x87::NativeF64Bits =
            crate::util::native_x87::NativeF64Bits::from_bits(0x40c4_5f1c_0e99_5ab9);
        let scaled = X::mul(
            angle,
            X::load_f64(ARES_FACING_SCALE).expect("finite Ares facing scale"),
        );
        let word = 0x3fff_i32.wrapping_sub(X::ftol_i32_low_masked(scaled)) as u16;
        let bucket = ((usize::from(word >> 10) + 1) >> 1) & 0x1f;
        projectile_type.bullet_type_ext.rotating_frame(
            DRAGON_FRAME_TABLE[bucket],
            frame as i32,
            projectile_type.anim_rate,
        )
    } else {

        DRAGON_FRAME_TABLE[usize::from(step32_from_facing16(facing16_from_angle(angle)))]
    };
    facing as u16
}

fn step_toward(from: ProjectileCoord, target: ProjectileCoord, speed: i32) -> ProjectileCoord {
    if speed <= 0 || from == target {
        return from;
    }
    let dx = target.x - from.x;
    let dy = target.y - from.y;
    let dz = target.z - from.z;
    let max_delta = dx.abs().max(dy.abs()).max(dz.abs());
    if max_delta <= speed {
        return target;
    }
    ProjectileCoord::new(
        from.x + ((i64::from(dx) * i64::from(speed)) / i64::from(max_delta)) as i32,
        from.y + ((i64::from(dy) * i64::from(speed)) / i64::from(max_delta)) as i32,
        from.z + ((i64::from(dz) * i64::from(speed)) / i64::from(max_delta)) as i32,
    )
}

fn raise_to_ground(
    mut location: ProjectileCoord,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    on_bridge: bool,
) -> ProjectileCoord {
    let surface = projectile_surface_z(terrain, shared_cell_dummy, location, on_bridge);
    if location.z.wrapping_sub(surface) < 0 {
        location.z = projectile_surface_z(terrain, shared_cell_dummy, location, on_bridge);
    }
    location
}

fn ladder_detonation(
    projectile: &Projectile,
    impact_flag: bool,
    reason: ProjectileDetonationReason,
    collides_at: &mut impl FnMut(
        &Projectile,
        ProjectileCoord,
        ProjectileCollisionPhase,
    ) -> Option<ProjectileCollisionResponse>,
) -> ProjectileDetonation {
    let world = match collides_at(
        projectile,
        projectile.position,
        ProjectileCollisionPhase::ImpactLadder,
    ) {
        Some(ProjectileCollisionResponse::ImpactLadder(world)) => world,
        _ => ImpactLadderWorld::default(),
    };
    let resolved = resolve_impact_coord(&projectile.impact_ladder_bullet(impact_flag), &world);
    detonation(projectile, resolved, reason)
}

fn detonation(
    projectile: &Projectile,
    impact: ProjectileCoord,
    reason: ProjectileDetonationReason,
) -> ProjectileDetonation {
    ProjectileDetonation {
        projectile_id: projectile.id,
        source_id: projectile.source_id,
        target: projectile.target,
        impact,
        payload: projectile.payload,
        reason,
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    #[cfg(feature = "phobos")]
    #[test]
    fn phobos_type_gravity_drives_flight_except_for_a_floater() {
        use crate::util::native_x87::NativeF64Bits;
        let type_gravity = Some(NativeF64Bits::from_bits(12.0f64.to_bits()));
        let fall = |floater| {
            let velocity = ProjectileVelocity::from_native([NativeF64Bits::from_bits(0); 3]);
            let motion = ordinary_motion_candidate(
                ProjectileCoord::new(0, 0, 0),
                velocity,
                6,
                floater,
                type_gravity,
            );
            f64::from_bits(motion.velocity[2].bits())
        };
        assert_eq!(fall(false), -12.0);
        assert_eq!(fall(true), -3.0);
    }

    fn flat_32_by_32() -> ResolvedTerrainGrid {
        ResolvedTerrainGrid::from_cells(
            32,
            32,
            (0..32)
                .flat_map(|y| {
                    (0..32).map(move |x| crate::map::resolved_terrain::test_flat_cell(x, y))
                })
                .collect(),
        )
    }

    #[test]
    fn an_off_map_cell_is_the_shared_fallback_cellclass() {
        let terrain = flat_32_by_32();
        let dummy = terrain.shared_cell_dummy();
        dummy.set_level_slope(2, 0);
        dummy.test_set_retained_bridge_flags(crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL);
        let level_z = crate::util::lepton::ground_height_leptons(2, 0, 0, 0).unwrap();
        assert_ne!(level_z, 0);

        assert_eq!(
            cell_ground_coord(Some(&terrain), 40, 41),
            ProjectileCoord::new(40 * 256 + 128, 41 * 256 + 128, level_z)
        );
        assert_eq!(dummy.snapshot().coord, (40, 41));
        assert_eq!(cell_target_coord(Some(&terrain), 40, 41).z, level_z + 416);
        assert_eq!(
            ProjectileTarget::looked_up_cell(Some(&terrain), 40, 41),
            ProjectileTarget::DummyCell
        );
        assert_eq!(
            ProjectileTarget::looked_up_cell(Some(&terrain), 3, 4),
            ProjectileTarget::Cell { rx: 3, ry: 4 }
        );

        assert_eq!(cell_ground_coord(Some(&terrain), 3, 4).z, 0);
        assert_eq!(dummy.snapshot().coord, (40, 41));
    }

    pub(super) fn spawn(target: ProjectileTarget) -> ProjectileSpawn {
        ProjectileSpawn {
            native_unique_id: 0,
            line_trail: None,
            flat: false,
            source_id: 7,
            origin: ProjectileCoord::new(0, 0, 0),
            target,
            initial_target_position: match target {
                ProjectileTarget::Entity(_) | ProjectileTarget::Terrain(_) => {
                    ProjectileCoord::new(128, 0, 0)
                }
                ProjectileTarget::Cell { rx, ry } => cell_target_coord(None, rx, ry),
                ProjectileTarget::None => ProjectileCoord::new(0, 0, 0),
                ProjectileTarget::DummyCell => ProjectileCoord::new(0, 0, 0),
            },
            payload: ProjectilePayload::new(40, InternedId::from_index(3), None, false)
                .with_installed_weapon(Some(InternedId::from_index(4))),
            speed_leptons_per_frame: 64,
            velocity: ProjectileVelocity::new(64, 0, 0),
            trajectory: ProjectileTrajectory::Straight,
            guidance: None,
            visual: ProjectileVisualState::new(0, 0, 0),
            arm_frames: 0,
            fuse_frames: None,
            ranged_fuse: false,
            tracks_target: true,
            target_expiry: TargetExpiryPolicy::DetonateAtLastKnown,
            collision: ProjectileCollisionPolicy::NONE,
        }
    }

    #[test]
    fn ares_a_ranged_bullet_impacts_when_its_projectile_range_runs_out() {
        let mut store = ProjectileStore::new();
        let mut shot = spawn(ProjectileTarget::Cell { rx: 20, ry: 0 });
        shot.payload = shot.payload.with_ares_range(Some(100));
        store.spawn(1, shot);
        let advance = |store: &mut ProjectileStore, frame| {
            store.advance(
                frame,
                &BTreeMap::new(),
                None,
                &SharedCellDummy::fresh(),
                |_, _| None,
            )
        };
        assert!(advance(&mut store, 0).detonations.is_empty(), "64 spent");
        let result = advance(&mut store, 1);
        assert_eq!(result.detonations.len(), 1, "128 spent of 100");
        assert!(result.detonations[0].impact.x < 256);
    }

    #[test]
    fn degenerates_obeys_collision_and_dropping_fuse_admission() {

        for (dropping, collision, continues) in [
            (false, false, false),
            (true, false, true),
            (true, true, false),
        ] {
            let mut store = ProjectileStore::new();
            let mut shot = spawn(ProjectileTarget::Entity(99));
            shot.origin = ProjectileCoord::new(0, 0, 100);
            shot.speed_leptons_per_frame = 128;
            shot.payload.base_damage = 6;
            shot.ranged_fuse = true;
            shot.collision.dropping = dropping;
            let id = store.spawn(1, shot);
            let head = store.begin_ai_visit(id).unwrap();
            let result = store
                .advance_after_head(
                    head,
                    1,
                    |_, _| Some(ProjectileCoord::new(128, 0, 0)),
                    None,
                    &SharedCellDummy::fresh(),
                    6,
                    false,
                    false,
                    0,
                    true,
                    |_, candidate, phase| {
                        (collision && matches!(phase, ProjectileCollisionPhase::Shared))
                            .then_some(ProjectileCollisionResponse::TargetZClamp(candidate))
                    },
                    None,
                )
                .unwrap();
            assert_eq!(result.detonations.is_empty(), continues);
            assert_eq!(
                store.get(id).unwrap().payload.base_damage,
                if continues { 5 } else { 6 }
            );
            if let Some(impact) = result.detonations.first() {
                assert_eq!(impact.payload.base_damage, 6);
            }
        }
    }

    #[test]
    fn an_on_bridge_impact_below_the_deck_is_raised_to_the_deck() {
        let mut store = ProjectileStore::new();
        let mut shot = spawn(ProjectileTarget::Cell { rx: 4, ry: 0 });
        shot.origin = ProjectileCoord::new(0, 0, 100);
        let id = store.spawn(1, shot);
        store.projectiles.get_mut(&id).unwrap().on_bridge = true;
        let result = store.advance(
            0,
            &BTreeMap::new(),
            None,
            &SharedCellDummy::fresh(),
            |_, coord| Some(ProjectileCollisionResponse::TargetZClamp(coord)),
        );
        assert_eq!(result.detonations.len(), 1);
        assert_eq!(
            result.detonations[0].impact.z,
            crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS
        );
    }

    #[test]
    fn gsi_04_01_dummy_target_reads_live_coord_level_and_slope() {
        let dummy = SharedCellDummy::fresh();
        dummy.set_level_slope(-1, 0);
        dummy.stamp_coord(0, 0);
        let flat = dummy_cell_target_coord(&dummy);
        assert_eq!(
            flat,
            ProjectileCoord::new(128, 128, -103),
            "CellClass::GetGroundHeight uses the verified 104-lepton domain"
        );

        dummy.set_level_slope(-1, 1);
        dummy.stamp_coord(4, 5);
        let target = dummy_cell_target_coord(&dummy);
        assert_eq!((target.x, target.y), (4 * 256 + 128, 5 * 256 + 128));
        assert_eq!(
            target.z,
            crate::util::lepton::ground_height_leptons(0xff, 1, target.x, target.y).unwrap()
        );
        assert_ne!(
            target.z, flat.z,
            "the live slope byte participates in dummy floor resolution"
        );

        dummy.stamp_coord(-2, 7);
        let moved = dummy_cell_target_coord(&dummy);
        assert_eq!((moved.x, moved.y), (-2 * 256 + 128, 7 * 256 + 128));
        assert_eq!(
            moved.z,
            crate::util::lepton::ground_height_leptons(0xff, 1, moved.x, moved.y).unwrap(),
            "coord stamps preserve and reuse the level/slope bytes"
        );
    }

    #[test]
    fn gsi_04_01_dummy_target_adds_native_high_bridge_height() {
        let dummy = SharedCellDummy::fresh();
        dummy.set_level_slope(2, 0);
        dummy.stamp_coord(4, 5);
        let ground = dummy_cell_target_coord(&dummy);

        dummy.apply_bridge_flag_slot(crate::map::bridge_facts::BridgeStampSlot::Anchor, true);
        let bridge = dummy_cell_target_coord(&dummy);

        assert_eq!(bridge.x, ground.x);
        assert_eq!(bridge.y, ground.y);
        assert_eq!(
            bridge.z - ground.z,
            crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS
        );
    }

    #[test]
    fn target_expiry_detonates_at_last_known_position() {
        let mut store = ProjectileStore::new();
        let id = store.spawn(1, spawn(ProjectileTarget::Entity(42)));
        let targets = BTreeMap::from([(42, ProjectileCoord::new(128, 0, 0))]);
        store.advance(0, &targets, None, &SharedCellDummy::fresh(), |_, _| None);

        let result = store.advance(
            0,
            &BTreeMap::new(),
            None,
            &SharedCellDummy::fresh(),
            |_, _| None,
        );

        assert_eq!(result.detonations.len(), 1);
        assert_eq!(result.detonations[0].projectile_id, id);
        assert_eq!(
            result.detonations[0].impact,
            ProjectileCoord::new(128, 0, 0)
        );
        assert_eq!(
            result.detonations[0].reason,
            ProjectileDetonationReason::TargetExpired
        );
    }

    #[test]
    fn fuse_and_collision_are_deferred_detonations() {
        let mut store = ProjectileStore::new();
        let mut fused = spawn(ProjectileTarget::Cell { rx: 1, ry: 0 });
        fused.fuse_frames = Some(0);
        let fuse_id = store.spawn(1, fused);
        let collision_id = store.spawn(2, spawn(ProjectileTarget::Cell { rx: 1, ry: 0 }));

        let result = store.advance(
            0,
            &BTreeMap::new(),
            None,
            &SharedCellDummy::fresh(),
            |projectile, coord| {
                (projectile.id == collision_id)
                    .then_some(ProjectileCollisionResponse::TargetZClamp(coord))
            },
        );

        assert_eq!(result.detonations.len(), 2);
        assert_eq!(result.detonations[0].projectile_id, fuse_id);
        assert_eq!(
            result.detonations[0].reason,
            ProjectileDetonationReason::Fuse
        );
        assert_eq!(result.detonations[1].projectile_id, collision_id);
        assert_eq!(
            result.detonations[1].reason,
            ProjectileDetonationReason::Collision
        );
    }

    #[test]
    fn simulation_hash_and_save_preserve_pending_projectile() {
        let mut empty = crate::sim::world::Simulation::new();
        let mut sim = crate::sim::world::Simulation::new();
        let stable_id = sim.substrate.allocate_stable_id();
        sim.admit_projectile(stable_id, spawn(ProjectileTarget::Cell { rx: 1, ry: 0 }));

        *empty.scenario_rng = crate::sim::rng::SimRng::new(0);
        *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
        let expected_hash = sim.state_hash();

        assert_ne!(empty.state_hash(), expected_hash);
        let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "projectile", 0);
        let restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .expect("projectile snapshot should load")
            .sim;

        assert_eq!(restored.state_hash(), expected_hash);
        assert_eq!(restored.projectiles.len(), 1);
    }

    #[test]
    fn shp_facing_and_animation_match_yr_vectors() {
        let mut store = ProjectileStore::new();
        let id = store.spawn(1, spawn(ProjectileTarget::Cell { rx: 0, ry: 0 }));
        let ini = crate::rules::ini_parser::IniFile::from_str("[P]\nImage=P\nRotates=yes\n");
        let kind = crate::rules::projectile_type::ProjectileType::from_ini_section(
            "P",
            ini.section("P").unwrap(),
            ini.section("P"),
        );
        assert_eq!(
            projectile_shp_frame(store.get(id).unwrap(), &kind, 0, false),
            20
        );

        let projectile = store.projectiles.get_mut(&id).unwrap();
        projectile.visual = ProjectileVisualState {
            anim_low: 2,
            anim_high: 4,
            anim_rate: 3,
            runtime_frame: 4,
            runtime_countdown: 1,
        };
        projectile.visual.advance();
        assert_eq!(projectile.visual.runtime_frame, 2);
        assert_eq!(projectile.visual.runtime_countdown, 3);
    }

    #[test]
    fn ares_anim_length_steps_each_facing_through_its_frames() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let mut store = ProjectileStore::new();
        let id = store.spawn(1, spawn(ProjectileTarget::Cell { rx: 0, ry: 0 }));
        let ini = crate::rules::ini_parser::IniFile::from_str(
            "[P]\nImage=P\nRotates=yes\nAnimRate=2\nAnimLength=3\n",
        );
        let kind = crate::rules::projectile_type::ProjectileType::from_ini_section(
            "P",
            ini.section("P").unwrap(),
            ini.section("P"),
        );
        let frame = |counter| projectile_shp_frame(store.get(id).unwrap(), &kind, counter, true);
        assert_eq!([frame(0), frame(3), frame(5), frame(6)], [60, 61, 62, 60]);
    }

    #[test]
    fn ranged_fuse_thresholds_match_executable_spec() {
        assert_eq!(ranged_fuse_distance_step(63, 999), (1, 999));
        assert_eq!(ranged_fuse_distance_step(64, 999), (0, 32));
        assert_eq!(ranged_fuse_distance_step(80, 10), (2, 10));
        assert_eq!(ranged_fuse_distance_step(80, 50), (0, 40));
    }

    #[test]
    fn closed_collision_predicate_vectors_match_yr() {
        assert_eq!(
            projectile_bridge_crossing(99, 100, 100),
            ProjectileBridgeCrossing::Up
        );
        assert_eq!(
            projectile_bridge_crossing(100, 99, 100),
            ProjectileBridgeCrossing::Down
        );
        assert_eq!(
            projectile_bridge_crossing(100, 100, 100),
            ProjectileBridgeCrossing::None
        );
    }

    #[test]
    fn shrapnel_and_special_priority_match_closed_vectors() {
        assert_eq!(projectile_shrapnel_count(-8, true, 3), Some(5));
        assert_eq!(projectile_shrapnel_count(-8, true, 8), None);
        assert_eq!(projectile_shrapnel_count(-8, false, 99), Some(3));
        assert_eq!(projectile_shrapnel_count(0, true, 99), Some(0));
        assert_eq!(
            projectile_special_detonation_action(
                SpecialDetonationFlags {
                    mind_control: true,
                    nuke_maker: true,
                    ..SpecialDetonationFlags::default()
                },
                SpecialDetonationTarget::default()
            ),
            SpecialDetonationAction::MindControl
        );
    }

    #[test]
    fn direct_rocker_is_the_only_conditional_arm() {
        let rocker = SpecialDetonationFlags {
            direct_rocker: true,
            ..SpecialDetonationFlags::default()
        };
        assert_eq!(
            projectile_special_detonation_action(rocker, SpecialDetonationTarget { is_unit: true }),
            SpecialDetonationAction::DirectRocker
        );
        assert_eq!(
            projectile_special_detonation_action(
                rocker,
                SpecialDetonationTarget { is_unit: false }
            ),
            SpecialDetonationAction::OrdinaryDamage
        );

        assert_eq!(
            projectile_special_detonation_action(
                SpecialDetonationFlags {
                    direct_rocker: true,
                    bomb_disarm: true,
                    ..SpecialDetonationFlags::default()
                },
                SpecialDetonationTarget { is_unit: false }
            ),
            SpecialDetonationAction::BombDisarm
        );

        for is_unit in [false, true] {
            assert_eq!(
                projectile_special_detonation_action(
                    SpecialDetonationFlags {
                        airstrike: true,
                        ..SpecialDetonationFlags::default()
                    },
                    SpecialDetonationTarget { is_unit }
                ),
                SpecialDetonationAction::Airstrike
            );
        }
    }

    #[test]
    fn cluster_and_random_shrapnel_consume_native_draw_counts() {
        let mut cluster_rng = SimRng::new(0x46_8d80);
        let mut cluster_reference = cluster_rng.clone();
        let _ = cluster_reference.next_range_u32_inclusive(256, 512);
        let _ = cluster_reference.next_u32();
        let coordinate = projectile_next_cluster_coord(
            crate::map::cell_index::CellGrid::Retail,
            ProjectileCoord::new(20 * 256 + 128, 20 * 256 + 128, 77),
            &mut cluster_rng,
        );
        assert_eq!(
            cluster_rng.logical_state(),
            cluster_reference.logical_state()
        );
        assert_eq!(coordinate.z, 77);

        let mut shrapnel_rng = SimRng::new(0x46_a310);
        let mut shrapnel_reference = shrapnel_rng.clone();
        let expected_x = shrapnel_reference.next_range_u32_inclusive(0, 4) as i32 - 2;
        let expected_y = shrapnel_reference.next_range_u32_inclusive(0, 4) as i32 - 2;
        assert_eq!(
            projectile_random_shrapnel_cell(10, 20, &mut shrapnel_rng),
            (10 + expected_x, 20 + expected_y)
        );
        assert_eq!(
            shrapnel_rng.logical_state(),
            shrapnel_reference.logical_state()
        );
    }

    fn guided_spawn(max_speed: i32, acceleration: i32) -> ProjectileSpawn {
        let mut spawn = spawn(ProjectileTarget::Entity(42));
        spawn.origin.z = 1;
        spawn.speed_leptons_per_frame = 1;
        spawn.velocity = ProjectileVelocity::new(1, 0, 0);
        spawn.guidance = Some(ProjectileGuidance {
            rot: 4,
            missile_rot_var: crate::util::native_x87::NativeF64Bits::from_bits(0),
            course_lock_duration: 0,
            course_frames: 0,
            course_locked: true,
            very_high: false,
            max_speed,
            acceleration,
            closing_frames: 0,
            closing_accumulator_bits: 0,
        });
        spawn
    }

    #[test]
    fn gsi_08_07_unarmed_collision_detonates_instead_of_vanishing() {
        let mut store = ProjectileStore::new();
        let mut unarmed = spawn(ProjectileTarget::Cell { rx: 4, ry: 0 });
        unarmed.arm_frames = 5;
        let id = store.spawn(1, unarmed);

        let result = store.advance(
            0,
            &BTreeMap::new(),
            None,
            &SharedCellDummy::fresh(),
            |_, coord| Some(ProjectileCollisionResponse::TargetZClamp(coord)),
        );

        assert!(result.expired.is_empty(), "an unarmed hit is not a vanish");
        assert_eq!(result.detonations.len(), 1);
        assert_eq!(result.detonations[0].projectile_id, id);
        assert_eq!(
            result.detonations[0].reason,
            ProjectileDetonationReason::Collision
        );
    }

    #[test]
    fn gsi_08_07_proximity_fuse_measures_the_frozen_launch_reference() {
        let targets = BTreeMap::from([(42, ProjectileCoord::new(10_000, 0, 0))]);

        let mut frozen_near = ProjectileStore::new();
        let mut spawn_near = guided_spawn(1, 3);
        spawn_near.ranged_fuse = true;
        frozen_near.spawn(1, spawn_near);
        frozen_near.get_mut(1).unwrap().proximity_reference = ProjectileCoord::new(1, 0, 0);
        let near = frozen_near.advance(0, &targets, None, &SharedCellDummy::fresh(), |_, _| None);
        assert_eq!(near.detonations.len(), 1, "the frozen reference is reached");
        assert_eq!(near.detonations[0].reason, ProjectileDetonationReason::Fuse);

        let mut frozen_far = ProjectileStore::new();
        let mut spawn_far = guided_spawn(1, 3);
        spawn_far.ranged_fuse = true;
        frozen_far.spawn(1, spawn_far);
        frozen_far.get_mut(1).unwrap().proximity_reference = ProjectileCoord::new(10_000, 0, 0);
        let far = frozen_far.advance(0, &targets, None, &SharedCellDummy::fresh(), |_, _| None);
        assert!(
            far.detonations.is_empty(),
            "a distant frozen reference keeps the shot flying even though the \
             bullet is one lepton from where it started"
        );
    }

    #[test]
    fn gsi_08_07_launch_scatter_consumes_two_draws_and_offsets_the_delta() {
        let mut rng = SimRng::new(0x6f_e7fe);
        let mut reference = rng.clone();
        let _ = reference.next_range_u32_inclusive(128, 256);
        let _ = reference.next_range_u32_inclusive(0, 0x7fff_fffe);

        let scattered = launch::fireat_launch_scatter(
            ProjectileCoord::new(1024, 0, 77),
            launch::fireat_scatter_bounds(false, 256),
            1280,
            false,
            &mut rng,
        );
        assert_eq!(rng.logical_state(), reference.logical_state());
        assert_eq!(scattered.z, 77, "z is carried through unchanged");
        let offset_x = scattered.x - 1024;
        let offset_y = scattered.y;
        let magnitude = ((offset_x * offset_x + offset_y * offset_y) as f64).sqrt();
        assert!(
            (128.0..=257.0).contains(&magnitude),
            "the plain arm draws its magnitude in [BallisticScatter/2, BallisticScatter], got {magnitude}"
        );

        let mut flak_rng = SimRng::new(0x6f_e6ad);
        let mut flak_reference = flak_rng.clone();
        let _ = flak_reference.next_range_u32_inclusive(0, 256);
        let _ = flak_reference.next_range_u32_inclusive(0, 0x7fff_fffe);
        let flak = launch::fireat_launch_scatter(
            ProjectileCoord::new(1280, 0, 0),
            launch::fireat_scatter_bounds(true, 256),
            1280,
            true,
            &mut flak_rng,
        );
        assert_eq!(flak_rng.logical_state(), flak_reference.logical_state());
        let flak_magnitude = (((flak.x - 1280) * (flak.x - 1280) + flak.y * flak.y) as f64).sqrt();
        assert!(
            flak_magnitude <= 257.0,
            "at exactly one weapon range the flak arm cannot exceed BallisticScatter, got {flak_magnitude}"
        );
    }

}
