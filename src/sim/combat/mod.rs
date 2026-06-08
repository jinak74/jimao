pub mod aim_coord;
mod airburst;
mod ares_warhead_effects;
mod attack_target;
pub(crate) mod base_defense_response;
pub mod burst;
pub(crate) mod cell_spread;
pub(crate) mod combat_aoe;
pub(crate) mod combat_targeting;
pub mod combat_weapon;
#[cfg(feature = "phobos")]
pub(crate) mod crit;
#[cfg(all(test, tests_sim_combat_a_c, feature = "phobos"))]
mod crit_tests;
pub(crate) mod damage;
mod death_plan;
pub(crate) mod destruction_effects;
pub(crate) mod detonation_anim;
mod effects;
pub mod electric_bolt;
pub mod fire_coord;
pub mod fire_error;
pub(crate) mod fire_error_world;
pub mod gattling;
pub(crate) mod greatest_threat;
pub mod in_range;
pub(crate) mod inviso_scatter;
pub mod laser;
pub mod line_of_fire;
mod object_health;
pub(crate) mod parasite;
#[cfg(feature = "phobos")]
mod phobos_airburst;
mod projectile_delivery;
pub mod radiation_beam;
pub(crate) mod railgun;
mod receiver_call;
mod receiver_health;
mod record_kill;
pub(crate) mod rof;
mod shrapnel;
pub mod smudge_dispatch;
mod techno_death;
mod threat_mask;
pub(crate) use threat_mask::quarry_mask;
mod threat_posed;
pub(crate) mod threat_range;
mod unit_damage_response;
pub mod veterancy;
pub mod world_fire;
pub(crate) mod world_receiver;

#[cfg(test)]
pub(crate) mod receiver_fixture;

#[cfg(all(test, tests_sim_combat_a_c))]
mod aegis_launch_tests;
#[cfg(all(test, tests_sim_combat_a_c, feature = "phobos"))]
mod airstrike_target_tests;
#[cfg(all(test, tests_sim_combat_a_c))]
mod ares_armor_tests;
#[cfg(all(test, tests_sim_combat_a_c))]
mod ares_cliff_tests;
#[cfg(all(test, tests_sim_combat_a_c))]
mod ares_warhead_combat_tests;
#[cfg(all(test, tests_sim_combat_a_c))]
mod ares_warhead_effects_tests;
#[cfg(all(test, tests_sim_combat_a_c))]
mod bridge_cluster_tests;
#[cfg(all(test, tests_sim_combat_a_c))]
mod bridge_launch_tests;
#[cfg(all(test, tests_sim_combat_a_c))]
mod bridge_live_chain_tests;
#[cfg(all(test, tests_sim_combat_a_c))]
mod combat_cloak_damage_tests;
#[cfg(all(test, tests_sim_combat_a_c))]
mod combat_cloak_fire_tests;
#[cfg(all(test, any(tests_sim_combat_a_c, tests_sim_combat_d_z)))]
mod combat_tests;
#[cfg(all(test, tests_sim_combat_a_c))]
mod combat_turret_facing_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod electric_bolt_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod fire_particles_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod fireat_launch_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod garrison_oracle_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod homing_shipyard_tests;

#[cfg(all(test, tests_sim_combat_d_z, not(feature = "phobos")))]
mod ifv_fireat_tests;

#[cfg(all(test, any(tests_sim_combat_d_z, tests_sim_combat_a_c)))]
mod impact_height_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod laser_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod mirage_disguise_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod open_topped_fire_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod prone_damage_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod radiation_beam_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod railgun_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod record_kill_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod screen_shake_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod shrapnel_chain_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod ts_web_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod unit_damage_response_tests;
#[cfg(all(test, tests_sim_combat_d_z))]
mod walk_attack_tests;

pub use attack_target::object_distance_to;
pub use attack_target::{TarCom, TargetKind};
pub(crate) use attack_target::{resolve_target_coords, target_present};
pub(crate) use combat_targeting::build_attacker_snapshot;
pub(crate) use detonation_anim::projectile_impact_cell;
pub(crate) use effects::DeathEffects;
pub use effects::{
    AresUnitLost, CombatLightRequest, ExplosionEffect, ScreenShakeUpdate, SmudgeSpawnRequest,
    TiberiumReductionRequest, UnderAttackEvent, UnderAttackLine, UnitLostEvent,
};
pub use in_range::can_fire_at_target;
pub use in_range::{MaplessTarget, can_fire_at_target_in_query, mapless_in_range};
pub use object_health::{Health, health_category};
pub(crate) use projectile_delivery::{FiredBullet, admit_fired_bullet, admit_techno_fired_bullet};
pub(crate) use receiver_call::{
    BaseDefenseResponseCallSite, EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags,
};
#[cfg(feature = "phobos")]
pub(crate) use receiver_call::receiver_divisors;
pub use receiver_call::{DamageWriteback, TerrainDamageEvent};
pub(crate) use receiver_health::BerserkState;
pub(crate) use record_kill::{KillCallback, KillRecord, KillSource};
pub use techno_death::FatalLifecycleStage;
pub(crate) use techno_death::{
    death_announcement_event, death_arm_explodes, death_weapon_detonation, select_death_sound,
};
pub(crate) use threat_posed::live_threat_posed;

pub use threat_range::ScanMission;
pub(crate) use world_fire::estimated_damage_on;

use attack_target::{attack_world_z_leptons, cell_center_coords, target_coords};
use projectile_delivery::{
    ProjectileDelivery, bullet_type, classify_projectile_delivery, projectile_arm_delay,
};
#[cfg(feature = "phobos")]
use receiver_call::resolve_receive_damage_with_input;
use receiver_call::{
    BuildingReceivePrelude, ResolvedReceiveDamage, apply_building_receive_prelude,
    area_near_center_ic_isolation_armed, near_center_ic_isolation_armed,
    postmortem_duration_for_event, receiver_anger_delta, resolve_receive_damage,
};
use shrapnel::emit_projectile_shrapnel;
use techno_death::{ConcreteDeathSmudgePlan, throw_debris_for_death};

#[cfg(any(test, feature = "test-support"))]
pub use attack_target::{
    install_cell_attack_target_for_test, install_entity_attack_target_for_test,
};
#[cfg(any(test, feature = "test-support"))]
use destruction_effects::building_center_smudge_request;
#[cfg(any(test, feature = "test-support"))]
use detonation_anim::impact_z_byte;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use effects::ReceiverStageTrace;
#[cfg(any(test, feature = "test-support"))]
use effects::tiberium_reduction_amount;
#[cfg(any(test, feature = "test-support"))]
use receiver_call::infantry_prone_raw_damage;
#[cfg(test)]
pub(crate) use receiver_fixture::{
    BaseDefenseResponseTraceEntry, FixtureTrace, commit_area_damage_receivers,
    commit_damage_events, emit_projectile_detonations, handle_entity_deaths, resolve_attacker_fire,
    tick_combat, tick_combat_with_fog, tick_combat_with_fog_and_main_rng,
};
#[cfg(any(test, feature = "test-support"))]
use techno_death::fire_death_weapon_payload;

use std::collections::BTreeSet;

use self::combat_targeting::{AttackerSnapshot, GarrisonSnapshot};
use self::combat_weapon::WeaponSlot;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::animation_sequence::SequenceSet;
use crate::rules::object_type::ObjectType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::{HouseCostFactors, RuleSet};
use crate::rules::warhead_type::WarheadType;
use crate::rules::weapon_type::WeaponType;
use crate::sim::bridge_state::BridgeDamageEvent;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_state::HouseState;
use crate::sim::house_strategy::update_anger_nodes;
use crate::sim::infantry;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::mission::authority::queue_entity_mission_deferred;
use crate::sim::mission::concrete_effects::represented_assign_target;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::ground_pose::object_world_z_leptons;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::overlay_grid::OverlayGrid;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::overlay_grid::WallMutation;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::power_system::PowerState;
use crate::sim::projectile::{
    ProjectileCollisionPolicy, ProjectileCoord, ProjectileDetonation, ProjectileGuidance,
    ProjectilePayload, ProjectileSpawn, ProjectileTarget, ProjectileTrajectory,
    ProjectileVisualState, SpecialDetonationAction, SpecialDetonationFlags,
    SpecialDetonationTarget, TargetExpiryPolicy, projectile_next_cluster_coord,
    projectile_random_shrapnel_cell, projectile_shrapnel_count,
    projectile_special_detonation_action,
};
use crate::sim::rng::SimRng;
use crate::sim::terrain_object::TerrainAreaReceiveResult;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::terrain_object::TerrainAreaState;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::vision::FogState;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::FireOriginSnapshot;
use crate::sim::world::{SimFireEvent, SimSoundEvent, Simulation};
use crate::util::fixed_math::SimFixed;
use crate::util::lepton::LEPTONS_PER_LEVEL;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits, X87Chop53};

use super::game_entity::GameEntity;
#[cfg(any(test, feature = "test-support"))]
use super::occupancy::OccupancyGrid;
pub(crate) use projectile_delivery::ares_inviso_obstacle;
pub(crate) use projectile_delivery::ares_shrapnel_flak_placement;
pub(crate) use techno_death::building_death_announcement;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnitFacingUpdate {
    pub entity_id: u64,

    pub turret_destination: Option<u16>,

    pub turret_spins: bool,

    pub hull_destination: Option<u16>,

    pub turret_destination_is_idle_return: bool,
}

impl UnitFacingUpdate {
    fn from_facing_update(
        entity_id: u64,
        update: crate::sim::movement::turret::FacingUpdate,
    ) -> Self {
        Self {
            entity_id,
            turret_destination: update.turret_destination,
            turret_spins: update.turret_spins,
            hull_destination: update.hull_destination,
            turret_destination_is_idle_return: update.turret_destination_is_idle_return,
        }
    }
}

pub(crate) fn vehicle_like(
    class: EntityCategory,
    non_vehicle: bool,
    is_1x1_with_undeploy: bool,
    low_flying: impl FnOnce() -> bool,
) -> bool {
    match class {
        EntityCategory::Unit => !non_vehicle,
        EntityCategory::Structure => is_1x1_with_undeploy,
        EntityCategory::Aircraft => low_flying(),
        EntityCategory::Infantry => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildingShot {

    Mission { weapon: i32, target: TargetKind },

    Delayed {
        slot: combat_weapon::WeaponSlot,
        target: TargetKind,
    },
}

impl BuildingShot {
    pub(crate) fn target(self) -> TargetKind {
        match self {
            Self::Mission { target, .. } | Self::Delayed { target, .. } => target,
        }
    }
}

#[cfg(test)]
pub struct CombatTickResult {

    pub(crate) fixture_anims: Vec<receiver_fixture::ConstructedAnimObservation>,

    pub projectile_spawns: Vec<ProjectileSpawn>,
    pub(crate) consequences: crate::sim::world::damage_consequences::DamageConsequences,
}

#[derive(Default)]
pub(crate) struct CombatEmit {

    pub(crate) effects: DeathEffects,

    pub(crate) damage_events: Vec<combat_aoe::AreaDamageReceiver>,
    pub(crate) remove_attack: Vec<u64>,
    pub(crate) fire_events: Vec<SimFireEvent>,

    pub(crate) spawn_target_updates: Vec<(u64, TargetKind)>,

    pub(crate) drain_links: Vec<(u64, u64)>,
}

pub(crate) struct LogicProjectileCommit {
    pub(crate) effects: DeathEffects,
    pub(crate) under_attack_events: Vec<UnderAttackEvent>,
}

#[cfg(feature = "phobos")]
pub(crate) fn health_in_threshold(health: i32, strength: i32, above: f64, below: f64) -> bool {
    if health == 0 && strength == 0 {
        return true;
    }
    let ratio = f64::from(health) / f64::from(strength);
    (if ratio > 0.0 {
        ratio > above
    } else {
        ratio >= above
    }) && ratio <= below
}

#[cfg(feature = "phobos")]
pub fn can_target_house(
    flags: crate::rules::phobos_shields::AffectedHouse,
    source: InternedId,
    target: InternedId,
    houses: &crate::sim::houses::Houses,
    alliances: &HouseAlliances,
    interner: &StringInterner,
) -> bool {
    use crate::rules::phobos_shields::AffectedHouse;
    if flags == AffectedHouse::ALL {
        return true;
    }
    if source == target {
        return flags.contains(AffectedHouse::OWNER);
    }
    if houses
        .get(&target)
        .is_some_and(|house| house.multiplay_passive())
        && flags.contains(AffectedHouse::NEUTRAL)
    {
        return true;
    }
    if alliances.is_allied(interner, source, target) {
        flags.contains(AffectedHouse::ALLIES)
    } else {
        flags.contains(AffectedHouse::ENEMIES)
    }
}
