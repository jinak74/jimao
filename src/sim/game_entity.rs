use crate::map::entities::EntityCategory;
use crate::sim::ammo::TechnoAmmo;
use crate::sim::animation::Animation;
use crate::sim::cloak_disguise::{CloakRuntime, DisguiseRuntime, StealthAbility};
use crate::sim::combat::base_defense_response::BaseDefenseResponseState;
use crate::sim::combat::{Health, TarCom};
use crate::sim::components::{NavigationState, Position};
use crate::sim::intern::InternedId;
use crate::sim::miner::Miner;
use crate::sim::mission::{MissionCom, MissionLeafState, MissionType};
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::tube_movement::LowBridgeTubeMovementState;
use crate::sim::passenger::PassengerRole;
use crate::sim::radio::Contacts;
use crate::sim::superweapon::invulnerability::InvulnerabilityState;
use crate::sim::world::ObjectLifecycle;
use crate::util::sparse::Sparse;

mod attach_effect;
mod distributed_fire;
mod emp;
mod foot_air;
mod pip_fill;
mod type_conversion;
pub(crate) use distributed_fire::{
    DistributedFireCandidate, stash_spare_fire_candidates, take_spare_fire_candidates,
};
pub use pip_fill::rounded_pip_quantity;
pub(in crate::sim) use type_conversion::LiveTypeStore;

use crate::sim::object_fall::ObjectFallState;

const BARREL_ELEVATION_ROT: i32 = 3;

pub const BARREL_LEVEL: u16 = 0x4000;

pub fn unlimbo_barrel_target(fire_angle: i32) -> u16 {
    BARREL_LEVEL.wrapping_sub(u16::from(fire_angle as u8) << 8)
}

pub(crate) use crate::sim::gate_runtime::BuildingGateRuntime;
pub(crate) use attach_effect::apply_ares_attach_effect_detonation;
pub(crate) use attach_effect::limbo_ares_attach_effects;
pub(crate) use attach_effect::update_ares_attach_effects;
pub(crate) use attach_effect::validate_attached_stats_after_restore;
pub(crate) use emp::ares_cell_spread_items;
pub(crate) use emp::ares_cell_spread_technos;
pub(crate) use emp::copy_ares_emp_to_undeployed;
pub(crate) use emp::recover_ares_emp_foot_mission;
pub(crate) use emp::update_ares_emp_operability;
pub(crate) use type_conversion::store_techno_type;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedTechnoInit {
    pub entity_index: usize,
    pub techno_type: String,
    pub cell: (u16, u16),
    pub techno_ctor_random_word: u16,
    pub native_unique_id: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TechnoConstructorInit {
    FreshScenario,
    PreconsumedGenerated(GeneratedTechnoInit),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ObjectGroupCopy {
    object_group: i32,
    local_control_group: Option<i32>,
}

#[derive(Clone, Copy)]
pub(crate) struct NameNote(());

#[cfg(any(test, feature = "test-support"))]
thread_local! {

    static FIXTURE_NAMES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

impl NameNote {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn fixture() -> Self {
        FIXTURE_NAMES.with(|count| count.set(count.get() + 1));
        Self(())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn fixture_notes() -> u64 {
        FIXTURE_NAMES.with(std::cell::Cell::get)
    }
}

struct NamesUnread(bool);

impl std::fmt::Debug for NamesUnread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("NamesUnread")
    }
}

impl Default for NamesUnread {
    fn default() -> Self {
        Self(true)
    }
}

impl Clone for NamesUnread {
    fn clone(&self) -> Self {
        Self(true)
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct GameEntity {

    stable_id: u64,

    #[serde(default)]
    emp: emp::EmpState,

    stage: crate::sim::stage::StageClass,

    pub position: Position,

    pub body_facing: crate::sim::movement::FacingClass,

    #[serde(default)]
    pub body_frame_counter: crate::sim::animation::BodyFrameCounter,

    #[serde(default)]
    pub unit_firing_counter: crate::sim::animation::UnitFiringCounter,

    #[serde(default)]
    pub unit_death_counter: crate::sim::animation::UnitDeathCounter,

    owner: InternedId,

    pub health: Health,

    pub estimated_health: crate::sim::estimated_health::EstimatedHealth,

    type_ref: InternedId,

    category: EntityCategory,

    #[serde(default)]
    pub veterancy: crate::sim::combat::veterancy::Veterancy,

    #[serde(default)]
    pub flashing: crate::sim::flashing::Flashing,

    is_voxel: bool,

    #[serde(default)]
    pub deactivated: crate::sim::powered_unit::Deactivation,

    #[serde(default)]
    pub lifecycle: ObjectLifecycle,

    #[serde(default)]
    pub(crate) in_playfield: crate::sim::world::PlayfieldMembership,

    #[serde(default)]
    foot_air: foot_air::FootAirState,

    pub locomotor: Option<LocomotorState>,

    #[serde(default)]
    pub navigation: NavigationState,

    #[serde(default)]
    pub foot_speed: crate::sim::components::FootSpeedState,

    #[serde(default)]
    pub(crate) flight_attitude: crate::sim::movement::fly_height::FlightAttitude,

    #[serde(default)]
    ion_blast_lift: i8,

    pub(crate) foot_occupation_enabled: crate::sim::movement::foot_mark::OccupationEnable,

    #[serde(default)]
    pub lift: crate::sim::locomotor_lift::LocomotorLift,

    pub attack_target: TarCom,

    pub barrel_facing: Option<crate::sim::movement::FacingClass>,

    #[serde(default)]
    pub(crate) turret_rotation_latch: crate::sim::world::unit_post::TurretRotationLatch,

    #[serde(default)]
    pub last_fire_frame: crate::sim::combat::world_fire::LastFireFrame,

    #[serde(default)]
    pub(crate) turret_rotate_latch: crate::sim::world::TurretRotateLatch,

    #[serde(default)]
    pub gattling: crate::sim::combat::gattling::GattlingState,

    voxel_recoil: Option<voxel_recoil::VoxelRecoil>,

    #[serde(default)]
    pub building: Sparse<BuildingPart>,

    #[serde(default)]
    pub building_art: Sparse<crate::sim::building_art::BuildingArt>,

    #[serde(default)]
    unit_delivery_no_base: bool,

    #[serde(default)]
    ares_super_weapon: Option<crate::sim::hunter_seeker::AttachedSuper>,

    #[serde(default)]
    ares_super_target: Option<(u16, u16)>,

    #[serde(default)]
    pub(crate) damage_fires: Sparse<crate::sim::anim_class::DamageFires>,

    #[serde(default)]
    pub(crate) on_bridge: crate::sim::movement::movement_bridge::OnBridge,

    pub animation: Option<Animation>,

    miner: Option<Box<Miner>>,

    #[serde(default)]
    slave_manager: Option<Box<crate::sim::slave_manager::SlaveManager>>,

    #[serde(default)]
    cloak: Option<Box<CloakRuntime>>,

    #[serde(default)]
    pub(crate) stealth_ability: StealthAbility,

    #[serde(default)]
    pub low_bridge_tube_state: Option<LowBridgeTubeMovementState>,

    #[serde(default)]
    capture_manager: Option<Box<crate::sim::capture_manager::CaptureManagerState>>,

    #[serde(default)]
    spawn_manager: Option<Box<crate::sim::spawn_manager::SpawnManagerState>>,

    #[serde(default)]
    fall: ObjectFallState,

    #[serde(default)]
    pub invulnerability: Option<InvulnerabilityState>,

    #[serde(default)]
    pub airstrike_tint: crate::sim::superweapon::airstrike_tint::AirstrikeTintState,

    #[serde(default)]
    pub temporal: crate::sim::temporal::TemporalState,

    #[serde(default)]
    being_warped_out: Option<bool>,

    #[serde(default)]
    bomb: Option<Box<crate::sim::bomb::Bomb>>,

    #[serde(default)]
    pub berserk: crate::sim::combat::BerserkState,

    pub(crate) pending_entry: crate::sim::docking::building_dock::PendingEntry,

    pub(crate) mover_facts: crate::sim::world::MoverFacts,

    pub death: crate::sim::world::TerminalLifetime,

    #[serde(default)]
    pub move_sound: crate::sim::world::MoveSoundState,

    #[serde(default)]
    pub crash: crate::sim::world::CrashLatch,

    #[serde(default)]
    pub sinking: crate::sim::world::SinkingState,

    passenger_role: Sparse<PassengerRole>,

    #[serde(default)]
    pub bunker: crate::sim::docking::bunker_link::BunkerLinks,

    #[serde(default)]
    door: crate::sim::door::DoorClass,

    behind_anim: Option<crate::sim::anim_class::AnimId>,

    #[serde(default)]
    pub(crate) infantry: Option<crate::sim::infantry::InfantryRuntime>,

    #[serde(default)]
    pub rocking: Option<crate::sim::rocking::RockingState>,

    pub mission: MissionCom,

    #[serde(default)]
    pub passive_scan: crate::sim::world::PassiveScan,

    pub mission_leaf: MissionLeafState,

    #[serde(default)]
    pub(crate) produce_cash: crate::sim::credit_income::ProduceCash,

    #[serde(default)]
    pub drain: Sparse<crate::sim::credit_income::Drain>,

    #[serde(default)]
    pub parasite: crate::sim::combat::parasite::FootParasite,

    #[serde(default)]
    pub turret_anim_frame: crate::sim::combat::gattling::TurretAnimCounter,

    #[serde(default)]
    pub(crate) cached_spatial_threat: crate::sim::house_threat::SpatialThreat,

    #[serde(skip)]
    names_unread: NamesUnread,

    pub seldom: Box<Seldom>,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BuildingPart {

    secret_lab_fallback: Option<(crate::rules::object_type::ObjectCategory, InternedId)>,

    #[serde(default)]
    building_upgrades: crate::sim::building_upgrades::BuildingUpgrades,

    pub(crate) gap_generator: crate::sim::world::GapGeneratorRuntime,

    pub repairing: crate::sim::production::RepairByte,

    #[serde(default)]
    pub pending_building_fire: crate::sim::world::BuildingDelayedFire,

    #[serde(default)]
    pub prism_support_count: crate::sim::world::PrismSupport,

    building_body: Option<crate::sim::building_construction::BuildingBody>,

    building_power_health_sample: crate::sim::power_system::PowerHealthSample,

    building_sale: Option<crate::sim::building_construction::BuildingDown>,

    #[serde(default)]
    pub(crate) ai_placement_timer: crate::sim::production::AiPlacementTimer,

    #[serde(default)]
    pub(crate) building_online: crate::sim::building_power::BuildingOnline,

    #[serde(default)]
    pub(crate) tesla_charge: crate::sim::tesla_charging::BuildingCharge,

    #[serde(default)]
    pub building_last_operational: crate::sim::world::LastOperational,

    building_loss_index: i32,

    #[serde(default)]
    pub(crate) building_powered_center: crate::sim::powered_unit::PoweredCenter,

    #[serde(default)]
    pub(crate) building_has_engineer: crate::sim::building_art::HasEngineer,

    #[serde(default)]
    pub(crate) building_light: crate::sim::world::BuildingLight,

    #[serde(default)]
    pub(crate) natural_particle_system: crate::sim::particles::spawn::AttachedParticleSystem,

    #[serde(default)]
    pub(crate) destroy_smoke_particle_system: crate::sim::particles::spawn::AttachedParticleSystem,

    #[serde(default)]
    pub(crate) pending_c4_detonation: crate::sim::c4_plant::C4Detonation,

    #[serde(default)]
    pub(crate) has_been_captured: crate::sim::crew_survival::HasBeenCaptured,

    #[serde(default)]
    pub(crate) no_survivor: crate::sim::crew_survival::NoSurvivor,

    #[serde(default)]
    pub(crate) building_gate: Option<BuildingGateRuntime>,

    #[serde(default)]
    pub bunker_runtime: Option<crate::sim::docking::bunker_install::BunkerRuntime>,
}

impl crate::util::sparse::SparseDefault for BuildingPart {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<BuildingPart> =
            std::sync::LazyLock::new(BuildingPart::default);
        &DEFAULT
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Seldom {

    #[cfg(feature = "debug-tools")]
    #[serde(skip)]
    pub(crate) debug_log: Option<crate::sim::debug_event_log::DebugEventLog>,

    native_unique_id: i32,

    #[serde(default)]
    useless: bool,

    production_start_price: i32,

    #[cfg(feature = "phobos")]
    #[serde(default)]
    phobos_attach_effects: crate::sim::attach_effect::AttachEffectList,

    #[cfg(feature = "phobos")]
    #[serde(default)]
    phobos_stat_multipliers: crate::sim::attach_effect::PhobosStatMultipliers,

    #[cfg(feature = "phobos")]
    #[serde(default)]
    pub(super) shield: Option<crate::sim::shield::ShieldState>,

    techno_ctor_random_word: u16,

    object_group: i32,

    #[serde(skip)]
    local_control_group: Option<i32>,

    pub discovery: crate::sim::world::TechnoDiscoveryHistory,

    barrel_elevation: crate::sim::movement::FacingClass,

    unit_follower: Option<u64>,

    is_unit_follower: bool,

    initial_owner: InternedId,

    pub type_facts: crate::sim::world::TypeFacts,

    #[serde(default)]
    pub(crate) crate_multipliers: crate::sim::crates::CrateMultipliers,

    #[serde(default)]
    tracking_facts: crate::sim::house_tracking::TrackingFacts,

    #[serde(default)]
    house_tracking_latches: crate::sim::house_tracking::InfantryTrackingLatches,

    #[cfg(feature = "phobos")]
    #[serde(default)]
    pub(crate) phobos_placement: crate::sim::house_tracking::PhobosPlacement,

    #[cfg(feature = "phobos")]
    #[serde(default)]
    pub(crate) wh_anim_remaining_creation_interval:
        crate::sim::warhead_anim::TechnoWarheadAnimInterval,

    pub(crate) sight: crate::sim::vision::SightFacts,

    pub(crate) sight_refresh_timers: crate::sim::vision::SightRefreshTimers,

    pub selection: crate::sim::world::Selection,

    #[serde(skip)]
    pub in_logic_vector: crate::sim::world::LogicMembership,

    #[serde(default)]
    pub mission_only: crate::sim::aircraft::MissionOnly,

    #[serde(default)]
    pub(crate) on_carryall: crate::sim::aircraft::carryall::OnCarryall,

    #[serde(default)]
    pub(crate) removal_facts: crate::sim::world::RemovalFacts,

    #[serde(default)]
    pub(crate) kill_record: crate::sim::combat::KillRecord,

    #[serde(default)]
    distributed_fire: Sparse<distributed_fire::DistributedFireState>,

    #[serde(default)]
    pub(crate) patrol_post: crate::sim::world::PatrolPost,

    #[serde(default)]
    pub(crate) drop_credit: crate::sim::locomotor_lift::DropCredit,

    #[serde(default)]
    pub(crate) setter_force_reassign: crate::sim::movement::SetterForceReassign,

    #[serde(default)]
    pub(crate) chrono_warp_delay: crate::sim::movement::teleport_movement::ChronoWarpDelay,

    turret_selection: gunner::TurretSelection,

    #[serde(default)]
    pub radio_contacts: Sparse<Contacts>,

    #[serde(default)]
    pub tether: crate::sim::radio::Tether,

    #[serde(default)]
    pub(crate) ai_sell_repair: crate::sim::production::AiSellRepair,

    #[serde(default)]
    pub suppress_deploy_voice: crate::sim::world::DeployVoiceSuppression,

    #[serde(default)]
    pub rearm_timer: crate::sim::combat::rof::RearmTimer,

    #[serde(default)]
    pub radar_combat_flash: crate::sim::timer::CdTimer,

    #[serde(default)]
    pub(crate) weapon_burst: crate::sim::combat::burst::WeaponBurst,

    #[serde(default)]
    pub(crate) tesla_charger: crate::sim::tesla_charging::TeslaCharger,

    #[serde(default)]
    pub(crate) runtime_bridge_transition:
        crate::sim::movement::movement_bridge::RuntimeBridgeTransitionState,

    #[serde(default)]
    pub slave: Sparse<crate::sim::slave_manager::SlaveLink>,

    #[serde(default)]
    pub(crate) mega_mission: crate::sim::mission::mega_mission::MegaMission,

    #[serde(default)]
    pub disguise: Option<DisguiseRuntime>,

    #[serde(default)]
    pub spawn_owner_id: crate::sim::spawn_manager::SpawnOwner,

    #[serde(default)]
    pub airstrike: Sparse<crate::sim::airstrike::AirstrikeState>,

    #[serde(default)]
    pub mind_control: crate::sim::capture_manager::MindControlLink,

    #[serde(default)]
    pub(crate) building_entry: crate::sim::building_entry::BuildingEntryLatches,

    ammo: Option<TechnoAmmo>,

    ammo_reload_timer: crate::sim::timer::CdTimer,

    pub(crate) sub_cell: crate::sim::movement::foot_mark::InfantrySpot,

    pub(crate) crushable_facts: crate::sim::world::CrushableFacts,

    #[serde(default)]
    pub(crate) native_crush_immunity: crate::sim::deploy::CrushImmunity,

    pub display_type_override: crate::sim::miner::UnloadImage,

    pub(crate) capture_infantry_type_index: crate::sim::world::CapturedInfantryType,

    #[serde(default)]
    pub(crate) idle_wander: crate::sim::visceroid::IdleWander,

    #[serde(default)]
    nominal_survivor: bool,

    deploy_attachment: simple_deploy::DeployAttachment,

    #[serde(default)]
    pub(crate) mcv_deploy_pending: crate::sim::mcv_deploy::DeployContinuation,

    #[serde(default)]
    pub(crate) foot_retarget_after_stop: crate::sim::combat::greatest_threat::RetargetAfterStop,

    pub suspended_attack_target: crate::sim::mission::authority::SuspendedTarget,

    #[serde(default)]
    pub(crate) base_defense_response: BaseDefenseResponseState,

    #[serde(default)]
    pub(crate) spark_particle_system: Sparse<crate::sim::particles::spawn::AttachedParticleSystem>,

    #[serde(default)]
    pub(crate) fire_particle_system: Sparse<crate::sim::particles::spawn::AttachedParticleSystem>,

    #[serde(default)]
    pub(crate) railgun_particle_system:
        Sparse<crate::sim::particles::spawn::AttachedParticleSystem>,

    #[serde(default)]
    pub damage_smoke_system_id: Sparse<crate::sim::particles::spawn::DamageSmoke>,

    #[serde(default)]
    pub(crate) transport_unload_keep_count: crate::sim::transport_unload::UnloadKeep,

    #[serde(default)]
    pub(crate) limpets: crate::sim::limpet::Limpets,

    #[serde(default)]
    pub(crate) web: crate::sim::infantry::WebTimer,

    #[serde(default)]
    pub(crate) ares: Sparse<AresPart>,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresPart {

    #[serde(default)]
    attach_effects: attach_effect::AttachEffects,

    #[serde(default)]
    attached_firepower: Option<crate::util::native_x87::NativeF64Bits>,
    #[serde(default)]
    attached_armor: Option<crate::util::native_x87::NativeF64Bits>,

    #[serde(default)]
    attached_speed: Option<crate::util::native_x87::NativeF64Bits>,

    #[serde(default)]
    attached_cloak: bool,

    #[serde(default)]
    ares_secret_lab_placed: bool,

    original_factory_country: Option<crate::rules::ruleset::CountryIdx>,

    #[serde(default)]
    ares_wave_weapon_slot: u8,

    #[serde(default)]
    pub(crate) ares_prism: crate::sim::world::AresPrismForwarding,

    #[serde(default)]
    ares_chronoshifting: bool,

    #[serde(default)]
    ares_drop_pod: Option<crate::sim::superweapon::drop_pod::DropPodFlight>,

    #[serde(default)]
    ares_alt_occupation: Option<bool>,

    #[serde(default)]
    pub(crate) powered_by: Option<crate::sim::powered_by::PoweredBySource>,

    #[serde(default)]
    pub(crate) radar_jam: crate::sim::radar_jammer::RadarJamState,

    #[serde(default)]
    pub(crate) sensor_array_counter: crate::sim::sensor_lifecycle::SensorArrayCounter,

    #[serde(default)]
    pub(crate) ares_dock_reload_timers: crate::sim::docking::airfield_reload::DockReloadTimers,

    #[serde(default)]
    pub(crate) ares_firestorm_wall: crate::sim::ares_firestorm::FirestormWallFrame,

    #[serde(default)]
    pub(crate) sonar_timer: crate::sim::timer::CdTimer,
    #[serde(default)]
    pub(crate) vehicle_driver: crate::sim::vehicle_theft::VehicleDriverState,

    #[serde(default)]
    pub(crate) bounty_display: crate::sim::bounty::BountyDisplayState,

    #[serde(default)]
    pub(crate) ares_disable_weapons: crate::sim::timer::CdTimer,

    #[serde(default)]
    pub(crate) ares_self_heal_combat: crate::sim::timer::CdTimer,

    #[serde(default)]
    pub(crate) display_production_to: crate::sim::spy_infiltration::DisplayProductionTo,

    #[serde(default)]
    pub(crate) ares_raid: crate::sim::ares_garrison::RaidState,

    #[serde(default)]
    pub(crate) ares_initial_payload: crate::sim::ares_transports::InitialPayloadState,

    #[serde(default)]
    pub(crate) cash_upgrade_timers: [crate::sim::timer::CdTimer; 3],

    #[serde(default)]
    pub(crate) factory_plant_multiplier: Option<crate::util::native_x87::NativeF64Bits>,
}

impl crate::util::sparse::SparseDefault for AresPart {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<AresPart> = std::sync::LazyLock::new(AresPart::default);
        &DEFAULT
    }
}

mod behind_indicator;
mod construction_stage;
mod gunner;
mod simple_deploy;
mod voxel_recoil;

#[cfg(test)]
#[test]
fn a_stock_game_rejects_saved_delivery_base_override_and_keeps_base_space() {
    let mut entity = GameEntity::test_default_of_category(
        1,
        "YARD",
        "Americans",
        20,
        20,
        EntityCategory::Structure,
    );
    assert!(entity.validate_ares_compatibility(false).is_ok());
    assert!(entity.unit_delivery_provides_base_space());
    entity.unit_delivery_no_base = true;
    assert_eq!(
        entity.validate_ares_compatibility(false),
        Err("delivery base overrides require a game Ares plays in")
    );
}

impl GameEntity {

    #[cfg(feature = "phobos")]
    pub fn shield(&self) -> Option<&crate::sim::shield::ShieldState> {
        self.seldom.shield.as_ref()
    }

    pub fn is_nominal_survivor(&self) -> bool {
        self.seldom.nominal_survivor
    }

    pub(crate) fn mark_nominal_survivor(&mut self) {
        debug_assert_eq!(self.category, EntityCategory::Infantry);
        self.seldom.nominal_survivor = true;
    }

    pub fn is_warped_out(&self) -> bool {
        self.being_warped_out.unwrap_or(false)
    }

    pub(super) fn set_warped_out(&mut self, value: bool) {
        self.being_warped_out = Some(value);
    }

    pub(super) fn restore_legacy_warp_out(&mut self) {
        if self.being_warped_out.is_none() {
            let departed = self
                .chrono_warp_mut()
                .is_some_and(|warp| warp.take_legacy_warp_out());
            self.set_warped_out(
                departed || self.temporal.chain_head().is_some() || self.ares_chronoshifting(),
            );
        }
    }

    pub(crate) fn ares_chronoshifting(&self) -> bool {
        self.seldom.ares.ares_chronoshifting
    }

    pub(crate) fn begin_ares_chronoshift(&mut self) {
        self.set_warped_out(true);
        self.seldom.ares.ares_chronoshifting = true;
    }

    pub(crate) fn end_ares_chronoshift(&mut self) {
        self.set_warped_out(false);
        self.seldom.ares.ares_chronoshifting = false;
    }

    pub(crate) fn ares_drop_pod(&self) -> Option<crate::sim::superweapon::drop_pod::DropPodFlight> {
        self.seldom.ares.ares_drop_pod
    }

    pub(crate) fn begin_ares_drop_pod(&mut self) {
        self.seldom.ares.ares_drop_pod = Some(Default::default());
    }

    pub(crate) fn ares_drop_pod_mut(
        &mut self,
    ) -> Option<&mut crate::sim::superweapon::drop_pod::DropPodFlight> {
        self.seldom.ares.ares_drop_pod.as_mut()
    }

    pub(crate) fn end_ares_drop_pod(&mut self) {
        self.seldom.ares.ares_drop_pod = None;
    }

    pub(crate) fn ares_alt_occupation(&self) -> Option<bool> {
        self.seldom.ares.ares_alt_occupation
    }

    pub(crate) fn mark_ares_alt_occupation(&mut self, on_deck: bool) {
        self.seldom.ares.ares_alt_occupation = Some(on_deck);
    }

    pub(crate) fn take_ares_alt_occupation(&mut self) -> Option<bool> {
        self.seldom.ares.ares_alt_occupation.take()
    }

    pub(crate) fn set_unit_delivery_base_normal(&mut self, base_normal: bool) {
        self.unit_delivery_no_base = self.category() == EntityCategory::Structure && !base_normal;
    }

    pub(crate) fn ares_super_weapon(&self) -> Option<crate::sim::hunter_seeker::AttachedSuper> {
        self.ares_super_weapon
    }

    pub(crate) fn set_ares_super_weapon(
        &mut self,
        origin: crate::sim::hunter_seeker::AttachedSuper,
    ) {
        self.ares_super_weapon = Some(origin);
    }

    pub(crate) fn ares_super_target(&self) -> Option<(u16, u16)> {
        self.ares_super_target
    }

    pub(crate) fn attach_ares_super_target(
        &mut self,
        origin: crate::sim::hunter_seeker::AttachedSuper,
        target: Option<(u16, u16)>,
    ) {
        self.ares_super_weapon = Some(origin);
        self.ares_super_target = target;
    }

    pub(crate) fn validate_ares_compatibility(&self, ares: bool) -> Result<(), &'static str> {
        if !ares && self.unit_delivery_no_base {
            return Err("delivery base overrides require a game Ares plays in");
        }
        if !ares && (self.ares_super_weapon.is_some() || self.ares_super_target.is_some()) {
            return Err("attached superweapons require a game Ares plays in");
        }
        Ok(())
    }

    pub(crate) fn unit_delivery_provides_base_space(&self) -> bool {
        !self.unit_delivery_no_base
    }

    pub fn ion_blast_lift_pixels(&self) -> i8 {
        self.ion_blast_lift
    }

    pub(crate) fn lift_by_ion_blast(&mut self, pixels: i8) {
        self.ion_blast_lift = pixels;
    }

    pub(crate) fn clear_ion_blast_lift(&mut self) {
        self.ion_blast_lift = 0;
    }

    pub(in crate::sim) fn tracking_facts(&self) -> &crate::sim::house_tracking::TrackingFacts {
        &self.seldom.tracking_facts
    }

    pub(in crate::sim) fn stamp_scoring_flags(
        &mut self,
        _: crate::sim::world::TypeProjectionWrite,
        object: Option<&crate::rules::object_type::ObjectType>,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        self.seldom.tracking_facts =
            crate::sim::house_tracking::TrackingFacts::of(self.category(), object, rules);
        if let Some(multiplier) =
            crate::sim::house_tracking::retained_plant_multiplier(self.category(), object, rules)
        {
            self.seldom.ares.factory_plant_multiplier = Some(multiplier);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::sim) fn tracking_facts_mut_for_test(
        &mut self,
    ) -> &mut crate::sim::house_tracking::TrackingFacts {
        &mut self.seldom.tracking_facts
    }

    pub(crate) fn house_tracking_latches(
        &self,
    ) -> crate::sim::house_tracking::InfantryTrackingLatches {
        self.seldom.house_tracking_latches
    }

    pub(super) fn house_tracking_latches_mut(
        &mut self,
        _: crate::sim::house_tracking::TrackingWrite,
    ) -> &mut crate::sim::house_tracking::InfantryTrackingLatches {
        &mut self.seldom.house_tracking_latches
    }

    pub fn ammo(&self) -> Option<&TechnoAmmo> {
        self.seldom.ammo.as_ref()
    }

    pub(crate) fn ammo_mut(&mut self) -> Option<&mut TechnoAmmo> {
        self.seldom.ammo.as_mut()
    }

    pub(crate) fn initialize_ammo_from_type(
        &mut self,
        object: &crate::rules::object_type::ObjectType,
    ) {
        self.seldom.ammo = Some(TechnoAmmo::from_type(object));
    }

    pub fn ammo_reload_timer(&self) -> crate::sim::timer::CdTimer {
        self.seldom.ammo_reload_timer
    }

    pub(crate) fn start_prism_support_downtime(&mut self, now: i32, duration: i32) {
        self.seldom.ammo_reload_timer.start(now, duration);
    }

    pub(crate) fn reduce_ammo_for_damage(
        &mut self,
        object: &crate::rules::object_type::ObjectType,
        damage: i32,
        now: i32,
    ) {
        if !object.damage_reduces_readiness {
            return;
        }
        if let Some(ammo) = self.ammo_mut() {
            ammo.reduce_readiness(
                damage,
                object.strength,
                object.ammo,
                object.readiness_reduction_multiplier,
            );
            self.start_reloading_ammo(object, now);
        }
    }

    pub(crate) fn start_reloading_ammo(
        &mut self,
        object: &crate::rules::object_type::ObjectType,
        now: i32,
    ) {
        let Some(ammo) = self.ammo() else {
            return;
        };
        let current = ammo.current();
        if current >= object.ammo {
            return;
        }
        let duration = if current == 0 && object.empty_reload != -1 {
            object.empty_reload
        } else {
            let quotient = if object.pip_wrap() == 0 {
                1
            } else {

                current.wrapping_div(object.pip_wrap())
            };
            object.reload.wrapping_add(
                object
                    .reload_increment
                    .wrapping_mul(quotient)
                    .wrapping_mul(quotient),
            )
        };
        self.seldom.ammo_reload_timer.start(now, duration);
    }

    pub(crate) fn reload_unit_ammo(
        &mut self,
        object: &crate::rules::object_type::ObjectType,
        now: i32,
        ares: bool,
    ) -> Result<(), String> {
        if !object.mobile_fire {
            let moving = crate::sim::movement::motion_query::is_moving(self).ok_or_else(|| {
                "Unit Reload736CA0 requires ILocomotion+10 (E_POINTER)".to_owned()
            })?;
            let remaining = self.seldom.ammo_reload_timer.remaining(now);
            if moving && remaining > 0 {
                self.seldom
                    .ammo_reload_timer
                    .start(now, remaining.wrapping_add(1));
            }
        }
        self.reload_techno_ammo(object, now, ares);
        Ok(())
    }

    pub(crate) fn reload_unit_ammo_writes(
        &self,
        object: &crate::rules::object_type::ObjectType,
        now: i32,
    ) -> bool {
        (!object.mobile_fire
            && crate::sim::movement::motion_query::is_moving(self)
                .is_none_or(|moving| moving && self.seldom.ammo_reload_timer.remaining(now) > 0))
            || self.techno_ammo_reloads(object, now)
    }

    fn techno_ammo_reloads(
        &self,
        object: &crate::rules::object_type::ObjectType,
        now: i32,
    ) -> bool {
        object.ammo != -1
            && self.ammo().is_some_and(|ammo| ammo.current() < object.ammo)
            && self.seldom.ammo_reload_timer.remaining(now) == 0
    }

    pub(crate) fn reload_techno_ammo(
        &mut self,
        object: &crate::rules::object_type::ObjectType,
        now: i32,
        ares: bool,
    ) {
        if self.techno_ammo_reloads(object, now) {
            let ammo = self.ammo_mut().unwrap();
            if ares {
                ammo.reload_rounds(
                    object.techno_combat().ammo().reload_amount(ammo.current()),
                    object.ammo,
                );
            } else {
                ammo.reload_round();
            }

            self.start_reloading_ammo(object, now);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn install_ammo_for_test(&mut self, ammo: Option<TechnoAmmo>) {
        let _ = self.note_names();
        self.seldom.ammo = ammo;
    }

    pub(crate) fn chrono_warp_delay(&self) -> i32 {
        self.seldom.chrono_warp_delay.get()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_chrono_warp_delay(&mut self, frames: i32) {
        self.seldom.chrono_warp_delay.store(frames);
    }
}

impl GameEntity {

    pub fn visual_character(
        &self,
        cloaking_stages: i32,
        invisible: bool,
        owned_by_current_house: bool,
        query: crate::sim::cloak_disguise::VisualCharacterQuery,
    ) -> u8 {

        if self
            .locomotor
            .as_ref()
            .and_then(|locomotor| locomotor.tunnel_runtime())
            .is_some_and(crate::sim::movement::tunnel_movement::TunnelRuntime::underground)
        {
            return 4 + u8::from(query.forced());
        }
        let stage = self.building_cloak_stage();
        if stage != 0 {
            return crate::sim::cloak_disguise::building_stage_visual_character(
                stage,
                owned_by_current_house,
                true,
                query,
            );
        }
        let (state, progress) = self
            .cloak
            .as_ref()
            .map_or((0, 0), |c| (c.state(), c.depth() as i32));
        crate::sim::cloak_disguise::visual_character(
            state,
            progress,
            cloaking_stages,
            invisible,
            self.category == EntityCategory::Structure,
            owned_by_current_house,
            true,
            query,
        )
    }

    pub fn building_cloak_stage(&self) -> u8 {
        self.cloak
            .as_deref()
            .map_or(0, crate::sim::cloak_disguise::CloakRuntime::building_stage)
    }

    pub(crate) fn door_phase(&self) -> crate::sim::door::DoorPhase {
        self.door.phase()
    }

    pub(crate) fn door_draw_progress(&self, frame: u32) -> f64 {
        self.door.draw_progress(frame)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn door_timer_fields(&self) -> (i32, i32, i32) {
        self.door.timer_fields()
    }

    pub(crate) fn open_door(&mut self, ticks: u32, frame: u32) {
        self.door.open(ticks, frame);
    }

    pub(crate) fn close_door(&mut self, ticks: u32, frame: u32) {
        self.door.close(ticks, frame);
    }

    pub(crate) fn reverse_door(&mut self, frame: u32) {
        self.door.reverse(frame);
    }

    pub(crate) fn advance_door(&mut self, frame: u32) {
        self.door.advance(frame);
    }

    pub(crate) fn door_rests(&self) -> bool {
        self.door.rests()
    }

    pub(crate) fn door_advances(&self, frame: u32) -> bool {
        self.door.advances(frame)
    }

    pub(crate) fn hash_door_state(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.door.hash(hasher);
    }

    pub(crate) fn is_open_gate(&self) -> bool {
        self.mission.effective().known() == Some(crate::sim::mission::MissionType::Open)
            && self.door_phase() == crate::sim::door::DoorPhase::OpenStable
    }

    pub const fn pending_entry(&self) -> Option<u64> {
        self.pending_entry.get()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_pending_entry(&mut self, target: Option<u64>) {
        match target {
            Some(building) => {
                let note = self.note_names();
                self.pending_entry.install(building, note);
            }
            None => self.pending_entry.clear(),
        }
    }

    pub(crate) fn cached_spatial_threat(&self) -> Option<i32> {
        self.cached_spatial_threat.get()
    }
    pub fn native_stage(&self) -> &crate::sim::stage::StageClass {
        &self.stage
    }

    pub fn infantry_sprite_pose(&self) -> Option<(i32, i32)> {
        if !crate::sim::movement::infantry_action::doing_owns_sequence(self) {
            return None;
        }
        Some((self.mission_leaf.as_infantry()?.doing(), self.stage.value()))
    }

    pub(crate) fn tick_native_stage(&mut self, now: i32) -> bool {
        self.stage.advance(now)
    }

    pub(crate) fn restart_native_stage(&mut self, value: i32, now: i32, rate: i32) {
        self.stage.restart(value, now, rate);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_native_stage_value(&mut self, value: i32) {
        self.stage.set_value(value);
    }

    #[cfg(not(any(test, feature = "test-support")))]
    pub(crate) fn set_native_stage_value(&mut self, value: i32) {
        self.stage.set_value(value);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn install_native_stage_fixture(&mut self, stage: crate::sim::stage::StageClass) {
        self.stage = stage;
    }

    pub fn building_upgrades(&self) -> &crate::sim::building_upgrades::BuildingUpgrades {
        &self.building.building_upgrades
    }

    pub(crate) fn advance_building_upgrade_level(
        &mut self,
        capacity: i32,
        wall_tower: bool,
    ) -> bool {
        self.building
            .building_upgrades
            .power_up(capacity, wall_tower)
    }

    pub(crate) fn commit_building_upgrade_type(&mut self, type_id: InternedId) {
        self.building.building_upgrades.commit_type(type_id);
    }

    pub(crate) fn remove_building_upgrade_level(&mut self, removed_turret: bool) -> Option<usize> {
        self.building.building_upgrades.power_down(removed_turret)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_building_upgrades_for_test(
        &mut self,
        count: i8,
        types: [Option<InternedId>; 3],
    ) {
        self.building.building_upgrades =
            crate::sim::building_upgrades::BuildingUpgrades::fixture(count, types);
    }

    pub(crate) fn clear_live_path_head(&mut self) {
        self.navigation.path_replay_mut().clear_live_head();
    }

    pub fn in_playfield(&self) -> bool {
        self.in_playfield.get()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_in_playfield(&mut self, in_playfield: bool) {
        self.in_playfield.store(in_playfield);
    }

    pub fn on_bridge(&self) -> bool {
        self.on_bridge.get()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_on_bridge(&mut self, on_bridge: bool) {
        self.on_bridge.store(on_bridge);
    }

    pub(crate) fn sub_cell(&self) -> Option<u8> {
        self.seldom.sub_cell.get()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_sub_cell(&mut self, sub_cell: Option<u8>) {
        match sub_cell {
            Some(spot) => self.seldom.sub_cell.hold(spot),
            None => self.seldom.sub_cell.release(),
        }
    }

    pub fn foot_occupation_enabled(&self) -> bool {
        self.foot_occupation_enabled.get()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_foot_occupation_enabled(&mut self, enabled: bool) {
        if enabled {
            self.foot_occupation_enabled.resume();
        } else {
            self.foot_occupation_enabled.suspend();
        }
    }

    pub fn archive_target(&self) -> Option<crate::sim::combat::TargetKind> {
        self.seldom.base_defense_response.archive_target()
    }

    pub fn set_archive_target(&mut self, target: Option<crate::sim::combat::TargetKind>) {
        let _ = self.note_names();
        self.seldom.base_defense_response.set_archive_target(target);
    }

    pub fn deploy_voice_suppressed(&self) -> bool {
        self.seldom.suppress_deploy_voice.get()
    }

    pub fn rally_cell(&self) -> Option<(u16, u16)> {
        match self.archive_target() {
            Some(crate::sim::combat::TargetKind::Cell(rx, ry)) => Some((rx, ry)),
            _ => None,
        }
    }

    pub fn is_mission_only(&self) -> bool {
        self.seldom.mission_only.get()
    }

    pub fn is_on_carryall(&self) -> bool {
        self.seldom.on_carryall.get()
    }

    pub(crate) fn retain_aircraft_unlimbo_control(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
        type_id: &str,
    ) {
        if self.category != EntityCategory::Aircraft {
            return;
        }
        let Some(object) =
            rules.object_in_category(crate::rules::object_type::ObjectCategory::Aircraft, type_id)
        else {
            return;
        };
        let camera =
            crate::sim::combat::combat_weapon::primary_for_tier(object, self.veterancy.rank())
                .and_then(|id| rules.weapon(id))
                .is_some_and(|weapon| weapon.camera);
        if !object.selectable || !object.landable || camera {
            self.seldom.mission_only.mark();
        }
    }

    pub(crate) fn finish_aircraft_unlimbo(&mut self, height: i32, flight_level: i32, now: i32) {
        self.stage.restart(0, now, 1);
        let fraction = if height == flight_level {
            crate::util::fixed_math::SIM_ONE
        } else {
            crate::util::fixed_math::SIM_ZERO
        };
        self.foot_speed.set_speed_fraction(fraction);
    }

    pub fn stable_id(&self) -> u64 {
        self.stable_id
    }

    pub fn owner(&self) -> InternedId {
        self.owner
    }

    pub(crate) fn initial_owner(&self) -> InternedId {
        self.seldom.initial_owner
    }

    pub(crate) fn original_factory_country(&self) -> Option<crate::rules::ruleset::CountryIdx> {
        self.seldom.ares.original_factory_country
    }

    pub(crate) fn ares_wave_weapon_slot(&self) -> u8 {
        self.seldom.ares.ares_wave_weapon_slot
    }

    pub(crate) fn record_ares_wave_weapon_slot(&mut self, slot: u8) {
        self.seldom.ares.ares_wave_weapon_slot = slot;
    }

    pub(crate) fn initialize_factory_country(
        &mut self,
        country: Option<crate::rules::ruleset::CountryIdx>,
    ) {
        self.seldom.ares.original_factory_country = country;
    }

    pub(crate) fn building_loss_index(&self) -> i32 {
        self.building.building_loss_index
    }

    pub(crate) fn initialize_building_loss_index(&mut self, country_index: i32) {
        self.building.building_loss_index = country_index;
    }

    pub(crate) fn record_building_damage_house_index(&mut self, house_index: i32) {
        self.building.building_loss_index = house_index;
    }

    pub(crate) fn suppress_building_sale_loss(&mut self) {
        self.building.building_loss_index = -1;
    }

    pub fn type_ref(&self) -> InternedId {
        self.type_ref
    }

    pub(crate) fn secret_lab_fallback(
        &self,
    ) -> Option<(crate::rules::object_type::ObjectCategory, InternedId)> {
        self.building.secret_lab_fallback
    }

    pub(in crate::sim) fn assign_secret_lab_fallback(
        &mut self,
        production: (crate::rules::object_type::ObjectCategory, InternedId),
    ) {
        self.building.secret_lab_fallback = Some(production);
    }

    pub(crate) fn ares_secret_lab_placed(&self) -> bool {
        self.seldom.ares.ares_secret_lab_placed
    }

    pub(in crate::sim) fn mark_ares_secret_lab_placed(&mut self) {
        self.seldom.ares.ares_secret_lab_placed = true;
    }

    pub fn object_uses_voxel(
        type_id: &str,
        object: &crate::rules::object_type::ObjectType,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> bool {
        rules
            .art()
            .resolve_metadata_entry(type_id, &object.image)
            .map(|entry| entry.voxel)
            .unwrap_or(matches!(
                object.category,
                crate::rules::object_type::ObjectCategory::Vehicle
                    | crate::rules::object_type::ObjectCategory::Aircraft
            ))
    }

    pub fn passenger_role(&self) -> &PassengerRole {
        &self.passenger_role
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_passenger_role_for_test(&mut self, role: PassengerRole) {
        let _ = self.note_names();
        *self.passenger_role = role;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn passenger_role_mut_for_test(&mut self) -> &mut PassengerRole {
        let _ = self.note_names();
        &mut self.passenger_role
    }

    pub(crate) fn passenger_role_mut(&mut self) -> &mut PassengerRole {
        let _ = self.note_names();
        &mut self.passenger_role
    }

    pub fn bomb(&self) -> Option<&crate::sim::bomb::Bomb> {
        self.bomb.as_deref()
    }

    pub(crate) fn bomb_mut(&mut self) -> Option<&mut crate::sim::bomb::Bomb> {
        let _ = self.note_names();
        self.bomb.as_deref_mut()
    }

    pub(crate) fn attach_bomb(&mut self, bomb: crate::sim::bomb::Bomb) {
        let _ = self.note_names();
        self.bomb = Some(Box::new(bomb));
    }

    pub(crate) fn clear_bomb(&mut self) {
        let _ = self.note_names();
        self.bomb = None;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_bomb_for_test(&mut self, bomb: crate::sim::bomb::Bomb) {
        self.attach_bomb(bomb);
    }

    pub fn slave_manager(&self) -> Option<&crate::sim::slave_manager::SlaveManager> {
        self.slave_manager.as_deref()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn slave_manager_mut_for_test(
        &mut self,
    ) -> Option<&mut crate::sim::slave_manager::SlaveManager> {
        let _ = self.note_names();
        self.slave_manager.as_deref_mut()
    }

    pub(crate) fn slave_manager_mut(
        &mut self,
    ) -> Option<&mut crate::sim::slave_manager::SlaveManager> {
        let _ = self.note_names();
        self.slave_manager.as_deref_mut()
    }

    pub(crate) fn install_slave_manager(
        &mut self,
        manager: Box<crate::sim::slave_manager::SlaveManager>,
    ) {
        let _ = self.note_names();
        self.slave_manager = Some(manager);
    }

    pub(crate) fn clear_slave_manager(&mut self) {
        let _ = self.note_names();
        self.slave_manager = None;
    }

    pub fn capture_manager(&self) -> Option<&crate::sim::capture_manager::CaptureManagerState> {
        self.capture_manager.as_deref()
    }

    pub(crate) fn capture_manager_mut(
        &mut self,
    ) -> Option<&mut crate::sim::capture_manager::CaptureManagerState> {
        let _ = self.note_names();
        self.capture_manager.as_deref_mut()
    }

    pub(crate) fn install_capture_manager(
        &mut self,
        manager: Box<crate::sim::capture_manager::CaptureManagerState>,
    ) {
        let _ = self.note_names();
        self.capture_manager = Some(manager);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_capture_manager_for_test(
        &mut self,
        manager: Box<crate::sim::capture_manager::CaptureManagerState>,
    ) {
        self.install_capture_manager(manager);
    }

    pub(crate) fn clear_capture_manager(&mut self) {
        let _ = self.note_names();
        self.capture_manager = None;
    }

    pub fn spawn_manager(&self) -> Option<&crate::sim::spawn_manager::SpawnManagerState> {
        self.spawn_manager.as_deref()
    }

    pub(crate) fn spawn_manager_mut(
        &mut self,
    ) -> Option<&mut crate::sim::spawn_manager::SpawnManagerState> {
        let _ = self.note_names();
        self.spawn_manager.as_deref_mut()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn spawn_manager_mut_for_test(
        &mut self,
    ) -> Option<&mut crate::sim::spawn_manager::SpawnManagerState> {
        self.spawn_manager_mut()
    }

    pub(crate) fn install_spawn_manager(
        &mut self,
        manager: Box<crate::sim::spawn_manager::SpawnManagerState>,
    ) {
        let _ = self.note_names();
        self.spawn_manager = Some(manager);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_spawn_manager_for_test(
        &mut self,
        manager: Box<crate::sim::spawn_manager::SpawnManagerState>,
    ) {
        self.install_spawn_manager(manager);
    }

    pub(crate) fn clear_spawn_manager(&mut self) {
        let _ = self.note_names();
        self.spawn_manager = None;
    }

    pub fn cloak(&self) -> Option<&CloakRuntime> {
        self.cloak.as_deref()
    }

    pub(crate) fn cloak_mut(&mut self) -> Option<&mut CloakRuntime> {
        self.cloak.as_deref_mut()
    }

    pub(crate) fn install_cloak(&mut self, cloak: Option<Box<CloakRuntime>>) {
        let _ = self.note_names();
        self.cloak = cloak;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn take_cloak(&mut self) -> Option<Box<CloakRuntime>> {
        let _ = self.note_names();
        self.cloak.take()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_cloak_for_test(&mut self, cloak: Option<Box<CloakRuntime>>) {
        let _ = self.note_names();
        self.cloak = cloak;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn cloak_mut_for_test(&mut self) -> Option<&mut CloakRuntime> {
        let _ = self.note_names();
        self.cloak.as_deref_mut()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn cloak_or_insert_for_test(&mut self, current_frame: i32) -> &mut CloakRuntime {
        let _ = self.note_names();
        self.cloak
            .get_or_insert_with(|| Box::new(CloakRuntime::new(current_frame)))
    }

    pub fn miner(&self) -> Option<&Miner> {
        self.miner.as_deref()
    }

    pub(crate) fn miner_mut(&mut self) -> Option<&mut Miner> {
        self.miner.as_deref_mut()
    }

    pub(crate) fn install_miner(&mut self, miner: Box<Miner>) {
        let _ = self.note_names();
        self.miner = Some(miner);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_miner_for_test(&mut self, miner: Box<Miner>) {
        self.install_miner(miner);
    }

    pub(crate) fn clear_miner(&mut self) {
        let _ = self.note_names();
        self.miner = None;
    }

    pub const fn is_voxel(&self) -> bool {
        self.is_voxel
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_is_voxel_for_test(&mut self, is_voxel: bool) {
        self.is_voxel = is_voxel;
    }

    pub const fn category(&self) -> EntityCategory {
        self.category
    }

    pub(crate) fn native_unique_id(&self) -> i32 {
        self.seldom.native_unique_id
    }

    pub fn techno_ctor_random_word(&self) -> u16 {
        self.seldom.techno_ctor_random_word
    }

    pub fn object_group(&self) -> i32 {
        self.seldom.object_group
    }

    pub fn control_group(&self) -> i32 {
        match self.seldom.local_control_group {
            Some(group) => group,
            None => self.seldom.object_group,
        }
    }

    pub(crate) fn assign_object_group(&mut self, group: i32) {
        self.seldom.object_group = group;
        self.seldom.local_control_group = None;
    }

    pub(crate) fn assign_local_control_group(&mut self, group: i32) {
        self.seldom.local_control_group = Some(group);
    }

    pub(crate) fn object_group_copy(&self) -> ObjectGroupCopy {
        ObjectGroupCopy {
            object_group: self.seldom.object_group,
            local_control_group: self.seldom.local_control_group,
        }
    }

    pub(crate) fn assign_object_group_copy(&mut self, copy: ObjectGroupCopy) {
        self.seldom.object_group = copy.object_group;
        self.seldom.local_control_group = copy.local_control_group;
    }

    pub(crate) fn unit_follower(&self) -> Option<u64> {
        self.seldom.unit_follower
    }

    pub(crate) fn is_unit_follower(&self) -> bool {
        self.seldom.is_unit_follower
    }

    pub(crate) fn set_unit_follower(&mut self, follower: Option<u64>) {
        assert_eq!(self.category, EntityCategory::Unit);
        let _ = self.note_names();
        self.seldom.unit_follower = follower;
    }

    pub(crate) fn set_is_unit_follower(&mut self, is_follower: bool) {
        assert_eq!(self.category, EntityCategory::Unit);
        self.seldom.is_unit_follower = is_follower;
    }

    pub(crate) fn production_start_price(&self) -> i32 {
        self.seldom.production_start_price
    }

    pub(crate) fn record_production_start_price(&mut self, price: i32) {
        self.seldom.production_start_price = price;
    }
}

#[cfg(any(test, feature = "test-support"))]
impl GameEntity {
    pub fn set_object_group_for_test(&mut self, group: i32) {
        self.assign_object_group(group);
    }

    pub fn set_stable_id_for_test(&mut self, stable_id: u64) {
        self.stable_id = stable_id;
    }

    pub fn mark_nominal_survivor_for_test(&mut self) {
        self.mark_nominal_survivor();
    }

    pub(crate) fn set_native_unique_id_for_test(&mut self, native_unique_id: i32) {
        self.seldom.native_unique_id = native_unique_id;
    }

    pub(crate) fn set_techno_ctor_random_word_for_test(&mut self, word: u16) {
        self.seldom.techno_ctor_random_word = word;
    }

    pub fn set_owner_for_test(&mut self, owner: InternedId) {
        self.owner = owner;
        self.seldom.initial_owner = owner;
    }

    pub fn set_type_ref_for_test(&mut self, type_ref: InternedId) {
        self.type_ref = type_ref;
    }

    pub fn set_category_for_test(&mut self, category: EntityCategory) {
        self.category = category;
    }
}

impl GameEntity {

    pub fn foot_retarget_after_stop(&self) -> bool {
        self.seldom.foot_retarget_after_stop.get()
    }

    pub fn body_facing_current(&self, frame: u32) -> u16 {
        self.body_facing.current(frame)
    }

    pub fn body_facing_current_ares(&self, frame: u32) -> u16 {
        self.body_facing.current_ares(frame)
    }

    pub fn body_facing_byte(&self, frame: u32) -> u8 {
        (self.body_facing.current(frame) >> 8) as u8
    }

    pub(crate) fn body_facing_dir(&self, frame: u32) -> u8 {
        crate::util::direction_tables::round_facing16_to_8(self.body_facing.current(frame))
    }

    pub fn barrel_elevation(&self) -> &crate::sim::movement::FacingClass {
        &self.seldom.barrel_elevation
    }

    pub(crate) fn set_barrel_elevation(&mut self, desired: u16, frame: u32) {
        self.seldom.barrel_elevation.set(desired, frame);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_barrel_elevation_for_test(&mut self, facing: crate::sim::movement::FacingClass) {
        self.seldom.barrel_elevation = facing;
    }

    pub(crate) fn barrel_elevation_is_constructed(&self) -> bool {
        self.seldom.barrel_elevation
            == crate::sim::movement::FacingClass::new(0, BARREL_ELEVATION_ROT)
    }

    pub(crate) fn unlimbo_barrel_elevation(&mut self, fire_angle: i32, frame: u32) {
        self.seldom.barrel_elevation.snap(BARREL_LEVEL, frame);
        self.seldom
            .barrel_elevation
            .set(unlimbo_barrel_target(fire_angle), frame);
    }

    pub(crate) fn flash_base(&mut self, frames: i32) {
        if !self
            .seldom
            .disguise
            .as_ref()
            .is_some_and(|disguise| disguise.is_disguised())
        {
            self.flashing.start(frames);
        }
    }

    pub(crate) fn set_body_facing_rot(&mut self, type_rot: i32) {
        self.body_facing
            .set_rot(if self.category == EntityCategory::Infantry {
                127
            } else {
                type_rot
            });
    }

    pub fn ensure_fly_secondary_facing(&mut self) {
        let initial = self.body_facing.destination();
        let body = &self.body_facing;
        self.barrel_facing
            .get_or_insert_with(|| crate::sim::movement::FacingClass::with_rate_of(initial, body));
    }

    pub(crate) fn set_owner_from_store(
        &mut self,
        owner: InternedId,
        _: crate::sim::entity_store::OwnerChangeAuthority,
    ) {
        self.owner = owner;
    }

    pub fn miner_state(&self) -> Option<crate::sim::miner::MinerState> {
        self.miner.as_ref().map(|_| {
            crate::sim::miner::MinerState::from_cursor(self.mission.handler_state())
                .unwrap_or(crate::sim::miner::MinerState::SearchOre)
        })
    }

    pub fn is_harvester(&self) -> bool {
        self.miner.as_ref().is_some_and(|miner| {
            matches!(
                miner.kind(),
                crate::sim::miner::MinerKind::War | crate::sim::miner::MinerKind::Chrono
            )
        })
    }

    pub(crate) fn is_useless(&self) -> bool {
        self.seldom.useless
    }

    pub fn shows_production_to(&self, house: InternedId) -> bool {
        self.seldom.ares.display_production_to.contains(house)
    }

    pub fn driver_killed(&self) -> bool {
        self.seldom.ares.vehicle_driver.killed()
    }

    pub(crate) fn set_useless(&mut self, useless: bool) {
        self.seldom.useless = useless;
    }

    pub fn passive_acquire_mission(&self) -> MissionType {
        self.mission.current().known().unwrap_or(MissionType::None)
    }

    pub(in crate::sim) fn new_at_frame_from_constructor_word(
        stable_id: u64,
        native_unique_id: i32,
        rx: u16,
        ry: u16,
        z: u8,
        facing: u8,
        owner: InternedId,
        health: Health,
        type_ref: InternedId,
        category: EntityCategory,
        veterancy: u16,
        vision_range: u16,
        is_voxel: bool,
        construction_frame: u32,
        techno_ctor_random_word: u16,
    ) -> Self {

        let (init_sub_x, init_sub_y) = if category == EntityCategory::Infantry {
            crate::util::lepton::subcell_lepton_offset(Some(2))
        } else {
            (
                crate::util::lepton::CELL_CENTER_LEPTON,
                crate::util::lepton::CELL_CENTER_LEPTON,
            )
        };
        Self {
            stable_id,
            emp: Default::default(),
            stage: crate::sim::stage::StageClass::constructed(construction_frame as i32),
            position: Position::new(rx, ry, z, None, init_sub_x, init_sub_y),

            body_facing: crate::sim::movement::FacingClass::new(u16::from(facing) << 8, 0),

            turret_rotate_latch: Default::default(),
            body_frame_counter: Default::default(),
            unit_firing_counter: Default::default(),
            unit_death_counter: Default::default(),
            owner,
            health,
            estimated_health: crate::sim::estimated_health::EstimatedHealth::from_raw(
                health.current(),
            ),
            type_ref,
            category,
            veterancy: crate::sim::combat::veterancy::Veterancy::new(veterancy),
            flashing: Default::default(),
            is_voxel,
            deactivated: Default::default(),
            lifecycle: ObjectLifecycle::default(),
            in_playfield: Default::default(),
            foot_air: foot_air::FootAirState::new(stable_id),
            locomotor: None,
            navigation: NavigationState::at_frame(construction_frame),
            foot_speed: crate::sim::components::FootSpeedState::default(),
            flight_attitude: Default::default(),
            ion_blast_lift: 0,
            foot_occupation_enabled: crate::sim::movement::foot_mark::OccupationEnable::constructed(
            ),
            lift: Default::default(),
            attack_target: TarCom::default(),
            barrel_facing: None,
            turret_rotation_latch: Default::default(),
            last_fire_frame: Default::default(),
            gattling: Default::default(),
            voxel_recoil: None,
            building: {
                let mut building = Sparse::<BuildingPart>::default();
                if category == EntityCategory::Structure {
                    building.building_body = Some(Default::default());
                }
                building
            },
            building_art: Default::default(),
            unit_delivery_no_base: false,
            ares_super_weapon: None,
            ares_super_target: None,
            damage_fires: Default::default(),
            on_bridge: Default::default(),
            animation: None,
            miner: None,
            slave_manager: None,
            cloak: None,
            stealth_ability: StealthAbility::default(),
            low_bridge_tube_state: None,
            capture_manager: None,
            spawn_manager: None,
            fall: ObjectFallState::default(),
            invulnerability: None,
            airstrike_tint: Default::default(),
            temporal: Default::default(),
            being_warped_out: Some(false),
            bomb: None,
            berserk: Default::default(),
            pending_entry: Default::default(),
            mover_facts: Default::default(),
            death: crate::sim::world::TerminalLifetime::default(),
            move_sound: crate::sim::world::MoveSoundState::default(),
            crash: crate::sim::world::CrashLatch::default(),
            sinking: crate::sim::world::SinkingState::default(),
            passenger_role: Sparse::default(),
            bunker: Default::default(),
            door: crate::sim::door::DoorClass::at_frame(construction_frame),
            behind_anim: None,
            infantry: if category == EntityCategory::Infantry {
                Some(crate::sim::infantry::InfantryRuntime::new())
            } else {
                None
            },
            rocking: None,
            mission: MissionCom::at_frame(construction_frame),
            passive_scan: crate::sim::world::PassiveScan::new(construction_frame),
            mission_leaf: MissionLeafState::constructed(category, construction_frame as i32),
            produce_cash: crate::sim::credit_income::ProduceCash::new(construction_frame),
            drain: Sparse::default(),
            parasite: crate::sim::combat::parasite::FootParasite::new(construction_frame),
            cached_spatial_threat: Default::default(),
            turret_anim_frame: Default::default(),
            names_unread: NamesUnread::default(),
            seldom: Box::new(Seldom {
                tracking_facts: Default::default(),
                house_tracking_latches: Default::default(),
                #[cfg(feature = "phobos")]
                phobos_placement: Default::default(),
                #[cfg(feature = "phobos")]
                wh_anim_remaining_creation_interval: Default::default(),
                #[cfg(feature = "debug-tools")]
                debug_log: None,
                native_unique_id,
                useless: false,
                production_start_price: 0,
                ares: Sparse::default(),
                #[cfg(feature = "phobos")]
                phobos_attach_effects: Default::default(),
                #[cfg(feature = "phobos")]
                phobos_stat_multipliers: Default::default(),
                techno_ctor_random_word,
                object_group: -1,
                local_control_group: None,
                discovery: Default::default(),
                suppress_deploy_voice: Default::default(),
                barrel_elevation: crate::sim::movement::FacingClass::new(0, BARREL_ELEVATION_ROT),
                unit_follower: None,
                is_unit_follower: false,
                initial_owner: owner,
                type_facts: crate::sim::world::TypeFacts::new(category),
                crate_multipliers: Default::default(),
                sight: crate::sim::vision::SightFacts::new(vision_range),
                sight_refresh_timers: crate::sim::vision::SightRefreshTimers::at_construction(
                    construction_frame,
                ),
                selection: Default::default(),
                in_logic_vector: Default::default(),
                mission_only: Default::default(),
                on_carryall: Default::default(),
                removal_facts: Default::default(),
                kill_record: Default::default(),
                distributed_fire: Sparse::default(),
                patrol_post: Default::default(),
                drop_credit: Default::default(),
                setter_force_reassign: Default::default(),
                chrono_warp_delay: Default::default(),
                turret_selection: gunner::TurretSelection::constructed(),
                radio_contacts: Sparse::default(),
                tether: crate::sim::radio::Tether::default(),
                ai_sell_repair: Default::default(),

                rearm_timer: crate::sim::combat::rof::RearmTimer::new(construction_frame as i32),
                radar_combat_flash: crate::sim::timer::CdTimer::started(
                    construction_frame as i32,
                    0,
                ),
                weapon_burst: Default::default(),
                tesla_charger: Default::default(),
                runtime_bridge_transition: Default::default(),
                slave: Sparse::default(),
                mega_mission: Default::default(),
                disguise: Some(DisguiseRuntime::new(construction_frame)),
                spawn_owner_id: Default::default(),
                airstrike: Sparse::default(),
                mind_control: Default::default(),
                building_entry: Default::default(),
                ammo: None,
                ammo_reload_timer: crate::sim::timer::CdTimer::started(
                    construction_frame as i32,
                    0,
                ),

                sub_cell: crate::sim::movement::foot_mark::InfantrySpot::new(
                    if category == EntityCategory::Infantry {
                        Some(2)
                    } else {
                        None
                    },
                ),
                crushable_facts: Default::default(),
                native_crush_immunity: Default::default(),
                display_type_override: Default::default(),
                capture_infantry_type_index: crate::sim::world::CapturedInfantryType::constructed(),
                idle_wander: Default::default(),
                nominal_survivor: false,
                deploy_attachment: Default::default(),
                mcv_deploy_pending: Default::default(),
                foot_retarget_after_stop: Default::default(),
                suspended_attack_target: Default::default(),
                base_defense_response: BaseDefenseResponseState::default(),
                spark_particle_system: Sparse::default(),
                fire_particle_system: Sparse::default(),
                railgun_particle_system: Sparse::default(),
                damage_smoke_system_id: Sparse::default(),
                transport_unload_keep_count: Default::default(),
                limpets: Default::default(),
                web: Default::default(),
                #[cfg(feature = "phobos")]
                shield: None,
            }),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn new_at_frame_for_test(
        stable_id: u64,
        rx: u16,
        ry: u16,
        z: u8,
        facing: u8,
        owner: InternedId,
        health: Health,
        type_ref: InternedId,
        category: EntityCategory,
        veterancy: u16,
        vision_range: u16,
        is_voxel: bool,
        construction_frame: u32,
    ) -> Self {
        Self::new_at_frame_from_constructor_word(
            stable_id,
            0,
            rx,
            ry,
            z,
            facing,
            owner,
            health,
            type_ref,
            category,
            veterancy,
            vision_range,
            is_voxel,
            construction_frame,
            0,
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn new_at_frame_zero_for_test(
        stable_id: u64,
        rx: u16,
        ry: u16,
        z: u8,
        facing: u8,
        owner: InternedId,
        health: Health,
        type_ref: InternedId,
        category: EntityCategory,
        veterancy: u16,
        vision_range: u16,
        is_voxel: bool,
    ) -> Self {
        Self::new_at_frame_for_test(
            stable_id,
            rx,
            ry,
            z,
            facing,
            owner,
            health,
            type_ref,
            category,
            veterancy,
            vision_range,
            is_voxel,
            0,
        )
    }

    pub fn is_falling_down(&self) -> bool {
        self.fall.falling()
    }

    pub(crate) fn was_dropped_as_bomb(&self) -> bool {
        self.fall.dropped_as_bomb()
    }

    pub(crate) fn fall_rate(&self) -> i32 {
        self.fall.rate()
    }

    pub(crate) fn is_parachuted(&self) -> bool {
        self.fall.parachuted()
    }

    pub(crate) fn set_attached_anim_flag(&mut self, attached: bool) {
        self.fall.set_attached_anim_flag(attached);
    }

    pub fn parachute_animation(&self) -> Option<u64> {
        self.fall.parachute_animation()
    }

    pub(in crate::sim) fn hold_parachute_animation(
        &mut self,
        animation: u64,
        _: crate::sim::entity_store::AnimHolderAuthority,
    ) {
        self.fall.set_parachute_animation(Some(animation));
    }

    pub(crate) fn clear_parachute_animation(&mut self) {
        self.fall.set_parachute_animation(None);
    }

    pub(crate) fn parachute_animation_expired(&mut self, animation: u64) {
        self.fall.parachute_animation_expired(animation);
    }

    pub(crate) fn note_names(&mut self) -> NameNote {
        self.names_unread.0 = true;
        NameNote(())
    }

    pub(crate) fn take_names_unread(
        &mut self,
        _: crate::sim::entity_store::UnreadNamesAuthority,
    ) -> bool {
        std::mem::replace(&mut self.names_unread.0, false)
    }

    pub(crate) fn held_anims(&self) -> impl Iterator<Item = u64> + '_ {
        [
            self.parachute_animation(),
            self.emp_sparkle(),
            self.parasite.class().and_then(|class| class.grapple_anim()),
        ]
        .into_iter()
        .flatten()
        .chain(self.attached_effect_anims())
    }

    pub(crate) fn attached_anim_expired(&mut self, animation: u64) {
        self.expire_behind_anim(animation);
        self.drain.expire_anim(animation);
        self.seldom.mind_control.anim_pointer_expired(animation);
        self.expire_deploy_anim(animation);
        self.parachute_animation_expired(animation);
    }

    pub(crate) fn begin_parachute_fall(&mut self, z: i32) {
        self.position.put_z(z);
        self.fall.begin_fall();
    }

    pub(crate) fn begin_bomb_fall(&mut self) {
        self.fall.begin_bomb();
    }

    pub(crate) fn mark_parachuted_bomb(&mut self) {
        self.fall.mark_bomb();
    }

    pub(crate) fn drop_parachute_as_bomb(&mut self) {
        self.fall.drop_parachute_as_bomb();
    }

    pub(crate) fn finish_fall(&mut self) {
        self.fall.finish();
    }

    pub(crate) fn observe_falling_edge(&mut self) -> bool {
        self.fall.observe_falling_edge()
    }

    pub(crate) fn falling_edge_pending(&self) -> bool {
        self.fall.falling_edge_pending()
    }

    pub(crate) fn advance_fall_rate(
        &mut self,
        parachute_cap: i32,
        free_fall_cap: i32,
        object: Option<&crate::rules::object_type::ObjectType>,
        ares: bool,
        ares_form: bool,
    ) {
        if ares && let Some(object) = object {
            self.fall.advance_techno_rate(
                object.techno_combat().fall_rate(),
                [parachute_cap, free_fall_cap],
            );
            return;
        }
        self.fall
            .advance_rate(parachute_cap, free_fall_cap, ares_form);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_falling_down_for_test(&mut self, falling: bool) {
        self.fall.set_falling_for_test(falling);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_fall_rate_for_test(&mut self, rate: i32) {
        self.fall.set_rate_for_test(rate);
    }

    #[cfg(test)]
    pub fn mark_live_contact_with(&mut self, other_stable_id: u64) {
        let note = self.note_names();
        self.seldom.radio_contacts.admit(other_stable_id, note);
    }

    pub fn has_live_contact_with(&self, other_stable_id: u64) -> bool {
        self.seldom.radio_contacts.contains(other_stable_id)
    }

    pub fn clear_live_contact_with(&mut self, other_stable_id: u64) {
        self.seldom.radio_contacts.remove(other_stable_id);
    }

    pub fn movement_layer_or_ground(&self) -> crate::sim::movement::locomotor::MovementLayer {
        self.locomotor.as_ref().map_or(
            crate::sim::movement::locomotor::MovementLayer::Ground,
            |l| l.layer(),
        )
    }

    #[cfg(any(test, feature = "test-support"))]

    pub fn test_default(stable_id: u64, type_ref: &str, owner: &str, rx: u16, ry: u16) -> Self {
        Self::test_default_of_category(stable_id, type_ref, owner, rx, ry, EntityCategory::Unit)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_default_of_category(
        stable_id: u64,
        type_ref: &str,
        owner: &str,
        rx: u16,
        ry: u16,
        category: EntityCategory,
    ) -> Self {
        Self::new_at_frame_zero_for_test(
            stable_id,
            rx,
            ry,
            0,
            0,
            crate::sim::intern::test_intern(owner),
            Health::new(100),
            crate::sim::intern::test_intern(type_ref),
            category,
            0,
            5,
            true,
        )
    }

    pub fn is_alive(&self) -> bool {
        self.health.current() > 0
    }

    pub(crate) fn live_particles(&self) -> crate::sim::combat::rof::LiveParticles {
        crate::sim::combat::rof::LiveParticles {
            spark: self.seldom.spark_particle_system.system().is_some(),
            fire: self.seldom.fire_particle_system.system().is_some(),
            railgun: self.seldom.railgun_particle_system.system().is_some(),
        }
    }

    pub(crate) fn release_fire_particle_system(&mut self) {
        self.seldom.fire_particle_system.forget();
    }

    pub(crate) fn is_live_on_map(&self) -> bool {
        self.lifecycle.object_alive()
            && self.lifecycle.cell_marked()
            && !self.lifecycle.in_limbo()
            && self.is_alive()
    }

    pub(crate) fn reachable_in_cell_list(&self) -> bool {
        self.is_alive()
            && !self.death.is_dying()
            && !self.lifecycle.in_limbo()
            && self.lifecycle.object_alive()
    }

    pub(crate) fn settle_sleep(&mut self, owed: u32) {
        self.mission.add_owed_ai_visits(owed);
    }

    pub fn is_object_alive(&self) -> bool {
        self.lifecycle.object_alive()
    }

    pub fn in_limbo(&self) -> bool {
        self.lifecycle.in_limbo()
    }

    pub fn is_active(&self) -> bool {
        self.lifecycle.object_alive() && !self.death.is_dying()
    }

    pub fn is_ai_alive(&self) -> bool {
        self.is_active() && (self.health.current() > 0 || self.crash.is_crashing())
    }

    pub(crate) fn mission_handler_due(&self, now: u32) -> bool {
        self.is_active() && self.mission.dispatch_timer().due(now) && self.health.current() > 0
    }

    pub fn is_deployed(&self) -> bool {
        if self.category == EntityCategory::Infantry {
            self.infantry_deploy_doing()
        } else {
            self.mission_leaf.as_unit().is_some_and(|leaf| {
                leaf.deployed() != 0
                    || leaf.deploy_begin_active() != 0
                    || leaf.deploy_reverse_active() != 0
            })
        }
    }

    pub fn is_fully_deployed(&self) -> bool {
        if self.category == EntityCategory::Infantry {
            self.mission_leaf
                .as_infantry()
                .is_some_and(|leaf| (28..=30).contains(&leaf.doing()))
        } else {
            self.mission_leaf
                .as_unit()
                .is_some_and(|leaf| leaf.deployed() != 0)
        }
    }

    pub fn infantry_deploy_doing(&self) -> bool {
        self.category == EntityCategory::Infantry
            && self
                .mission_leaf
                .as_infantry()
                .is_some_and(|leaf| (27..=30).contains(&leaf.doing()))
    }

    pub(crate) fn native_crush_immunity(&self) -> u8 {
        self.seldom.native_crush_immunity.get()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_infantry_deploy_crush_immunity(&mut self, raw: u8) {
        assert_eq!(self.category, EntityCategory::Infantry);
        self.seldom.native_crush_immunity = crate::sim::deploy::CrushImmunity::from_raw(raw);
    }

    pub(crate) fn constructing_or_selling(&self) -> bool {
        matches!(
            self.mission.effective().known(),
            Some(MissionType::Construction | MissionType::Selling)
        )
    }

    pub fn in_construction_bstate(&self) -> bool {
        self.building
            .building_body
            .as_ref()
            .is_some_and(|body| body.state() == 0)
    }

    pub fn in_active_bstate(&self) -> bool {
        self.building
            .building_body
            .as_ref()
            .is_some_and(|body| body.state() == 2)
    }

    pub(crate) fn building_health_sample_changes(&self) -> bool {
        self.category == EntityCategory::Structure
            && self
                .building
                .building_power_health_sample
                .differs(self.health.current())
    }

    pub fn sample_building_health_for_power(&mut self) -> bool {
        self.category == EntityCategory::Structure
            && self
                .building
                .building_power_health_sample
                .sample(self.health.current())
    }

    pub(crate) fn reset_building_health_sample_at_unlimbo(&mut self) {
        if self.category == EntityCategory::Structure {
            self.building.building_power_health_sample.reset();
        }
    }

    pub fn building_power_health_sample(&self) -> Option<i32> {
        (self.category == EntityCategory::Structure)
            .then_some(self.building.building_power_health_sample.get())
    }

    pub(crate) fn hash_building_health_sample(&self, hasher: &mut impl std::hash::Hasher) {
        if let Some(sample) = self.building_power_health_sample() {
            use std::hash::Hash;
            sample.hash(hasher);
        }
    }

    pub(crate) fn hash_capture_infantry_type(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.seldom.capture_infantry_type_index.get().hash(hasher);
        if self.seldom.ares.vehicle_driver != Default::default() {
            b"ares-vehicle-driver-v1".hash(hasher);
            self.seldom.ares.vehicle_driver.hash(hasher);
        }
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;

    #[test]
    fn ares_reload_adds_the_type_amounts() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[VehicleTypes]\n0=MTNK\n1=DRAIN\n[MTNK]\nAmmo=5\nReload=10\nReloadAmount=2\n\
             EmptyReloadAmount=4\n[DRAIN]\nAmmo=5\nReload=10\nReloadAmount=-3\n",
            ))
            .unwrap();
        let reload = |name: &str, from: i32| {
            let object = rules.object(name).unwrap();
            let mut entity = GameEntity::test_default(1, name, "Americans", 10, 20);
            let mut ammo = TechnoAmmo::new(5);
            ammo.set_current_for_test(from);
            entity.install_ammo_for_test(Some(ammo));
            entity.reload_techno_ammo(object, 0, rules.ares());
            entity.ammo().unwrap().current()
        };
        assert_eq!(
            (reload("MTNK", 0), reload("MTNK", 1), reload("MTNK", 4)),
            (4, 3, 5)
        );
        assert_eq!((reload("DRAIN", 4), reload("DRAIN", 2)), (1, 0));
    }

    #[test]
    fn reload_duration_divides_by_pip_wrap_without_overflow() {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[VehicleTypes]\n0=ODD\n1=WRAP\n\
                 [ODD]\nAmmo=5\nReload=10\nReloadIncrement=1\nPipWrap=-1\n\
                 [WRAP]\nAmmo=9\nReload=10\nReloadIncrement=1\nPipWrap=2\n",
            ))
            .unwrap();
        let duration = |name: &str, current: i32| {
            let mut entity = GameEntity::test_default(1, name, "Americans", 10, 20);
            let mut ammo = TechnoAmmo::new(5);
            ammo.set_current_for_test(current);
            entity.install_ammo_for_test(Some(ammo));
            entity.start_reloading_ammo(rules.object(name).unwrap(), 0);
            entity.seldom.ammo_reload_timer.remaining(0)
        };

        assert_eq!(duration("ODD", i32::MIN), 10);

        assert_eq!(duration("WRAP", -7), 19);
    }

    #[test]
    fn live_contacts_are_per_entity_and_idempotent() {
        let mut contacted = GameEntity::test_default(1, "MTNK", "Americans", 30, 40);
        let unrelated = GameEntity::test_default(2, "MTNK", "Americans", 31, 40);

        contacted.mark_live_contact_with(100);
        contacted.mark_live_contact_with(100);

        assert_eq!(contacted.seldom.radio_contacts.len(), 1);
        assert!(contacted.has_live_contact_with(100));
        assert!(!unrelated.has_live_contact_with(100));

        contacted.clear_live_contact_with(100);
        assert!(!contacted.has_live_contact_with(100));
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod lifecycle_tests {
    use super::*;

    #[test]
    fn lifecycle_authority_state_axes_are_independent() {
        let mut e = GameEntity::test_default(1, "E1", "Americans", 3, 3);
        assert_eq!(e.lifecycle, ObjectLifecycle::default());
        assert!(!e.seldom.in_logic_vector.is_member());
        assert!(!e.seldom.removal_facts.dirty_rect_eligible());
        assert!(!e.seldom.kill_record.is_recorded());

        for bits in 0u8..64 {
            e.lifecycle.set_object_alive_for_test(bits & 0b00_0001 != 0);
            e.lifecycle.set_in_limbo_for_test(bits & 0b00_0010 != 0);
            e.lifecycle.set_cell_marked_for_test(bits & 0b00_0100 != 0);
            e.seldom.in_logic_vector.set_for_test(bits & 0b00_1000 != 0);
            e.death.set_dying_for_test(bits & 0b01_0000 != 0);
            e.health
                .set_for_test(if bits & 0b10_0000 != 0 { 1 } else { 0 });

            assert_eq!(e.is_object_alive(), bits & 0b00_0001 != 0);
            assert_eq!(e.lifecycle.in_limbo(), bits & 0b00_0010 != 0);
            assert_eq!(e.lifecycle.cell_marked(), bits & 0b00_0100 != 0);
            assert_eq!(e.seldom.in_logic_vector.is_member(), bits & 0b00_1000 != 0);
            assert_eq!(e.death.is_dying(), bits & 0b01_0000 != 0);
            assert_eq!(e.is_alive(), bits & 0b10_0000 != 0);
            assert_eq!(
                e.is_active(),
                e.lifecycle.object_alive() && !e.death.is_dying(),
            );
        }
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod mission_shadow_tests {
    use super::*;
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};

    #[test]
    fn mission_round_trips_through_serde() {

        let mut e = GameEntity::test_default(1, "E1", "Americans", 3, 3);
        e.mission.apply_test_fixture(MissionTestFixture {
            current: MissionId::from_known(MissionType::Attack),
            suspended: MissionId::NONE,
            queued: MissionId::from_known(MissionType::Guard),
            movement_bypass_latch: 0,
            handler_state: 0,
            mission_start_frame: 0,
            ai_counter: 99,
            dispatch_timer: MissionDispatchTimer::at_frame(0),
        });
        let json = serde_json::to_string(&e).expect("serialize entity");
        assert!(
            json.contains("mission"),
            "mission must round-trip — present in serialized form"
        );
        let restored: GameEntity = serde_json::from_str(&json).expect("deserialize entity");
        assert_eq!(
            restored.mission.current(),
            MissionId::from_known(MissionType::Attack)
        );
        assert_eq!(
            restored.mission.queued(),
            MissionId::from_known(MissionType::Guard)
        );
        assert_eq!(restored.mission.ai_counter(), 99);
    }
}

#[cfg(feature = "phobos")]
impl GameEntity {

    pub fn phobos_attach_effects(&self) -> &crate::sim::attach_effect::AttachEffectList {
        &self.seldom.phobos_attach_effects
    }

    pub(crate) fn phobos_attach_effects_mut(
        &mut self,
    ) -> &mut crate::sim::attach_effect::AttachEffectList {
        &mut self.seldom.phobos_attach_effects
    }

    pub(crate) fn phobos_stat_multipliers(
        &self,
    ) -> &crate::sim::attach_effect::PhobosStatMultipliers {
        &self.seldom.phobos_stat_multipliers
    }

    pub(crate) fn recalculate_phobos_stat_multipliers(
        &mut self,
        effects: &[crate::rules::attach_effect::AttachEffectType],
    ) {
        self.seldom.phobos_stat_multipliers =
            self.seldom.phobos_attach_effects.stat_multipliers(effects);
    }

    pub(crate) fn hash_phobos_attach_effects<H: std::hash::Hasher>(&self, hasher: &mut H) {
        use std::hash::Hash;
        if !self.seldom.phobos_attach_effects.is_empty() {
            b"phobos-attach-effects-v1".hash(hasher);
            self.seldom.phobos_attach_effects.hash(hasher);
        }
    }
}

impl GameEntity {

    pub(crate) fn phobos_speed_multiplier(&self) -> f64 {
        #[cfg(feature = "phobos")]
        {
            self.seldom.phobos_stat_multipliers.speed
        }
        #[cfg(not(feature = "phobos"))]
        {
            1.0
        }
    }

    pub(crate) fn phobos_armor_multiplier(&self) -> f64 {
        #[cfg(feature = "phobos")]
        {
            self.seldom.phobos_stat_multipliers.armor
        }
        #[cfg(not(feature = "phobos"))]
        {
            1.0
        }
    }

    pub(crate) fn phobos_rof_multiplier(&self) -> f64 {
        #[cfg(feature = "phobos")]
        {
            self.seldom.phobos_stat_multipliers.rof
        }
        #[cfg(not(feature = "phobos"))]
        {
            1.0
        }
    }

    pub(crate) fn phobos_firepower_multiplier(&self) -> f64 {
        #[cfg(feature = "phobos")]
        {
            self.seldom.phobos_stat_multipliers.firepower
        }
        #[cfg(not(feature = "phobos"))]
        {
            1.0
        }
    }

    pub(crate) fn phobos_cloakable(&self) -> bool {
        #[cfg(feature = "phobos")]
        {
            self.seldom.phobos_stat_multipliers.cloakable
        }
        #[cfg(not(feature = "phobos"))]
        {
            false
        }
    }

    pub(crate) fn phobos_force_decloak(&self) -> bool {
        #[cfg(feature = "phobos")]
        {
            self.seldom.phobos_stat_multipliers.force_decloak
        }
        #[cfg(not(feature = "phobos"))]
        {
            false
        }
    }

    pub(crate) fn phobos_unkillable(&self) -> bool {
        #[cfg(feature = "phobos")]
        {
            self.seldom.phobos_stat_multipliers.unkillable
        }
        #[cfg(not(feature = "phobos"))]
        {
            false
        }
    }
}
