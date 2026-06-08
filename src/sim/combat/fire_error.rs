use crate::map::entities::EntityCategory;
#[cfg(feature = "phobos")]
use crate::rules::airstrike_targets::AirstrikeKind;
use crate::sim::combat::Health;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum FireError {
    Ok = 0,
    Ammo = 1,
    Facing = 2,
    Rearm = 3,
    Rotating = 4,
    Illegal = 5,
    Cant = 6,
    Moving = 7,
    Range = 8,
    Cloaked = 9,
    Busy = 10,
    MustDeploy = 11,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum FirerClass {
    #[default]
    Unit,
    Infantry,
    Aircraft,
    Building,
}

impl FirerClass {

    fn is_foot(self) -> bool {
        self != Self::Building
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum FireTargetKind {

    #[default]
    None,
    Unit,
    Infantry,
    Aircraft,
    Building,

    Cell,

    Object,
}

impl FireTargetKind {

    fn is_techno(self) -> bool {
        matches!(
            self,
            Self::Unit | Self::Infantry | Self::Aircraft | Self::Building
        )
    }

    fn is_foot(self) -> bool {
        matches!(self, Self::Unit | Self::Infantry | Self::Aircraft)
    }

    fn is_object(self) -> bool {
        self.is_techno() || self == Self::Object
    }

    fn techno_class(self) -> Option<EntityCategory> {
        match self {
            Self::Unit => Some(EntityCategory::Unit),
            Self::Infantry => Some(EntityCategory::Infantry),
            Self::Aircraft => Some(EntityCategory::Aircraft),
            Self::Building => Some(EntityCategory::Structure),
            Self::None | Self::Cell | Self::Object => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Link {
    #[default]
    None,
    Target,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Transporter {
    #[default]
    None,

    Target,
    Plain,

    WarpedOut,

    Nested,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum RadioLink {
    #[default]
    None,
    Building,
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct CellFacts {
    pub land_type: i32,
    pub flags: u32,
}

const CELL_BRIDGE: u32 = 0x100;

const LAND_WATER: i32 = 2;
const LAND_BEACH: i32 = 6;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FirerCell {
    None,
    Target,
    Cell(CellFacts),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct WeaponFacts {

    pub damage: i32,
    pub ambient_damage: i32,

    pub burst: i32,

    pub range: i32,
    pub use_fire_particles: bool,
    pub use_spark_particles: bool,
    pub omni_fire: bool,
    pub is_railgun: bool,
    pub is_sonic: bool,
    pub spawner: bool,
    pub decloak_to_fire: bool,
    pub fire_while_moving: bool,
    pub drain_weapon: bool,
    pub fire_in_transport: bool,
    pub area_fire: bool,
    pub is_mag_beam: bool,

    pub warhead: Option<WarheadFacts>,

    pub projectile: ProjectileFacts,

    pub no_money_no_talk: i32,

    pub dont_need_money: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct WarheadFacts {
    pub mind_control: bool,
    pub ivan_bomb: bool,
    pub parasite: bool,
    pub temporal: bool,
    pub is_locomotor: bool,
    pub psychedelic: bool,
    pub bomb_disarm: bool,

    #[cfg(feature = "phobos")]
    pub airstrike: bool,
    #[cfg(feature = "phobos")]
    pub airstrike_targets: crate::rules::airstrike_targets::AirstrikeTargets,

    pub armor_rejects_fire: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ProjectileFacts {
    pub aa: bool,
    pub ag: bool,
    pub rot: i32,

    pub aa_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FirerFacts {

    pub enslaved: bool,

    pub warped_out: bool,
    pub warping_in: bool,

    pub robot_offline: bool,

    pub sinking: bool,

    pub berserk: bool,

    pub falling: bool,

    pub in_open_transport: bool,
    pub transporter: Transporter,

    pub transporter_gunner_open_topped: bool,

    pub transporter_cloaked: bool,

    pub on_bridge: bool,
    pub z: i32,

    pub weapons_disabled: bool,

    pub emp_remaining: i32,
    pub death_frame_counter: i32,

    pub webbed: bool,

    pub fire_particles_live: bool,
    pub spark_particles_live: bool,
    pub railgun_particles_live: bool,
    pub wave_live: bool,

    pub rearming: bool,

    pub burst_index: i32,
    pub ammo: i32,
    pub cloak_state: i32,
    pub current_weapon: i32,

    pub draining_me: bool,
    pub drain_target: Link,
    pub locomotor_target: Link,

    pub temporal: Option<Link>,

    pub temporal_gunner_weapon: bool,

    pub owner_is_human: bool,

    pub paralyzed: bool,

    pub spawns: Option<SpawnCounts>,

    pub primary_facing: u16,
    pub secondary_facing: u16,

    pub magnetron_lifted: bool,
    pub navcom: bool,
    pub moving_faster_than_tenth: bool,

    pub rocker_link: bool,
    pub deploying: bool,
    pub tethered: bool,
    pub radio_link: RadioLink,
    pub firing_sequence: bool,
    pub turret_rotation_latch: bool,
    pub firing_frame: i32,

    pub sequence: i32,

    pub paradrop_payload: bool,
    pub has_passenger: bool,

    pub effective_mission: i32,
    pub delayed_fire_counter: i32,
    pub building_has_turret: bool,

    pub prism_breaks_support: bool,
}

impl Default for FirerFacts {

    fn default() -> Self {
        Self {
            enslaved: false,
            warped_out: false,
            warping_in: false,
            robot_offline: false,
            sinking: false,
            berserk: false,
            falling: false,
            in_open_transport: false,
            transporter: Transporter::None,
            transporter_gunner_open_topped: false,
            transporter_cloaked: false,
            on_bridge: false,
            z: 0,
            weapons_disabled: false,
            emp_remaining: 0,
            death_frame_counter: -1,
            webbed: false,
            fire_particles_live: false,
            spark_particles_live: false,
            railgun_particles_live: false,
            wave_live: false,
            rearming: false,
            burst_index: 0,
            ammo: -1,
            cloak_state: 0,
            current_weapon: 0,
            draining_me: false,
            drain_target: Link::None,
            locomotor_target: Link::None,
            temporal: None,
            temporal_gunner_weapon: false,
            owner_is_human: false,
            paralyzed: false,
            spawns: None,
            primary_facing: 0,
            secondary_facing: 0,
            magnetron_lifted: false,
            navcom: false,
            moving_faster_than_tenth: false,
            rocker_link: false,
            deploying: false,
            tethered: false,
            radio_link: RadioLink::None,
            firing_sequence: false,
            turret_rotation_latch: false,
            firing_frame: -1,
            sequence: 0,
            paradrop_payload: false,
            has_passenger: false,
            effective_mission: 0,
            delayed_fire_counter: 0,
            building_has_turret: false,
            prism_breaks_support: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct SpawnCounts {
    pub not_regenerating: i32,
    pub launched_missiles: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FirerTypeFacts {
    pub natural: bool,
    pub pushy: bool,
    pub naval_targeting: i32,
    pub land_targeting: i32,
    pub mobile_fire: bool,
    pub turret_count: i32,
    pub turret: bool,
    pub is_gattling: bool,
    pub hunter_seeker: bool,
    pub balloon_hover: bool,
    pub jumpjet: bool,
    pub organic: bool,
    pub deploy_to_fire: bool,

    pub small_visceroid: bool,
    pub large_visceroid: bool,

    pub facings: i32,
    pub firing_sync_frame: [i32; 2],
    pub jumpjet_turn: bool,

    pub can_be_occupied: bool,
    pub can_occupy_fire: bool,
    pub emp_pulse_cannon: bool,
    pub turret_anim_is_voxel: bool,
}

impl Default for FirerTypeFacts {

    fn default() -> Self {
        Self {
            natural: false,
            pushy: false,
            naval_targeting: 0,
            land_targeting: 0,
            mobile_fire: true,
            turret_count: 0,
            turret: false,
            is_gattling: false,
            hunter_seeker: false,
            balloon_hover: false,
            jumpjet: false,
            organic: false,
            deploy_to_fire: false,
            small_visceroid: false,
            large_visceroid: false,
            facings: 8,
            firing_sync_frame: [-1, -1],
            jumpjet_turn: false,
            can_be_occupied: false,
            can_occupy_fire: false,
            emp_pulse_cannon: false,
            turret_anim_is_voxel: false,
        }
    }
}

fn ares_bomb_fixed(ares: bool, bomb_disarm: bool, target: &TargetFacts) -> bool {
    ares && bomb_disarm && target.bomb_fixed
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct TargetFacts {
    pub kind: FireTargetKind,

    pub bomb: bool,

    pub bomb_fixed: bool,
    pub in_limbo: bool,
    pub on_bridge: bool,
    pub z: i32,
    pub mission: i32,
    pub iron_curtained: bool,
    pub draining_me: bool,
    pub warped_out: bool,
    pub chrono_warp_latch: bool,
    pub bunkered: bool,
    pub sinking: bool,
    pub tethered: bool,
    pub health: Health,

    pub parasite_lock_until: i32,

    pub deploying: bool,
    pub rocked_by_another: bool,

    pub land_type: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TargetTypeFacts {
    pub strength: i32,
    pub drainable: bool,
    pub berserk_friendly: bool,
    pub unnatural: bool,
    pub immune_to_psionics: bool,
    pub spawned: bool,
    pub balloon_hover: bool,
    pub jumpjet: bool,
    pub organic: bool,

    pub is_simple_deployer: bool,
    pub non_vehicle: bool,

    pub is_1x1_with_undeploy: bool,

    #[cfg(feature = "phobos")]
    pub allow_airstrike: Option<bool>,

    #[cfg(feature = "phobos")]
    pub can_c4: bool,
}

#[cfg(feature = "phobos")]
impl TargetTypeFacts {

    pub(crate) fn allows_airstrike(&self, building: bool) -> bool {
        self.allow_airstrike
            .unwrap_or(if building { self.can_c4 } else { true })
    }
}

impl Default for TargetTypeFacts {
    fn default() -> Self {
        Self {
            strength: 100,
            drainable: false,
            berserk_friendly: false,
            unnatural: false,
            immune_to_psionics: false,
            spawned: false,
            balloon_hover: false,
            jumpjet: false,
            organic: false,
            is_simple_deployer: false,
            non_vehicle: false,
            is_1x1_with_undeploy: false,
            #[cfg(feature = "phobos")]
            allow_airstrike: None,
            #[cfg(feature = "phobos")]
            can_c4: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct FireFacts {

    pub ares: bool,

    pub npatch: bool,

    pub kratos: bool,
    pub class: FirerClass,

    pub frame: i32,
    pub weapon_index: i32,
    pub firer: FirerFacts,
    pub firer_type: FirerTypeFacts,
    pub target: TargetFacts,
    pub target_type: TargetTypeFacts,
}

pub(crate) trait FireQuery {

    fn retain_target_center_cell(&mut self);

    fn weapon(&mut self, index: i32) -> Option<WeaponFacts>;

    fn weapon_ammo_cost(&mut self, _index: i32) -> i32 {
        1
    }

    fn in_range(&mut self) -> bool;

    fn naval_selector(&mut self) -> i32;

    fn visual_state(&mut self) -> i32;

    fn high_flying(&mut self) -> bool;
    fn low_flying(&mut self) -> bool;

    fn firer_high_flying(&mut self) -> bool;

    fn target_layer(&mut self) -> i32;

    fn target_cell(&mut self) -> Option<CellFacts>;
    fn firer_cell(&mut self) -> FirerCell;

    fn sensor(&mut self) -> bool;

    fn allied(&mut self) -> bool;

    fn bridge_for_firing(&mut self) -> bool;

    fn available_money(&mut self) -> i32;

    fn can_infect(&mut self) -> bool;
    fn can_capture(&mut self) -> bool;

    fn deploy_cell_ok(&mut self) -> bool;

    fn locomotor_moving(&mut self) -> bool;
    fn target_locomotor_moving(&mut self) -> bool;

    fn locomotor_can_fire(&mut self) -> FireError;

    fn jumpjet_locomotor(&mut self) -> bool;

    fn fighter(&mut self) -> bool;

    fn direction_to_target(&mut self) -> u16;
    fn turret_direction(&mut self) -> u16;

    fn attach_effect_gate(&mut self, _weapon_index: i32) -> bool {
        true
    }

    fn occupants(&mut self) -> i32;

    fn operational(&mut self) -> bool;
}

pub(crate) fn get_fire_error(
    facts: &FireFacts,
    query: &mut impl FireQuery,
    check_range: bool,
) -> FireError {
    match facts.class {
        FirerClass::Unit => unit(facts, query, check_range),
        FirerClass::Infantry => infantry(facts, query, check_range),
        FirerClass::Aircraft => aircraft(facts, query, check_range),
        FirerClass::Building => building(facts, query, check_range),
    }
}

fn unit(facts: &FireFacts, query: &mut impl FireQuery, check_range: bool) -> FireError {
    let firer = &facts.firer;
    let firer_type = &facts.firer_type;

    if firer.death_frame_counter >= 0 {
        return FireError::Cant;
    }

    if firer
        .spawns
        .is_some_and(|spawns| spawns.launched_missiles != 0)
    {
        return FireError::Busy;
    }

    if firer.rocker_link {
        return FireError::Illegal;
    }
    let base = techno(facts, query, check_range);

    if base != FireError::Ok && base != FireError::Facing {
        return base;
    }

    let cell_ok = query.deploy_cell_ok();
    if firer_type.deploy_to_fire && !cell_ok {
        return FireError::MustDeploy;
    }
    if base != FireError::Ok {
        return base;
    }

    if firer.tethered && firer.radio_link == RadioLink::Building {
        return FireError::Cant;
    }

    let Some(weapon) = query.weapon(facts.weapon_index) else {
        return FireError::Cant;
    };

    if weapon_value(facts, query) < 0 {
        let target = &facts.target;

        let vehicle = target.kind.techno_class().is_some_and(|class| {
            facts.ares
                || super::vehicle_like(
                    class,
                    facts.target_type.non_vehicle,
                    facts.target_type.is_1x1_with_undeploy,
                    || query.low_flying(),
                )
        });
        if !vehicle || target.health.is_full(facts.target_type.strength) {
            return FireError::Illegal;
        }
    }

    if !firer_type.mobile_fire && firer.navcom {
        return FireError::Moving;
    }

    if !weapon.fire_while_moving {
        if firer_type.balloon_hover {
            if query.locomotor_moving() {
                return FireError::Moving;
            }
        } else if firer.navcom {
            return FireError::Moving;
        }
    }

    if (weapon.use_spark_particles || weapon.use_fire_particles) && firer.navcom {
        return FireError::Moving;
    }

    let warping = if facts.ares {
        firer.temporal_gunner_weapon
    } else {
        firer.temporal.is_some()
    };
    if warping && firer.navcom {
        return FireError::Moving;
    }

    if !firer.firing_sequence && firer.turret_rotation_latch && weapon.projectile.rot == 0 {
        return FireError::Rotating;
    }

    if !weapon.omni_fire && !firer_type.large_visceroid && !firer_type.small_visceroid {
        let current = if firer_type.turret {
            firer.secondary_facing
        } else {
            firer.primary_facing
        };
        let tolerance = if weapon.projectile.rot != 0 {
            0x1000
        } else {
            0x0800
        };
        if facing_off(current, query.direction_to_target(), tolerance) {
            return FireError::Facing;
        }
    }

    query.locomotor_can_fire()
}

fn infantry(facts: &FireFacts, query: &mut impl FireQuery, check_range: bool) -> FireError {
    let firer = &facts.firer;
    let target = &facts.target;

    if matches!(firer.sequence, 0xB..=0xF | 0x14 | 0x15 | 0x22..=0x24) {
        return FireError::Cant;
    }

    let healable = if facts.ares {
        target.kind.techno_class().is_some()
            && target.health.compare_ratio(facts.target_type.strength, 1.0)
                == crate::util::native_x87::MaskedX87Ordering::Less
    } else {
        target.kind == FireTargetKind::Infantry
            && !target.health.is_full(facts.target_type.strength)
    };
    if weapon_value(facts, query) < 0 && !healable {
        return FireError::Illegal;
    }

    if target.kind == FireTargetKind::Unit && facts.firer_type.pushy && target.rocked_by_another {
        return FireError::Illegal;
    }
    let base = techno(facts, query, check_range);
    if base != FireError::Ok {
        return base;
    }

    if firer.moving_faster_than_tenth {
        return FireError::Moving;
    }

    if firer.navcom
        && firer.sequence != -1
        && crate::rules::infantry_sequence::action_record(firer.sequence)
            .is_some_and(|record| !record.interruptible)
    {
        return FireError::Moving;
    }

    if facts.firer_type.jumpjet
        && query.jumpjet_locomotor()
        && facts.firer_type.jumpjet_turn
        && query.locomotor_moving()
    {
        return FireError::Moving;
    }

    if let Some(weapon) = query.weapon(facts.weapon_index) {

        if weapon.use_fire_particles && firer.navcom {
            return FireError::Moving;
        }

        if weapon.area_fire && query.firer_cell() != FirerCell::Target {
            return FireError::Illegal;
        }

        if weapon.warhead.is_some_and(|warhead| warhead.ivan_bomb)
            && target.kind.is_object()
            && target.bomb
        {
            return FireError::Illegal;
        }
    }

    query.locomotor_can_fire()
}

fn building(facts: &FireFacts, query: &mut impl FireQuery, check_range: bool) -> FireError {
    let firer = &facts.firer;
    let firer_type = &facts.firer_type;

    if firer_type.can_be_occupied && (!firer_type.can_occupy_fire || query.occupants() == 0) {
        return FireError::Illegal;
    }

    if firer.draining_me {
        return FireError::Illegal;
    }

    if firer_type.emp_pulse_cannon {
        return FireError::Cant;
    }

    if firer.effective_mission == 0x13 || firer.effective_mission == 0x12 {
        return FireError::Illegal;
    }

    if !query.operational() {
        return FireError::Cant;
    }

    let counting_down = if facts.ares {
        firer.delayed_fire_counter > 0 && !firer.prism_breaks_support
    } else {
        firer.delayed_fire_counter != 0
    };
    if counting_down {
        return FireError::Rearm;
    }
    let base = techno(facts, query, check_range);
    if base != FireError::Ok {
        return base;
    }

    if firer.building_has_turret {
        let direction = query.turret_direction();
        let tolerance = if firer_type.turret_anim_is_voxel {
            0
        } else {
            0x0800
        };
        if facing_off(firer.primary_facing, direction, tolerance) {
            return FireError::Facing;
        }
    }
    FireError::Ok
}

fn aircraft(facts: &FireFacts, query: &mut impl FireQuery, check_range: bool) -> FireError {
    let base = techno(facts, query, check_range);
    if base != FireError::Ok {
        return base;
    }
    let firer = &facts.firer;

    if firer.paradrop_payload && !firer.has_passenger {
        return FireError::Ammo;
    }

    if !query.fighter() && facing_off(firer.secondary_facing, query.direction_to_target(), 0x0800) {
        return FireError::Facing;
    }
    FireError::Ok
}

fn techno(facts: &FireFacts, query: &mut impl FireQuery, check_range: bool) -> FireError {
    use FireError::{Ammo, Cant, Cloaked, Illegal, Range, Rearm};
    let class = facts.class;
    let firer = &facts.firer;
    let firer_type = &facts.firer_type;
    let target = &facts.target;
    let target_type = &facts.target_type;
    let kind = target.kind;

    if kind == FireTargetKind::None || firer.enslaved {
        return Illegal;
    }

    if facts.ares && firer.weapons_disabled {
        return Rearm;
    }
    if firer.warping_in || firer.locomotor_target == Link::Target {
        return Rearm;
    }
    if firer.warped_out
        || firer.robot_offline
        || firer.sinking
        || firer.drain_target == Link::Target
        || firer.transporter == Transporter::Target
    {
        return Illegal;
    }

    if firer.temporal == Some(Link::Target) {
        return Rearm;
    }
    query.retain_target_center_cell();
    if class.is_foot() && firer.magnetron_lifted {
        return Illegal;
    }

    if kind.is_techno() {
        if target.in_limbo
            || (firer.berserk && target_type.berserk_friendly)
            || (firer_type.natural && target_type.unnatural)
            || target.chrono_warp_latch

            || (!firer.owner_is_human && target.iron_curtained)
        {
            return Illegal;
        }

        if query.visual_state() == 5
            && !query.sensor()
            && (weapon_value(facts, query) > 0 || !query.allied())
        {
            return Cant;
        }

        if target.tethered && target_type.balloon_hover && !query.high_flying() {
            return Illegal;
        }
    }

    if firer.falling {
        return Illegal;
    }

    let emp = crate::sim::game_entity::GameEntity::under_emp(
        firer.emp_remaining,
        (class == FirerClass::Unit).then_some(firer.death_frame_counter),
    ) || firer.webbed;
    if emp
        && (class != FirerClass::Unit
            || !(firer_type.large_visceroid || firer_type.small_visceroid))
    {
        return Cant;
    }

    let Some(weapon) = query.weapon(facts.weapon_index) else {
        return Cant;
    };

    if !query.attach_effect_gate(facts.weapon_index) {
        return Cant;
    }

    if facts.kratos
        && weapon.projectile.aa_only
        && weapon.projectile.aa
        && !query.high_flying()
        && firer_type.land_targeting != 1
    {
        return Illegal;
    }

    if facts.kratos && !weapon.dont_need_money && weapon.no_money_no_talk != 0 {
        let need = i64::from(weapon.no_money_no_talk);
        let money = i64::from(query.available_money());
        if if need > 0 {
            money < need
        } else {
            money > need.abs()
        } {
            return Illegal;
        }
    }

    let warhead = weapon.warhead.unwrap_or_default();

    if facts.ares
        && firer.transporter != Transporter::None
        && warhead.temporal
        && firer.transporter_gunner_open_topped
        && firer.temporal.is_none()
    {
        return Cant;
    }

    if weapon.drain_weapon && kind.is_techno() && (target.draining_me || !target_type.drainable) {
        return Illegal;
    }

    if kind == FireTargetKind::Unit && target.bunkered && weapon.range < 384 {
        return Illegal;
    }

    if class == FirerClass::Unit && firer.deploying {
        return Illegal;
    }

    if warhead.psychedelic
        && kind.is_techno()
        && (target_type.immune_to_psionics || target.bunkered)
    {
        return Illegal;
    }

    if warhead.is_locomotor {
        if kind == FireTargetKind::Unit && target.deploying {
            return Illegal;
        }
        if kind.is_foot() && target_type.jumpjet && query.target_locomotor_moving() {
            return Illegal;
        }
        if kind == FireTargetKind::Unit && target_type.is_simple_deployer && target.mission == 0x10
        {
            return Illegal;
        }
        if kind.is_techno() && target_type.organic {
            return Illegal;
        }
    }

    if firer.in_open_transport
        && (!weapon.fire_in_transport
            || matches!(
                firer.transporter,
                Transporter::WarpedOut | Transporter::Nested
            ))
    {
        return Illegal;
    }

    if kind.is_techno() && weapon.warhead.is_some() && target.warped_out && !warhead.temporal {
        return Illegal;
    }

    if weapon.spawner {
        if query.bridge_for_firing() || (class.is_foot() && firer.paralyzed) {
            return Cant;
        }
        if firer
            .spawns
            .is_none_or(|spawns| spawns.not_regenerating == 0)
        {
            return Rearm;
        }
    }

    if warhead.temporal && kind == FireTargetKind::Aircraft && target_type.spawned {
        return Illegal;
    }

    let other_index = if facts.weapon_index == 0 { 1 } else { 0 };
    if query
        .weapon(other_index)
        .is_some_and(|other| effect_live(&other, firer))
    {
        return Cant;
    }

    if query.high_flying() && !weapon.projectile.aa {
        return Illegal;
    }

    if kind.is_foot() && query.target_layer() != 2 && !weapon.projectile.aa {
        return Illegal;
    }
    if kind.is_techno() {

        let first = query.target_cell().unwrap_or_default();
        let mut water = first.land_type == LAND_WATER
            || query.target_cell().unwrap_or_default().land_type == LAND_BEACH;
        if query.high_flying() {
            water = false;
        }
        if target.on_bridge {
            water = false;
        } else if water && query.naval_selector() == -1 {
            return Illegal;
        }
        if query.low_flying() && !water && firer_type.land_targeting == 1 {
            return Illegal;
        }
    } else {

        if !query.high_flying() && !weapon.projectile.ag {
            return Illegal;
        }
        if kind == FireTargetKind::Cell
            && target.land_type != LAND_WATER
            && target.land_type != LAND_BEACH
            && firer_type.land_targeting == 1
        {
            return Illegal;
        }

        if facts.npatch
            && kind == FireTargetKind::Cell
            && (target.land_type == LAND_WATER || target.land_type == LAND_BEACH)
            && firer_type.naval_targeting == 6
        {
            return Illegal;
        }
    }

    if weapon.is_mag_beam
        && kind != FireTargetKind::Building
        && (firer.locomotor_target == Link::Target
            || (firer.locomotor_target == Link::Other && firer.wave_live))
    {
        return Rearm;
    }

    let mut synced = false;
    if facts.weapon_index == 0 && class == FirerClass::Unit {

        if let Some(stage) = firer.burst_index.checked_rem(weapon.burst)
            && stage < 2
        {
            let sync = match stage {
                0 | 1 => firer_type.firing_sync_frame[stage as usize],

                -1 => firer_type.facings,

                _ => -1,
            };
            if sync != -1 && firer.firing_frame != -1 {
                if firer.firing_frame != sync {
                    return Rearm;
                }
                synced = true;
            }
        }
    }

    if !synced && firer.rearming {
        return Rearm;
    }

    if effect_live(&weapon, firer) {
        return Rearm;
    }

    let lacks_ammo = if facts.ares {
        firer.ammo >= 0 && firer.ammo < query.weapon_ammo_cost(facts.weapon_index)
    } else {
        firer.ammo == 0
    };
    if lacks_ammo {
        return Ammo;
    }

    if facts.ares
        && weapon.decloak_to_fire
        && firer.transporter != Transporter::None
        && firer.transporter_cloaked
    {
        return Cloaked;
    }
    if weapon.decloak_to_fire
        && firer.cloak_state != 0
        && (class != FirerClass::Aircraft || firer.cloak_state == 2)
    {
        return Cloaked;
    }

    if firer_type.hunter_seeker {
        return Range;
    }

    if warhead.parasite {
        if class.is_foot() && !query.can_infect() {
            return Illegal;
        }
        if kind.is_foot() && facts.frame < target.parasite_lock_until {
            return Illegal;
        }
    }

    if kind.is_techno() {
        if (warhead.parasite && target.iron_curtained)
            || (warhead.mind_control && !query.can_capture())
            || warhead.armor_rejects_fire
            || (warhead.bomb_disarm && !target.bomb)
            || ares_bomb_fixed(facts.ares, warhead.bomb_disarm, &target)
            || (warhead.ivan_bomb && target.bomb)
            || target.sinking
        {
            return Illegal;
        }

        #[cfg(feature = "phobos")]
        if warhead.airstrike {
            let target_kind = match kind {
                FireTargetKind::Infantry => AirstrikeKind::Infantry,
                FireTargetKind::Unit => AirstrikeKind::Unit,
                FireTargetKind::Aircraft => AirstrikeKind::Aircraft,
                _ => AirstrikeKind::Building,
            };
            if !warhead.airstrike_targets.allows(target_kind)
                || !target_type.allows_airstrike(kind == FireTargetKind::Building)
            {
                return Illegal;
            }
        }

        if firer.on_bridge != target.on_bridge {
            if bridge_cells_between(query) {
                return Illegal;
            }
            if warhead.parasite
                && firer.z.wrapping_sub(target.z).wrapping_abs()
                    > 2 * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS
            {
                return Illegal;
            }
        }
    }

    if firer_type.organic && class.is_foot() && firer.paralyzed {
        return Illegal;
    }

    if check_range && !query.in_range() {
        return Range;
    }
    FireError::Ok
}

fn bridge_cells_between(query: &mut impl FireQuery) -> bool {
    if query.firer_cell() == FirerCell::None {
        return false;
    }
    let FirerCell::Cell(own) = query.firer_cell() else {
        return false;
    };
    if own.flags & CELL_BRIDGE == 0 || query.firer_high_flying() {
        return false;
    }
    query.target_cell().is_some()
        && query
            .target_cell()
            .is_some_and(|cell| cell.flags & CELL_BRIDGE != 0)
}

fn effect_live(weapon: &WeaponFacts, firer: &FirerFacts) -> bool {
    (weapon.use_fire_particles && firer.fire_particles_live)
        || (weapon.is_railgun && firer.railgun_particles_live)
        || (weapon.use_spark_particles && firer.spark_particles_live)
        || (weapon.is_sonic && firer.wave_live)
}

pub(crate) fn weapon_value(facts: &FireFacts, query: &mut impl FireQuery) -> i32 {
    weapon_damage_value(
        facts.firer_type.turret_count,
        facts.firer_type.is_gattling,
        facts.firer.current_weapon,
        |slot| {
            query
                .weapon(slot)
                .map(|weapon| weapon.damage.wrapping_add(weapon.ambient_damage))
        },
    )
}

pub(crate) fn weapon_damage_value(
    turret_count: i32,
    is_gattling: bool,
    current_weapon: i32,
    mut value: impl FnMut(i32) -> Option<i32>,
) -> i32 {
    if turret_count > 0 && !is_gattling {
        return value(current_weapon).unwrap_or(0);
    }
    let mut total = 0i32;
    let mut count = 0i32;
    for slot in 0..2 {
        if let Some(slot_value) = value(slot) {
            total = total.wrapping_add(slot_value);
            count += 1;
        }
    }
    if count == 0 { 0 } else { total / count }
}

fn facing_off(current: u16, desired: u16, tolerance: i32) -> bool {
    i32::from(current.wrapping_sub(desired) as i16).abs() > tolerance
}

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "fire_error_tests.rs"]
mod tests;
