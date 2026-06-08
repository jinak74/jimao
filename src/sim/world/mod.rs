pub(crate) mod authored_load_host;
mod bounce_terrain;
pub mod bridge_orchestrator;
#[cfg(any(test, feature = "test-support"))]
pub mod bridge_test_evidence;
mod building_after_destruction;

#[cfg(all(test, tests_sim_world_a_b))]
mod building_after_destruction_tests;
pub(crate) mod building_anim;
mod building_scatter;
mod building_upgrade_art;
mod camera_home;
mod cell_content;
mod crash;
mod death_frames;
mod disk_laser;
pub use disk_laser::DiskLaserObservation;
#[cfg(all(test, tests_sim_world_c_o))]
mod disk_laser_tests;
#[cfg(test)]
pub(crate) mod entry_test_fixture;
mod fork;
mod frame_channel;
mod frame_effects;
pub(crate) mod gated;
mod ice;
mod idle_sleep;
#[cfg(all(test, tests_sim_world_c_o))]
mod idle_sleep_tests;
mod network_commands;
mod object_entry;
mod queued_command;
mod quiet_units;
#[cfg(all(test, tests_sim_world_p_s))]
mod quiet_units_tests;
mod sinking;
mod steady_ai;
#[cfg(all(test, tests_sim_world_p_s))]
mod steady_ai_tests;
mod terrain_deformation;
mod time_warp;
mod trigger_chrono;
mod turn_streams;
#[cfg(all(test, tests_sim_world_t_z))]
mod turn_streams_tests;
mod type_tech_levels;
mod voxel_anim_effects;
pub(crate) use voxel_anim_effects::BounceContactDamage;
mod unit_repair_seek;
pub(crate) use frame_channel::FrameChannel;
pub(crate) use frame_effects::client_world;
pub use frame_effects::{
    ClientWorld, FrameClient, FrameEffects, LocalPlanningBoundary, NetworkCommandBoundary,
    NetworkCommandError, OutcomeWaitBoundary, SoundBoundary, TacticalRadarBoundary,
};
pub use network_commands::{
    NetworkCommandQueues, NetworkInterruption, NetworkQueueContext, NetworkQueueError,
    NetworkQueuePass,
};
pub(crate) use type_tech_levels::TypeTechLevels;
#[cfg(all(test, tests_sim_world_t_z))]
mod unit_follows_tests;
#[cfg(all(test, tests_sim_world_t_z))]
mod unit_unlimbo_tests;
pub(crate) use sinking::{LivingSinkTrigger, SinkingState};
pub mod edge_cell;
mod gap_generator;
pub(crate) use gap_generator::GapGeneratorRuntime;
pub(crate) use gap_generator::LastOperational;
mod house_base;
#[cfg(all(test, tests_sim_world_c_o))]
mod house_cheer_tests;
mod house_defeat;
pub(crate) use house_defeat::{HouseBlowupSubset, PlayerOutcomeRequest};
mod alpha_shape;
pub(crate) mod ion_blast;
mod spotlight;
pub(crate) use house_base::HouseBaseState;
pub use ion_blast::RetainedDominatorRipples;
pub use spotlight::BuildingSpotlight;
mod infantry_death;
mod jumpjet_cruise;
pub use infantry_death::InfantryDeathPostlude;
pub use infantry_death::InfantryDeathSequence;
mod aircraft_attack;
mod aircraft_enter;
mod aircraft_fire_location;
mod aircraft_move;
#[cfg(test)]
pub(crate) use aircraft_move::tests::fixture as aircraft_search_fixture;
mod building_working_sound;
pub use building_working_sound::working_sound_building;
#[cfg(all(test, tests_sim_world_c_o))]
mod civilian_evacuation_tests;
pub(crate) mod damage_consequences;
pub mod display_layers;
mod display_registry;
mod expiry_listeners;
mod fly_landing;
mod fly_orders;
mod fly_process;
mod follow_ups;
mod frame_error;
#[cfg(all(test, tests_sim_world_c_o))]
mod kratos_wreck_tests;
pub(crate) mod lifecycle;
mod master_frame;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use master_frame::FrameStep;
mod load_object_lifecycle;
mod logic_vector;
mod move_cell_input;
pub use move_cell_input::{CellActionQuery, MoveAction};
mod move_sound;
mod object_sound;
pub use object_sound::{ambient_sound_owner, object_sound_object};
mod turret_rotate_sound;
pub(crate) use move_sound::MoveSoundState;
pub(crate) use playfield_membership::PlayfieldMembership;
pub(crate) use selection_voice::DeployVoiceSuppression;
pub(crate) use turret_rotate_sound::TurretRotateLatch;
pub use turret_rotate_sound::turret_rotate_sound_techno;
#[cfg(all(test, tests_sim_world_c_o))]
mod main_sound_identity_tests;
#[cfg(all(test, tests_sim_world_c_o))]
mod move_sound_tests;
#[cfg(any(test, feature = "test-support"))]
mod native_cell_input_test_fixture;
mod navigation;
mod object_turn;
mod playfield_membership;
mod rally_cell_input;
mod rocket_flight;
pub use frame_error::FrameAdvanceError;
pub(crate) use world_orders::CapturedInfantryType;
pub use world_orders::EngineerBuildingAction;
pub use world_orders::HealArmKeys;
pub use world_orders::InfiltrateAction;
pub use world_orders::UnitRepairAction;
pub(crate) use world_orders::VehicleCaptureOutcome;
pub use world_orders::{ControlProjection, InfantryHealAction};
pub use world_orders::{EntryBaseAction, EntryClickAction};
mod fog_objects;
mod projectile_collision;
mod shroud_refresh;
mod substrate;
mod techno_ai;
mod track_cell_recalc;
mod trigger_camera;
#[cfg(all(test, tests_sim_world_t_z))]
mod trigger_camera_tests;
mod trigger_explosion;
mod trigger_strikes;
pub(crate) use shroud_refresh::{HumanPlayerClients, ParanoidMaps};
pub(crate) use techno_ai::AresPrismForwarding;
pub(crate) use techno_ai::ObjectAiCtx;
pub(crate) use techno_ai::PassiveScan;
pub(crate) use techno_ai::PatrolPost;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use techno_ai::PendingBuildingFire;
pub(crate) use techno_ai::PrismSupport;
pub(crate) use techno_ai::direct_greatest_threat;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use techno_ai::dispatch_foot_mission;
pub(crate) use techno_ai::enter_idle_mode;
pub(crate) use techno_ai::foot_enter_idle_mode_selection;
pub(crate) use techno_ai::passive_target_acquire;
pub(crate) use techno_ai::queue_and_commence;
pub(crate) use techno_ai::retaliate_and_scan;
pub(crate) use techno_ai::techno_unlimbo_idle_mode;
pub use techno_ai::{BuildingDelayedFire, DelayedFire};
pub(crate) use techno_ai::{can_fire_at, weapon_at_index};
mod command_schedule;
mod planning;
pub use planning::{
    PlanningAppendMessage, PlanningBadgeKind, PlanningDrawGraph, PlanningDrawNode,
    PlanningDrawSegment, PlanningPressRefusal, PlanningSelectionCheck,
};
mod selection_voice;
pub(crate) mod techno_ai_cloak;
pub(crate) mod unit_post;
#[cfg(all(test, tests_sim_world_t_z))]
mod wall_autofill_oracle_tests;
#[cfg(all(test, tests_sim_world_t_z))]
mod wall_restore_tests;
mod world_commands;
pub use world_commands::Selection;
mod world_hash;

#[cfg(all(test, tests_sim_world_c_o))]
mod custom_foundation_tests;
pub(crate) mod world_orders;
mod world_spawn;

#[cfg(all(test, tests_sim_world_a_b))]
mod aegis_distributed_fire_tests;
#[cfg(all(test, tests_sim_world_a_b))]
mod aircraft_deployment_tests;
#[cfg(all(test, tests_sim_world_a_b))]
mod area_rocker_tests;
#[cfg(all(test, tests_sim_world_a_b))]
mod brute_smash_debris_tests;
#[cfg(all(test, tests_sim_world_a_b))]
mod building_discovery_services_tests;
#[cfg(all(test, tests_sim_world_a_b))]
mod building_fatal_lifecycle_tests;
#[cfg(all(test, tests_sim_world_a_b))]
mod building_power_roster_tests;
#[cfg(all(test, tests_sim_world_c_o))]
mod crash_tests;
#[cfg(all(test, tests_sim_world_c_o))]
mod damage_consequence_tests;
#[cfg(all(test, tests_sim_world_c_o))]
mod drone_rocking_tests;
#[cfg(all(test, tests_sim_world_c_o))]
mod engineer_building_repair_tests;
#[cfg(all(test, tests_sim_world_c_o))]
mod engineer_power_consumer_tests;
#[cfg(all(test, tests_sim_world_c_o))]
mod finite_ammo_tests;
#[cfg(all(test, tests_sim_world_c_o))]
mod fly_height_tests;
#[cfg(any(test, feature = "test-support"))]
pub mod gap_generator_tests;
#[cfg(all(test, tests_sim_world_c_o))]
mod gap_supercharge_tests;
#[cfg(all(test, tests_sim_world_c_o))]
mod gsi_04_18_tests;
#[cfg(all(test, tests_sim_world_c_o))]
mod house_ai_activation_tests;
#[cfg(all(test, tests_sim_world_c_o))]
mod jumpjet_infantry_tests;
#[cfg(any(test, feature = "test-support"))]
mod lifecycle_tests;
#[cfg(all(test, tests_sim_world_c_o))]
mod mastermind_overload_tests;
#[cfg(all(test, tests_sim_world_p_s))]
mod projectile_degenerates_tests;
#[cfg(all(test, tests_sim_world_p_s))]
mod projectile_trailer_tests;
#[cfg(all(test, tests_sim_world_p_s))]
mod squid_grapple_tests;
#[cfg(all(test, tests_sim_world_p_s))]
mod suicide_fire_tests;
#[cfg(any(test, feature = "test-support"))]
pub use lifecycle_tests::common_raw_terrain_cell as common_raw_test_terrain_cell;
#[cfg(all(test, tests_sim_world_c_o))]
mod overlay_explodes_tests;
#[cfg(all(test, tests_sim_world_t_z))]
mod team_script_vm_tests;
#[cfg(all(test, any(tests_sim_world_t_z, tests_sim_trigger)))]
pub(in crate::sim) mod voxel_meteor_tests;
#[cfg(all(test, tests_sim_world_t_z))]
mod voxel_water_expiry_tests;

pub(crate) use crash::CrashLatch;
pub(crate) use display_registry::entity_layer;
pub use lifecycle::LifecycleOutput;
pub(crate) use lifecycle::object_get_coords_cell;
pub use lifecycle::{
    BuildingLight, ConcealOutcome, ObjectLifecycle, PlacementEvidence, RemovalFacts, RevealOutcome,
    RevealPosition, RevealRequest, TechnoDiscoveryHistory, TerminalLifetime, UninitContext,
};
#[cfg(any(test, feature = "test-support"))]
pub use lifecycle::{LifecycleTestEvent, RevealFailure};
pub(crate) use load_object_lifecycle::LoadObjectLifecycle;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use load_object_lifecycle::LoadOverlayHandle;
pub use load_object_lifecycle::LoadOverlayLifecycleError;
pub(crate) use logic_vector::{LogicMembership, LogicVector};
pub(crate) use object_entry::{EntryFacts, FootEntryReceiver};
pub use substrate::DeferredDeleteQueue;
pub(crate) use substrate::{DeferredDeleteTicket, ObjectKind, ObjectSubstrate};
pub use substrate::{EnterOrderCounter, StableIdCursor};
pub(in crate::sim) use world_spawn::TypeProjectionWrite;
pub(crate) use world_spawn::{CrushableFacts, MoverFacts, TypeFacts};
pub use world_spawn::{GeneratedTechnoInitError, GeneratedTechnoInitTable};

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use crate::map::entities::EntityCategory;
#[cfg(any(test, feature = "test-support"))]
use crate::map::houses::HouseAllianceMap;
use crate::map::overlay::OverlayEntry;
use crate::map::playfield::PlayfieldBounds;
use crate::map::resolved_terrain::{
    RealCellBridgeFlags0x1180, ResolvedTerrainGrid, SharedCellDummy,
};
use crate::rules::locomotor_type::SpeedType;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::animation;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::command::CommandEnvelope;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::{
    OverlayGrid, WallDamageTransactionHost, WallDirtyStep, WallPointerTarget,
};
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::terrain_speed;
use crate::sim::pathfinding::zone_incremental::{
    PackedZoneCoord, ZoneRepairKind, repair_zone_cell,
};
use crate::sim::pathfinding::zone_map::ZoneGrid;
#[cfg(test)]
use crate::sim::power_system;
use crate::sim::production::{self, ProductionState};
use crate::sim::projectile::{
    Projectile, ProjectileBridgeCrossing, ProjectileCollisionResponse, ProjectileCoord,
    projectile_bridge_crossing,
};
use crate::sim::rng::{MainRng, SimRng, SimRngLogicalState, SimRngLogicalView};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::trigger_runtime::{TriggerEffect, TriggerRuntime};
#[cfg(test)]
use crate::sim::vision;
use crate::sim::vision::FogState;
#[cfg(test)]
use crate::util::fixed_math::SimFixed;
use crate::util::forked::Forked;

#[cfg(any(test, feature = "test-support"))]
const DEFAULT_SIM_SEED: u64 = 0x5EED_CAFE_D15E_A5E5;

#[derive(Debug, Clone, Copy)]
pub struct TickResult {
    pub tick: u64,

    pub frame_committed: bool,
    pub executed_commands: usize,

    pub state_hash: Option<u64>,

    pub terminal_score_finalized: bool,
    pub spawned_entities: bool,

    pub destroyed_structure: bool,

    pub ownership_changed: bool,

    pub bridge_state_changed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedLooks {

    pub entities: crate::sim::Touched,

    pub anims: crate::sim::Touched,
}

#[derive(Debug)]
pub(crate) struct MasterFrameOutput {
    tick: TickResult,
    admitted_commands: Vec<CommandEnvelope>,
    network_failure: Option<crate::sim::command_queue::ChecksumMismatch>,
    network_waiting: bool,
    outcome_waiting: bool,
}

impl MasterFrameOutput {
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn into_tick(self) -> TickResult {
        self.tick
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct NetworkFailureContinuation {
    failure: crate::sim::command_queue::ChecksumMismatch,
    tick_ms: u32,
    frame: FrameCompletion,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
enum FrameContinuation {
    Checksum(NetworkFailureContinuation),
    Interrupted(NetworkInterruptionContinuation),
    Waiting(NetworkWaitContinuation),
    Outcome(HouseOutcomeContinuation),
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct HouseOutcomeContinuation {
    cursor: house_defeat::HouseOutcomeCursor,
    tick_ms: u32,
    frame: FrameCompletion,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct NetworkInterruptionContinuation {
    interruption: NetworkInterruption,
    tick_ms: u32,
    frame: FrameCompletion,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct NetworkWaitContinuation {
    context: NetworkQueueContext,
    tick_ms: u32,
    frame: FrameCompletion,
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct FrameCompletion {
    commands: Vec<CommandEnvelope>,
    execute_tick: u64,
    executed_commands: usize,
    spawned_entities: bool,
    destroyed_structure: bool,
    ownership_changed: bool,
    bridge_state_changed: bool,
}

enum FrameTailResult {
    Complete(bool),
    Checksum(crate::sim::command_queue::ChecksumMismatch),
    Interrupted(NetworkInterruption),
    Waiting(NetworkQueueContext),
    OutcomeWait(house_defeat::HouseOutcomeCursor),
}

#[derive(Debug)]
pub struct SimFrameOutput {

    pub network_waiting: bool,

    pub outcome_waiting: bool,

    pub network_failure: Option<crate::sim::command_queue::ChecksumMismatch>,
    admitted_commands: Vec<CommandEnvelope>,
    pub tick: TickResult,
    pub trigger_effects: Vec<TriggerEffect>,
    pub lifecycle_outputs: Vec<LifecycleOutput>,
    pub overlay_updates: Vec<OverlayEntry>,

    pub overlay_removals: Vec<(u16, u16)>,
    pub sound_events: Vec<SimSoundEvent>,

    pub sound_events_delivered: usize,
    pub fire_events: Vec<SimFireEvent>,
    pub combat_lights: Vec<crate::sim::combat::CombatLightRequest>,

    pub screen_shake_updates: Vec<crate::sim::combat::ScreenShakeUpdate>,
    pub lighting_events: Vec<crate::sim::light_sources::LightingEvent>,

    pub multiplayer_checksum: Option<FrameSyncChecksum>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameSyncChecksum {
    pub frame: u32,
    pub checksum: Result<
        crate::sim::multiplayer_checksum::MultiplayerChecksumFrame,
        crate::sim::multiplayer_checksum::MultiplayerChecksumError,
    >,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CommandQueueRoute {
    #[default]
    SinglePlayer,
    Multiplayer,
}

impl SimFrameOutput {
    pub fn take_admitted_commands(&mut self) -> Vec<CommandEnvelope> {
        std::mem::take(&mut self.admitted_commands)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TickLane {

    Ordinary,

    NetworkModal,
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HouseAiActivationOrderTestEvent {
    ProductionCompleted,
    HouseAngerDecay(InternedId),
    HouseActivation(InternedId),
    DefeatProcessed,
}

mod sim_combat_commit;
mod sim_construction;
mod sim_events;
mod sim_frame_upkeep;
mod sim_house_ownership;
mod sim_map_services;
mod sim_navigation_rebuild;
mod sim_object_admission;
mod sim_state_access;

pub(crate) use aircraft_attack::aircraft_approach;
pub(crate) use aircraft_attack::aircraft_approach_face;
pub(crate) use aircraft_attack::aircraft_begin_attack;
pub(crate) use aircraft_attack::aircraft_reengage;
pub(crate) use aircraft_attack::aircraft_reengage_state;
pub(crate) use aircraft_move::aircraft_nav_cell_free;
pub(crate) use alpha_shape::AlphaShapes;
pub(crate) use alpha_shape::delete_anim_alpha_shape;
pub(crate) use alpha_shape::unlimbo_alpha_shape;
pub(crate) use alpha_shape::unlimbo_particle_alpha_shape;
pub(crate) use alpha_shape::update_alpha_shape;
pub(crate) use camera_home::home_camera_coordinate;
pub(crate) use camera_home::opening_view_on_player_technos;
#[cfg(feature = "phobos")]
pub(crate) use cell_content::cell_has_bridge_head;
pub(crate) use cell_content::cell_objects;
pub(crate) use cell_content::cell_overlay;
pub(crate) use cell_content::first_ground_cell_object;
pub(crate) use cell_content::native_cell_content;
pub(crate) use cell_content::next_cell_object;
pub(crate) use death_frames::defer_unit_death;
pub(crate) use display_registry::entity_display_layer;
#[cfg(test)]
pub(crate) use display_registry::picture_draw_order;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use display_registry::resubmit_entity_display_for_test;
pub(crate) use expiry_listeners::ExpiryListeners;
pub(crate) use fly_orders::aircraft_edge_cell;
pub(crate) use fly_orders::aircraft_house_waypoint_edge;
pub(crate) use fly_orders::aircraft_locomotor_move_to;
pub(crate) use fly_orders::fly_power_off;
pub(crate) use fly_orders::fly_stop_moving;
pub(crate) use follow_ups::has_world_follow_ups;
pub(crate) use follow_ups::{
    CallFollowUp, CallFollowUps, DamageNote, DiscoveryFollowUp, DiscoveryFollowUps,
    SelfDestructTail, Teardown,
};
pub(crate) use gap_generator::building_operational_state;
pub(crate) use gap_generator::building_power_outage;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use house_base::append_house_base_building_for_test;
pub(crate) use house_base::cost_of;
pub(crate) use house_base::determine_house_edge;
pub(crate) use house_base::house_absorbers;
pub(crate) use house_base::house_base_coordinate;
pub(crate) use house_base::house_bunkers;
pub(crate) use house_base::house_grinders;
pub(crate) use house_base::house_occupiables;
pub(crate) use house_base::house_random_cell_in_zone;
pub(crate) use house_base::house_return_cell;
pub(crate) use house_defeat::civilian_side_house;
#[cfg(test)]
pub(crate) use house_defeat::flag_house_to_die;
pub(crate) use house_defeat::house_kind;
pub(crate) use house_defeat::house_type_is_civilian;
pub(crate) use house_defeat::local_player_defeated;
pub(crate) use house_defeat::network_ai_alone;
pub(crate) use house_defeat::request_player_outcome;
#[cfg(test)]
pub(crate) use house_defeat::techno_original_owner;
pub(crate) use infantry_death::leave_dead_body;
pub(crate) use lifecycle::base_reservation_house_index;
pub(crate) use lifecycle::classify_object;
pub(crate) use lifecycle::conceal_anim;
pub(crate) use lifecycle::install_watcher;
pub(crate) use lifecycle::logic_objects::reveal_particle_system;
pub(crate) use lifecycle::notify_anim_pointer_expired;
pub(crate) use lifecycle::object_placement_scope_active;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use lifecycle::reveal::trace_lifecycle_for_test;
pub(crate) use lifecycle::shared_owned_by_current_house;
pub(crate) use lifecycle::techno_discovered_by_viewer;
pub(crate) use lifecycle::unregister_non_entity_object;
pub(crate) use lifecycle::update_techno_discovery_from_shroud;
#[cfg(test)]
pub(crate) use move_cell_input::cell_click_destination;
#[cfg(test)]
pub(crate) use move_cell_input::cell_move_action;
pub(crate) use move_cell_input::object_coords_cell;
pub(crate) use object_entry::foot_can_enter;
pub(crate) use object_entry::foot_entry_receiver;
pub(crate) use object_entry::infantry_can_enter;
pub(crate) use object_entry::mover_can_enter;
pub(crate) use object_sound::emit_trigger_sound;
pub(crate) use object_sound::trigger_play_sound_at_random_waypoint;
#[cfg(test)]
pub(crate) use planning::encode_planning_order_record;
pub(crate) use playfield_membership::promote_entity_playfield_membership_after_move;
pub(crate) use projectile_collision::map_coordinates_legal;
pub(crate) use selection_voice::deploy_voice_request;
#[cfg(test)]
pub(crate) use selection_voice::selection_voice_request;
pub(crate) use shroud_refresh::admit_alliance_sight;
pub(crate) use shroud_refresh::allocated_map_cells;
pub(crate) use shroud_refresh::apply_reveal_map_cell;
pub(crate) use shroud_refresh::close_alliance_walks;
pub(crate) use shroud_refresh::deselect_over_player_shroud;
pub(crate) use shroud_refresh::each_represented_player_map;
pub(crate) use shroud_refresh::fog_viewers;
pub(crate) use shroud_refresh::grow_shroud;
pub(crate) use shroud_refresh::human_player_client_set;
pub(crate) use shroud_refresh::initialize_scenario_sight;
pub(crate) use shroud_refresh::next_allocated_map_cell_of;
pub(crate) use shroud_refresh::open_alliance_walks;
pub(crate) use shroud_refresh::refresh_object_sight;
pub(crate) use shroud_refresh::refresh_object_sight_border;
#[cfg(test)]
pub(crate) use shroud_refresh::refresh_sight_sources;
pub(crate) use shroud_refresh::release_alliance_sight;
pub(crate) use shroud_refresh::release_object_sight_with_context;
pub(crate) use shroud_refresh::represented_player_maps;
pub(crate) use shroud_refresh::rereveal_sight_to_current_house;
pub(crate) use shroud_refresh::reset_shroud_for_owner;
pub(crate) use shroud_refresh::reveal_area;
pub(crate) use shroud_refresh::reveal_notifies_viewer;
pub(crate) use shroud_refresh::reveal_sight_to_current_house;
pub(crate) use shroud_refresh::reveal_talk_bubble_actor;
pub(crate) use shroud_refresh::reveal_uncached_object_sight;
pub(crate) use shroud_refresh::sight_height_grid;
pub(crate) use shroud_refresh::sight_reveal_config;
pub(crate) use shroud_refresh::trigger_reveal_at_waypoint;
#[cfg(test)]
pub(crate) use shroud_refresh::update_object_sight_in_view;
pub(crate) use shroud_refresh::update_object_sight_with_context;
pub(crate) use sim_combat_commit::dispatch_unit_lost_events;
pub(crate) use sim_combat_commit::notify_house_under_attack;
pub(crate) use sim_combat_commit::receive_own_health_c4;
pub(crate) use sim_combat_commit::submit_under_attack_warning;
pub(crate) use sim_combat_commit::terrain_cell_level;
#[cfg(test)]
pub(crate) use sim_construction::clone_scenario_rng;
pub(in crate::sim) use sim_construction::entities_mut_and_interner;
pub(crate) use sim_construction::intern_rule_type_ids;
pub(crate) use sim_construction::particle_rng;
pub(crate) use sim_construction::particle_stream;
#[cfg(test)]
pub(crate) use sim_construction::take_looks;
pub use sim_events::AllianceEva;
pub use sim_events::AresTechCaptureLines;
pub use sim_events::AresUnitLostLine;
#[cfg(any(test, feature = "test-support"))]
pub use sim_events::FireOriginSnapshot;
pub use sim_events::SimFireEvent;
pub use sim_events::SimSoundEvent;
pub use sim_events::TriggerSoundTarget;
pub(crate) use sim_frame_upkeep::announce_super_weapon_building_complete;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use sim_frame_upkeep::install_fixture_path_grid;
pub(crate) use sim_house_ownership::grant_house_self_heal;
pub(crate) use sim_house_ownership::house_added_to_game;
pub(crate) use sim_house_ownership::house_by_country_index;
pub(crate) use sim_house_ownership::house_by_trigger_selector;
pub(crate) use sim_house_ownership::owner_is_human;
pub(crate) use sim_map_services::cell_grid;
pub(crate) use sim_map_services::commit_smudge_request_inline;
pub(crate) use sim_map_services::map_cell_in_bounds;
pub(crate) use sim_map_services::map_rect;
pub(crate) use sim_map_services::map_size_diamond;
pub(crate) use sim_map_services::place_smudge_request;
#[cfg(test)]
pub(crate) use sim_map_services::prepare_fog_view_for;
pub(crate) use sim_map_services::publish_tiberium_cells;
#[cfg(test)]
pub(crate) use sim_map_services::tick_scenario_lighting_transition;
pub(crate) use sim_navigation_rebuild::NavigationRequests;
pub(crate) use sim_navigation_rebuild::StructureNavigationCells;
pub(crate) use sim_navigation_rebuild::apply_wall_damage;
pub(crate) use sim_navigation_rebuild::path_grid_snapshot;
pub(crate) use sim_navigation_rebuild::publish_recalculated_cells;
pub(crate) use sim_navigation_rebuild::rebuild_dynamic_navigation;
pub(crate) use sim_navigation_rebuild::rebuild_logic_membership;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use sim_navigation_rebuild::rebuild_zone_grid;
#[cfg(all(debug_assertions, test))]
pub(crate) use sim_object_admission::debug_assert_lifecycle_consistent;
pub(crate) use sim_object_admission::emit_debris_voxel;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use sim_object_admission::set_logic_order_for_test;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use sim_state_access::assess_power_for_test;
pub(crate) use sim_state_access::bind_shared_cell_dummy;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use sim_state_access::bomb_attach_for_test;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use sim_state_access::bomb_defuse_for_test;
pub(crate) use sim_state_access::control_scope_for_source;
pub(crate) use sim_state_access::crate_slot_updates;
pub(crate) use sim_state_access::effective_shared_cell_dummy;
#[cfg(test)]
pub(crate) use sim_state_access::initialize_random_number_system;
pub(crate) use sim_state_access::install_bridge_runtime;
pub(crate) use sim_state_access::install_control_grants;
#[cfg(test)]
pub(crate) use sim_state_access::install_fresh_process_main;
pub(in crate::sim) use sim_state_access::install_generated_mapgen_rng;
pub(crate) use sim_state_access::install_native_unique_id_cursor;
pub(crate) use sim_state_access::install_network_timing;
pub(crate) use sim_state_access::install_session_admission;
#[cfg(test)]
pub(crate) use sim_state_access::install_session_mode;
pub(crate) use sim_state_access::install_smudge_grid;
pub(in crate::sim) use sim_state_access::install_terrain_load_advanced_scenario_rng;
pub(in crate::sim) use sim_state_access::install_variant_advanced_main_rng;
#[cfg(test)]
pub(crate) use sim_state_access::install_waypoints;
pub(crate) use sim_state_access::install_jol_start;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use sim_state_access::overlay_cell_mut_for_test;
#[cfg(test)]
pub(crate) use sim_state_access::publish_scenario_started;
pub(crate) use sim_state_access::reconstruct_cellclass_dummy_for_map_resize;
#[cfg(test)]
pub(crate) use sim_state_access::register_house;
pub(crate) use sim_state_access::restore_replay_startup;
pub(crate) use sim_state_access::restore_snapshot_process_state;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use sim_state_access::retain_process_state_for_load;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use sim_state_access::rng_state;
#[cfg(test)]
pub(crate) use sim_state_access::rng_views;
#[cfg(test)]
pub(crate) use sim_state_access::set_campaign_map_stage;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use sim_state_access::set_next_stable_object_id_for_test;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use sim_state_access::set_trigger_variable_for_test;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use sim_state_access::substrate_mut_for_test;
pub(crate) use sinking::begin_living_ship_sinking;
pub(crate) use sinking::begin_ship_sinking;
pub(crate) use spotlight::SpotlightStore;
#[cfg(test)]
pub(crate) use spotlight::building_spotlight;
pub(crate) use spotlight::set_spotlight_behavior;
pub(crate) use spotlight::spotlight_object_coord;
pub(crate) use spotlight::validate_restored_spotlights;
pub(crate) use techno_ai::ScanBatch;
pub(crate) use techno_ai::anim_bounce_update;
pub(crate) use techno_ai::answer_batched_direct_scans;
pub(crate) use techno_ai::ares_prism_breaks_support;
pub(crate) use techno_ai::ares_prism_shot_damage_add;
#[cfg(test)]
pub(crate) use techno_ai::batch_target_scans;
#[cfg(test)]
pub(crate) use techno_ai::batched_scans_used;
pub(crate) use techno_ai::bounce_cell_is_water;
pub(crate) use techno_ai::building_admits_target;
pub(crate) use techno_ai::building_c4_alarm;
pub(crate) use techno_ai::finish_batched_scans;
pub(crate) use techno_ai::greatest_threat_represented;
#[cfg(test)]
pub(crate) use techno_ai::infantry_idle_guard_pick_for_test;
pub(crate) use techno_ai::note_disguise_blink_started;
pub(crate) use techno_ai::object_ai_post_movement_promote_one;
pub(crate) use techno_ai::selected_weapon_fire_error;
pub(crate) use track_cell_recalc::recalculate_track_cell;
pub(crate) use trigger_camera::trigger_cell_coord;
pub(crate) use trigger_camera::trigger_waypoint_coord;
pub(crate) use trigger_camera::trigger_waypoint_location;
pub(crate) use trigger_explosion::trigger_explosion_at_waypoint;
pub(crate) use trigger_strikes::launch_nuke_payload_at_cell;
pub(crate) use trigger_strikes::trigger_chemical_strike;
pub(crate) use trigger_strikes::trigger_nuke_strike;
pub(crate) use voxel_anim_effects::trigger_play_voxel_anim_at_waypoint;
pub(crate) use voxel_anim_effects::voxel_type_damage;
pub(crate) use voxel_anim_effects::write_voxel_type_damage;
#[cfg(test)]
pub(crate) use world_commands::decode_native_command_record;
#[cfg(test)]
pub(crate) use world_commands::encode_ares_trench_redirect_record;
#[cfg(test)]
pub(crate) use world_commands::encode_destruct_record;
#[cfg(test)]
pub(crate) use world_commands::encode_detonate_record;
#[cfg(test)]
pub(crate) use world_commands::encode_megamission_record;
#[cfg(test)]
#[cfg(test)]
pub(crate) use world_commands::encode_object_action_record;
#[cfg(test)]
pub(crate) use world_commands::encode_place_building_record;
pub(crate) use world_commands::encode_place_mobile_record;
#[cfg(test)]
pub(crate) use world_commands::encode_place_record;
#[cfg(test)]
pub(crate) use world_commands::encode_production_record;
#[cfg(test)]
pub(crate) use world_commands::encode_remove_player_record;
#[cfg(test)]
pub(crate) use world_commands::encode_scatter_record;
pub(crate) use world_commands::encode_selected_production_record;
#[cfg(test)]
pub(crate) use world_commands::encode_stop_record;
pub(crate) use world_commands::house_cheer;
pub(crate) use world_commands::object_deselect;
#[cfg(test)]
pub(crate) use world_commands::order_actor_admits;
#[cfg(test)]
pub(crate) use world_commands::order_object_token_admits;
pub(crate) use world_commands::resolve_event_token;
pub(crate) use world_commands::techno_select;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use world_hash::owned_object_counts;
pub(crate) use world_orders::announce_building_capture;
pub(crate) use world_orders::control_projection;
#[cfg(test)]
pub(crate) use world_orders::entry_click_action;
pub(crate) use world_orders::house_is_human_player;
#[cfg(test)]
pub(crate) use world_orders::infiltrate_action;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use world_orders::infiltrator_building_action;
pub(crate) use world_orders::infiltrator_target_building;
#[cfg(test)]
pub(crate) use world_orders::techno_is_active;
#[cfg(test)]
pub(crate) use world_orders::techno_player_controllable;
pub(crate) use world_spawn::building_enter_idle_mode;
pub(crate) use world_spawn::building_upgrade_host_at;
#[cfg(test)]
pub(crate) use world_spawn::can_undeploy_building_runtime;
pub(crate) use world_spawn::construction_yard_redeploy_core_gate;
pub(crate) use world_spawn::entity_object_type;
#[cfg(all(feature = "telemetry", test))]
pub(crate) use world_spawn::insert_synthetic_techno_for_diagnostics;
pub(crate) use world_spawn::is_evacuation_civilian;
pub(crate) use world_spawn::unlimbo_class_entry;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimulationRngViews<'a> {
    pub scenario: SimRngLogicalView<'a>,
    pub main: SimRngLogicalState,
    pub mapgen: SimRngLogicalView<'a>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimulationRngState {
    pub scenario: SimRngLogicalState,
    pub main: SimRngLogicalState,
    pub mapgen: SimRngLogicalState,
}

fn deserialized_main_rng_placeholder() -> Forked<SimRng> {
    Forked::new(SimRng::new(0))
}

fn every_frame() -> Forked<Option<std::num::NonZeroU64>> {
    Forked::new(Some(std::num::NonZeroU64::MIN))
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Simulation {

    pub(crate) interner: Forked<crate::sim::intern::StringInterner>,

    #[serde(default)]
    pub(crate) type_tech_levels: Forked<TypeTechLevels>,

    #[serde(default)]
    pub(crate) building_upgrade_art_names:
        Forked<crate::sim::building_upgrades::BuildingUpgradeArtNames>,

    #[serde(default)]
    pub(crate) voxel_type_damage: Forked<crate::sim::voxel_anim::VoxelTypeDamage>,

    #[serde(skip)]
    rule_handles: Forked<Option<crate::sim::type_handle_table::ResolvedRuleHandles>>,

    pub(crate) production: Forked<ProductionState>,

    pub(crate) terrain_objects: Forked<crate::sim::terrain_object::TerrainObjectStore>,

    pub(crate) ore_growth_config: Forked<crate::sim::ore_growth::OreGrowthConfig>,

    pub(crate) ore_growth_state: Forked<crate::sim::ore_growth::OreGrowthState>,

    pub(crate) session: Forked<ScenarioSession>,

    #[serde(skip)]
    pub(crate) debug_tools: Forked<gated::DebugTools>,

    #[serde(skip)]
    frame_profiling: Forked<bool>,
    #[serde(skip)]
    frame_profile: Forked<crate::sim::frame_profile::FrameProfile>,

    #[serde(skip, default)]
    object_placement_scope_depth: Forked<u32>,

    #[serde(skip, default)]
    buildup_bypass: Forked<bool>,

    #[serde(skip, default)]
    pub(crate) reflected_warhead: Forked<gated::ReflectedWarhead>,

    #[serde(default)]
    pub(crate) ares_made_up_rules: Forked<Option<crate::sim::ares_make_stuff_up::AresMadeUpRules>>,

    pub(crate) scenario_rng: Forked<SimRng>,

    #[serde(skip, default = "deserialized_main_rng_placeholder")]
    pub(crate) main_rng: Forked<SimRng>,

    pub(crate) mapgen_rng: Forked<SimRng>,

    pub(crate) native_unique_ids: Forked<Option<crate::sim::native_identity::NativeUniqueIdCursor>>,

    #[serde(skip, default)]
    authored_tiberium_value_total: Forked<Option<i32>>,
    #[serde(skip, default)]
    pub(crate) post_load_particle_system_constructed:
        Forked<crate::sim::ore_twinkle::PostLoadGasCloud>,

    #[serde(skip, default)]
    pub(crate) native_map_tubes: Forked<crate::map::tubes::NativeMapTubes>,

    pub(crate) load_objects: Forked<LoadObjectLifecycle>,

    pub(crate) fog: Forked<FogState>,

    pub(crate) house_alliances: Forked<crate::sim::house_diplomacy::HouseAlliances>,

    pub(in crate::sim) substrate: ObjectSubstrate,

    #[serde(skip)]
    pub(crate) lifecycle_outputs: Forked<FrameChannel<LifecycleOutput>>,

    #[serde(skip)]
    unit_voice_visit_interest: Forked<std::collections::BTreeSet<u64>>,

    #[serde(skip)]
    mission_spawned_entities: Forked<bool>,

    #[serde(skip)]
    navigation_requests: Forked<NavigationRequests>,

    #[serde(skip)]
    ownership_changed_since_output: Forked<bool>,

    #[serde(skip)]
    frame_overlay_updates: Forked<Vec<OverlayEntry>>,

    #[serde(skip)]
    frame_overlay_removals: Forked<Vec<(u16, u16)>>,

    pub(super) terminal_score_snapshot: Forked<crate::sim::score::TerminalScore>,

    #[serde(skip)]
    pub(crate) lifecycle_test_events: Forked<gated::LifecycleTestEvents>,
    #[serde(skip)]
    pub(crate) receiver_fixture: Forked<gated::ReceiverFixture>,

    #[serde(skip)]
    pub(crate) trigger_effects: Forked<FrameChannel<TriggerEffect>>,

    #[serde(skip)]
    revision: Forked<u64>,
    #[serde(skip)]
    frame_step_trace: Forked<gated::FrameStepTrace>,

    #[serde(skip)]
    house_ai_activation_order_test_trace: Forked<gated::HouseAiActivationOrderTestTrace>,

    #[serde(skip)]
    pub(crate) sound_events: Forked<FrameChannel<SimSoundEvent>>,
    #[serde(skip)]
    pub(crate) lighting_sources: Forked<crate::sim::light_sources::LightingSources>,

    #[serde(skip)]
    pub(crate) fire_events: Forked<FrameChannel<SimFireEvent>>,

    #[serde(skip)]
    pub(crate) combat_light_requests: Forked<FrameChannel<crate::sim::combat::CombatLightRequest>>,

    #[serde(skip)]
    pub(crate) screen_shake_updates: Forked<FrameChannel<crate::sim::combat::ScreenShakeUpdate>>,

    #[serde(default)]
    pub(crate) projectiles: Forked<crate::sim::projectile::ProjectileStore>,

    #[cfg_attr(feature = "phobos", serde(default))]
    #[cfg_attr(not(feature = "phobos"), serde(skip))]
    pub(crate) warhead_anim_runtime: Forked<gated::WarheadAnimRuntime>,

    pub(crate) waves: Forked<crate::sim::wave::WaveStore>,

    #[serde(default)]
    pub(crate) active_wave_links: Forked<crate::sim::wave::ActiveWaveLinks>,

    #[serde(default)]
    object_custom_sounds: Forked<BTreeMap<u64, crate::rules::sound_ini::SoundReference>>,

    #[serde(skip)]
    pub(crate) bale_events: Forked<gated::BaleEvents>,

    #[serde(skip)]
    pub(crate) bunker_wall_events: Forked<gated::BunkerWallEvents>,

    pub(crate) team_script_vm: Forked<TeamScriptVm>,

    pub(crate) houses: Forked<crate::sim::houses::Houses>,

    #[serde(skip)]
    pub(crate) movement_pass_cache: Forked<crate::sim::movement::movement_tick::MovementPassCache>,

    #[serde(skip)]
    pub(crate) reveal_viewers: Forked<crate::sim::vision::RevealViewers>,

    #[serde(skip)]
    civilian_house_memo: Forked<house_defeat::CivilianSideHouse>,

    #[serde(skip)]
    pub(crate) expiry_listeners: Forked<expiry_listeners::ExpiryListeners>,

    pub(crate) path_batch: Forked<Option<crate::sim::movement::path_batch::PathBatch>>,

    #[serde(skip)]
    idle_sleep: Forked<idle_sleep::IdleSleep>,

    pub(crate) scan_batch: Forked<Option<techno_ai::ScanBatch>>,

    pub(crate) effect_anims: Forked<crate::sim::anim_class::EffectAnims>,

    #[serde(skip)]
    turn_streams: Forked<bool>,

    pub(crate) zone_grid: Forked<Option<ZoneGrid>>,

    #[serde(skip)]
    pub(crate) path_grid: Forked<Option<Arc<PathGrid>>>,

    #[serde(skip)]
    pub(crate) structure_navigation_cells: Forked<sim_navigation_rebuild::StructureNavigationCells>,
    #[serde(skip)]
    pub(crate) resolved_terrain: Forked<Option<ResolvedTerrainGrid>>,

    #[serde(skip, default)]
    pub(crate) shared_cell_dummy: Forked<SharedCellDummy>,

    #[serde(skip)]
    native_local_cell_cursor: Forked<Option<crate::map::resolved_terrain::NativeLocalCellCursor>>,

    #[serde(skip)]
    pub(in crate::sim) native_allocated_cell_cursor:
        Forked<Option<crate::map::resolved_terrain::NativeAllocatedCellCursor>>,

    #[serde(default)]
    pub(crate) real_cell_bridge_flags_0x1180: Forked<RealCellBridgeFlags0x1180>,

    #[serde(default)]
    pub(crate) dynamic_terrain_cells: Forked<crate::map::resolved_terrain::DynamicTerrainCells>,

    #[serde(default)]
    ice_cracks: Forked<Vec<ice::CrackedIce>>,

    terrain_dent: Forked<Option<terrain_deformation::PendingTerrainDent>>,
    pub(crate) bridge_state: Forked<Option<BridgeRuntimeState>>,

    pending_bridge_collapses: Forked<bridge_orchestrator::PendingBridgeCells>,

    pub(crate) overlay_grid: Forked<Option<crate::sim::overlay_grid::OverlayGrid>>,

    pub(crate) crate_authority: Forked<crate::sim::crates::CrateAuthority>,

    pub(crate) smudge_grid: Forked<Option<crate::sim::smudge_grid::SmudgeGrid>>,

    #[serde(default)]
    pub(crate) radiation: Forked<crate::sim::radiation::RadiationState>,

    #[serde(skip)]
    pub(crate) bombs: Forked<crate::sim::bomb::BombList>,

    pub(crate) kamikaze: Forked<crate::sim::kamikaze::KamikazeTracker>,

    disk_lasers: Forked<disk_laser::DiskLasers>,

    #[serde(default)]
    playfield_bounds: Forked<Option<crate::sim::cell_rect::PlayfieldBounds>>,

    #[serde(default)]
    playfield_size_height: Forked<Option<i32>>,

    #[serde(default)]
    playfield_revision: Forked<u64>,

    #[serde(skip)]
    bridge_explosions: Forked<Vec<InternedId>>,

    #[serde(skip)]
    metallic_debris: Forked<Vec<InternedId>>,

    #[serde(skip)]
    pub(crate) dirty_cells: Forked<crate::sim::dirty_cells::DirtyCells>,

    pub(crate) power_states: Forked<crate::sim::power_system::PowerStates>,

    pub(crate) super_weapons: Forked<crate::sim::superweapon::SuperWeapons>,

    pub(crate) lightning_storm: Forked<crate::sim::superweapon::lightning_storm::LightningStorm>,

    pub(crate) psychic_dominator:
        Forked<crate::sim::superweapon::psychic_dominator::PsychicDominatorState>,

    #[serde(default)]
    pub(crate) unit_deliveries: Forked<crate::sim::superweapon::unit_delivery::UnitDeliveryState>,

    #[serde(default)]
    pub(crate) ares_chrono_warps: Forked<crate::sim::superweapon::AresChronoWarps>,

    #[serde(default)]
    pub(crate) ares_firestorm: Forked<crate::sim::ares_firestorm::FirestormHouses>,

    #[serde(default)]
    pub(crate) ares_tunnels: Forked<crate::sim::ares_tunnel::AresTunnels>,

    #[serde(
        default,
        serialize_with = "ion_blast::save",
        deserialize_with = "ion_blast::load"
    )]
    pub(crate) ion_blasts: Forked<ion_blast::IonBlasts>,

    #[serde(default)]
    pub(crate) alpha_shapes: Forked<alpha_shape::AlphaShapes>,

    #[serde(skip)]
    terrain_speed_config: Forked<terrain_speed::TerrainSpeedConfig>,

    input_delay_ticks: Forked<u64>,

    #[serde(skip)]
    quit_requested: Forked<bool>,

    #[serde(skip)]
    executed_exit_owner: Forked<Option<InternedId>>,

    #[serde(skip)]
    departed_senders: Forked<Vec<i8>>,
    #[serde(skip)]
    connection_lost: Forked<bool>,

    #[serde(skip)]
    frame_sync_checksum: Forked<Option<FrameSyncChecksum>>,

    #[serde(skip, default = "every_frame")]
    state_hash_interval: Forked<Option<std::num::NonZeroU64>>,

    pending_commands: Forked<
        crate::sim::command_queue::DoList<
            queued_command::QueuedCommand,
            { crate::sim::command_queue::NETWORK_COMMAND_CAPACITY },
        >,
    >,

    local_commands: Forked<
        crate::sim::command_queue::LocalCommandStage<
            queued_command::QueuedCommand,
            { crate::sim::command_queue::NETWORK_SOURCE_COMMAND_CAPACITY },
        >,
    >,

    #[serde(skip)]
    jol_local_orders: Forked<Option<Vec<crate::sim::command::Command>>>,

    #[serde(skip)]
    dispatch_reserved_slots: Forked<crate::sim::command_queue::NativeCommandOccupancy>,

    #[serde(skip)]
    frame_command_admissions: Forked<Vec<CommandEnvelope>>,

    #[serde(default)]
    frame_continuation: Forked<Option<FrameContinuation>>,

    planning: Forked<planning::PlanningState>,

    #[serde(skip)]
    replaying_recorded_commands: Forked<bool>,

    pub(crate) trigger_runtime: Forked<TriggerRuntime>,
}

#[cfg(any(test, feature = "test-support"))]
impl Default for Simulation {
    fn default() -> Self {
        Self::new()
    }
}

fn dispatch_tiberium_reduction_inline(
    request: &crate::sim::combat::TiberiumReductionRequest,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    scenario_rng: &mut SimRng,
    overlay_grid: Option<&mut crate::sim::overlay_grid::OverlayGrid>,
    terrain: Option<&mut ResolvedTerrainGrid>,
    ore_growth_state: &mut crate::sim::ore_growth::OreGrowthState,
    source_object_cells: &BTreeSet<(u16, u16)>,
    live_objects: Option<crate::sim::tiberium::NativeCellObjectView<'_>>,
    binary_frame: u32,
    spread_enabled: bool,
    dirty_cells: &mut crate::sim::dirty_cells::DirtyCells,
) {
    let mut context = crate::sim::tiberium::ReduceTiberiumContext {
        overlay_grid,
        ore_growth_state,
        overlay_registry,
        tiberium_types: Some(&rules.tiberium_types),
        resolved_terrain: terrain,
        source_object_cells: Some(source_object_cells),
        live_objects,
        rng: Some(scenario_rng),
        binary_frame,
        spread_enabled,
        dirty_cells: Some(dirty_cells),
    };
    let _ = crate::sim::tiberium::reduce_tiberium(
        &mut context,
        (request.rx, request.ry),
        request.amount,
    );
}

pub(crate) struct SimulationAreaDamageCellPrelude<'a> {
    rules: &'a RuleSet,
    tiberium_amount: Option<i32>,
    ore_growth_state: &'a mut crate::sim::ore_growth::OreGrowthState,
    source_object_cells: &'a BTreeSet<(u16, u16)>,

    terrain_object_cells: &'a BTreeMap<(u16, u16), u64>,
    binary_frame: u32,
    spread_enabled: bool,
    dirty_cells: &'a mut crate::sim::dirty_cells::DirtyCells,
    zone_grid: &'a mut Option<ZoneGrid>,
    path_grid: &'a mut Option<Arc<PathGrid>>,
    bridge_state: Option<&'a BridgeRuntimeState>,
    playfield_bounds: Option<PlayfieldBounds>,
}

impl crate::sim::combat::combat_aoe::AoECellPrelude for SimulationAreaDamageCellPrelude<'_> {
    fn before_cell(
        &mut self,
        rx: u16,
        ry: u16,
        overlay_grid: Option<&mut crate::sim::overlay_grid::OverlayGrid>,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        terrain: Option<&mut ResolvedTerrainGrid>,
        scenario_rng: Option<&mut SimRng>,
        occupancy: Option<&OccupancyGrid>,
    ) {
        let Some(amount) = self.tiberium_amount else {
            return;
        };
        if !crate::sim::combat::combat_aoe::tiberium_reduction_cell_admitted(
            overlay_grid.as_deref(),
            overlay_registry,
            rx,
            ry,
        ) {
            return;
        }
        let scenario_rng = scenario_rng
            .expect("production Apply_area_damage tiberium prelude requires scenario RNG");
        dispatch_tiberium_reduction_inline(
            &crate::sim::combat::TiberiumReductionRequest { rx, ry, amount },
            self.rules,
            overlay_registry,
            scenario_rng,
            overlay_grid,
            terrain,
            self.ore_growth_state,
            self.source_object_cells,
            occupancy.map(|occupancy| {
                crate::sim::tiberium::NativeCellObjectView::new(
                    occupancy,
                    self.terrain_object_cells,
                )
            }),
            self.binary_frame,
            self.spread_enabled,
            self.dirty_cells,
        );
    }

    fn wall_dirty_step(&mut self, step: WallDirtyStep, packed_coord: (u16, u16)) {
        match step {
            WallDirtyStep::Tactical => self.dirty_cells.mark_tactical(packed_coord),
            WallDirtyStep::Radar => self.dirty_cells.mark_radar([packed_coord]),
        }
    }

    fn wall_navigation_step(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        overlays: &OverlayGrid,
        cell: (u16, u16),
        navigation_changed: bool,
        repair: ZoneRepairKind,
    ) {
        repair_wall_damage_navigation_authorities(
            self.zone_grid,
            self.path_grid,
            terrain,
            overlays,
            self.bridge_state,
            self.playfield_bounds,
            cell,
            navigation_changed,
            repair,
        );
    }
}

pub(crate) fn simulation_area_damage_cell_prelude<'a>(
    rules: &'a RuleSet,
    warhead: &crate::rules::warhead_type::WarheadType,
    base_damage: i32,
    affect_resource: bool,
    scenario_no_damage: bool,
    ore_growth_state: &'a mut crate::sim::ore_growth::OreGrowthState,
    source_object_cells: &'a BTreeSet<(u16, u16)>,
    terrain_object_cells: &'a BTreeMap<(u16, u16), u64>,
    binary_frame: u32,
    spread_enabled: bool,
    dirty_cells: &'a mut crate::sim::dirty_cells::DirtyCells,
    zone_grid: &'a mut Option<ZoneGrid>,
    path_grid: &'a mut Option<Arc<PathGrid>>,
    bridge_state: Option<&'a BridgeRuntimeState>,
    playfield_bounds: Option<PlayfieldBounds>,
) -> SimulationAreaDamageCellPrelude<'a> {
    let amount = base_damage / 10;
    let tiberium_amount =
        (!scenario_no_damage && affect_resource && warhead.tiberium && amount > 0)
            .then_some(amount);
    SimulationAreaDamageCellPrelude {
        rules,
        tiberium_amount,
        ore_growth_state,
        source_object_cells,
        terrain_object_cells,
        binary_frame,
        spread_enabled,
        dirty_cells,
        zone_grid,
        path_grid,
        bridge_state,
        playfield_bounds,
    }
}

pub(crate) fn repair_wall_damage_navigation_authorities(
    zone_grid: &mut Option<ZoneGrid>,
    path_grid: &mut Option<Arc<PathGrid>>,
    terrain: &ResolvedTerrainGrid,
    overlays: &OverlayGrid,
    bridge_state: Option<&BridgeRuntimeState>,
    playfield_bounds: Option<PlayfieldBounds>,
    cell: (u16, u16),
    navigation_changed: bool,
    repair: ZoneRepairKind,
) {

    let installed = path_grid
        .as_mut()
        .filter(|grid| grid.width() == terrain.width() && grid.height() == terrain.height());
    match installed {
        Some(grid) if navigation_changed => {
            let refreshed = terrain.cell(cell.0, cell.1).is_some_and(|resolved| {
                Arc::make_mut(grid).refresh_resolved_cell(resolved, Some(overlays), false)
            });
            debug_assert!(refreshed, "wall Recalc cell must be inside the map");
        }
        Some(_) => {}
        None => {
            *path_grid = Some(Arc::new(PathGrid::from_resolved_terrain_with_bridges(
                terrain,
                Some(overlays),
            )));
        }
    }
    let tail_path_grid = path_grid
        .as_deref()
        .expect("wall repair installed a path grid");
    repair_zone_after_recalc(
        zone_grid,
        tail_path_grid,
        terrain,
        bridge_state,
        playfield_bounds,
        cell,
        repair,
    );
}

pub(crate) fn repair_zone_after_recalc(
    zone_grid: &mut Option<ZoneGrid>,
    path_grid: &PathGrid,
    terrain: &ResolvedTerrainGrid,
    bridge_state: Option<&BridgeRuntimeState>,
    playfield_bounds: Option<PlayfieldBounds>,
    cell: (u16, u16),
    repair: ZoneRepairKind,
) {
    let bridge_records = bridge_state
        .map(BridgeRuntimeState::endpoint_records)
        .unwrap_or(&[]);
    let bridge_geometry = bridge_state.and_then(BridgeRuntimeState::native_zone_source_size);
    if zone_grid
        .as_ref()
        .is_some_and(|zones| !zones.bridge_inputs_match(bridge_records, bridge_geometry))
    {
        *zone_grid = None;
    }
    if let Some(zone_grid) = zone_grid.as_mut() {
        let _ = zone_grid.refresh_base_cell_attributes_at(terrain, cell.0, cell.1);
        let _ = repair_zone_cell(
            zone_grid,
            PackedZoneCoord::new(cell.0 as i16, cell.1 as i16),
            repair,
            path_grid,
            playfield_bounds,
            terrain,
            bridge_records,
        );
    } else {
        *zone_grid = Some(
            ZoneGrid::build_with_native_map_context(
                path_grid,
                terrain,
                bridge_records,
                bridge_geometry,
                playfield_bounds,
            )
            .into(),
        );
    }
}

pub(crate) struct SimulationWallRuntimeHost<'a> {
    pub(crate) dirty_cells: &'a mut crate::sim::dirty_cells::DirtyCells,
    pub(crate) zone_grid: &'a mut Option<ZoneGrid>,
    pub(crate) path_grid: &'a mut Option<Arc<PathGrid>>,
    pub(crate) bridge_state: Option<&'a BridgeRuntimeState>,
    pub(crate) playfield_bounds: Option<PlayfieldBounds>,
}

impl WallDamageTransactionHost for SimulationWallRuntimeHost<'_> {
    fn dirty_step(&mut self, step: WallDirtyStep, packed_coord: (u16, u16)) {
        match step {
            WallDirtyStep::Tactical => self.dirty_cells.mark_tactical(packed_coord),
            WallDirtyStep::Radar => self.dirty_cells.mark_radar([packed_coord]),
        }
    }

    fn navigation_step(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        overlays: &OverlayGrid,
        cell: (u16, u16),
        navigation_changed: bool,
        repair: ZoneRepairKind,
    ) {
        repair_wall_damage_navigation_authorities(
            self.zone_grid,
            self.path_grid,
            terrain,
            overlays,
            self.bridge_state,
            self.playfield_bounds,
            cell,
            navigation_changed,
            repair,
        );
    }

    fn pointer_expired(&mut self, _target: WallPointerTarget) {}
}

fn dispatch_smudge_inline(
    request: &crate::sim::combat::SmudgeSpawnRequest,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    occupancy: &OccupancyGrid,
    raw_occupation: &crate::sim::occupancy::RawCellOccupationGrid,
    scenario_rng: &mut SimRng,
    overlay_grid: Option<&mut crate::sim::overlay_grid::OverlayGrid>,
    terrain: Option<&mut ResolvedTerrainGrid>,
    smudge_grid: Option<&mut crate::sim::smudge_grid::SmudgeGrid>,
    ore_growth_state: &mut crate::sim::ore_growth::OreGrowthState,
    source_object_cells: &BTreeSet<(u16, u16)>,
    terrain_object_cells: &BTreeMap<(u16, u16), u64>,
    binary_frame: u32,
    spread_enabled: bool,
    dirty_cells: &mut crate::sim::dirty_cells::DirtyCells,
    construction: &mut crate::sim::smudge_grid::SmudgeConstruction<'_>,
) -> Result<(), crate::rules::overlay_types::TiberiumImageError> {
    let (Some(smudge_grid), Some(overlay_grid), Some(terrain)) =
        (smudge_grid, overlay_grid, terrain)
    else {
        return Ok(());
    };
    let mut tiberium = crate::sim::combat::smudge_dispatch::SmudgeTiberiumContext {
        overlay_grid,
        ore_growth_state,
        overlay_registry,
        tiberium_types: Some(&rules.tiberium_types),
        source_object_cells: Some(source_object_cells),
        live_objects: Some(crate::sim::tiberium::NativeCellObjectView::new(
            occupancy,
            terrain_object_cells,
        )),
        binary_frame,
        spread_enabled,
        dirty_cells,
    };
    crate::sim::combat::smudge_dispatch::dispatch_smudge_request(
        request,
        rules.art(),
        &rules.smudge_types,
        smudge_grid,
        occupancy,
        terrain,
        raw_occupation,
        &mut tiberium,
        scenario_rng,
        Some(construction),
    )
}

pub enum SnapshotProcessState<'a> {
    Live(&'a Simulation),
    Cold(&'a MainRng),
}

impl ObjectSubstrate {

    pub(crate) fn clear_radio_contacts_for(&mut self, stable_id: u64) {
        self.entities.clear_radio_contacts_for(stable_id);
    }
}

#[cfg(all(test, any(tests_sim_world_t_z, tests_sim_world_p_s, tests_sim_t_z)))]
#[path = "world_tests.rs"]
pub(crate) mod tests;

#[cfg(all(test, tests_sim_world_p_s))]
#[path = "smudge_integration_tests.rs"]
mod smudge_integration_tests;

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "harvest_attack_return_oracle_tests.rs"]
mod harvest_attack_return_oracle_tests;
#[cfg(all(
    test,
    any(
        tests_sim_world_c_o,
        tests_sim_world_a_b,
        tests_sim_world_p_s,
        tests_sim_world_t_z
    )
))]
#[path = "harvest_field_oracle_tests.rs"]
mod harvest_field_oracle_tests;
#[cfg(all(test, tests_sim_world_p_s))]
#[path = "refinery_dock_continuation_tests.rs"]
mod refinery_dock_continuation_tests;
#[cfg(all(
    test,
    any(
        tests_sim_world_p_s,
        tests_sim_world_a_b,
        tests_sim_world_c_o,
        tests_sim_world_t_z
    )
))]
#[path = "refinery_dock_oracle_tests.rs"]
mod refinery_dock_oracle_tests;
#[cfg(all(test, tests_sim_world_p_s))]
#[path = "refinery_dock_retail_tests.rs"]
mod refinery_dock_retail_tests;

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "harvest_field_cycle_tests.rs"]
mod harvest_field_cycle_tests;

#[cfg(all(test, any(tests_sim_world_p_s, tests_sim_world_a_b)))]
#[path = "slave_manager_oracle_tests.rs"]
mod slave_manager_oracle_tests;

#[cfg(all(test, tests_sim_world_p_s))]
#[path = "slave_manager_cycle_tests.rs"]
mod slave_manager_cycle_tests;

#[cfg(all(test, tests_sim_world_p_s))]
mod slave_manager_reentrancy_tests;

#[cfg(all(test, tests_sim_world_a_b))]
#[path = "building_sale_oracle_tests.rs"]
mod building_sale_oracle_tests;

#[cfg(all(test, tests_sim_world_a_b))]
mod ai_captured_building_sale_tests;

#[cfg(all(test, tests_sim_world_a_b))]
#[path = "building_repair_oracle_tests.rs"]
mod building_repair_oracle_tests;

#[cfg(all(test, tests_sim_world_p_s))]
#[path = "refinery_dock_cycle_tests.rs"]
mod refinery_dock_cycle_tests;

#[cfg(all(
    test,
    any(
        tests_sim_world_c_o,
        tests_sim_world_a_b,
        tests_sim_world_p_s,
        tests_sim_world_t_z
    )
))]
#[path = "cmin_dock_oracle_tests.rs"]
mod cmin_dock_oracle_tests;

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "cmin_dock_cycle_tests.rs"]
mod cmin_dock_cycle_tests;

#[cfg(all(test, tests_sim_world_p_s))]
#[path = "passenger_escape_oracle_tests.rs"]
mod passenger_escape_oracle_tests;

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "vehicle_passenger_escape_oracle_tests.rs"]
mod vehicle_passenger_escape_oracle_tests;

#[cfg(all(test, tests_sim_world_a_b))]
mod bunker_entry_oracle_tests;

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "world_orders_bridge_repair_tests.rs"]
mod world_orders_bridge_repair_tests;

#[cfg(all(test, tests_sim_world_p_s))]
#[path = "rng_routing_tests.rs"]
mod rng_routing_tests;

#[cfg(all(test, tests_sim_world_p_s))]
mod raw_record_convergence_tests;

#[cfg(all(test, tests_sim_world_p_s))]
#[path = "slice6_retask_tests.rs"]
mod slice6_retask_tests;

#[cfg(all(
    test,
    any(tests_sim_world_c_o, tests_sim_world_a_b, tests_sim_world_p_s)
))]
#[path = "global_parity_harness_tests.rs"]
mod global_parity_harness_tests;

#[cfg(all(test, tests_sim_world_p_s))]
#[path = "production_shadow_tests.rs"]
mod production_shadow_tests;

#[cfg(any(test, feature = "test-support"))]
pub mod factory_infantry_output_tests;
#[cfg(all(test, tests_sim_world_c_o))]
mod factory_jumpjet_output_tests;

#[cfg(all(test, tests_sim_world_p_s))]
#[path = "radar_dirty_ack_tests.rs"]
mod radar_dirty_ack_tests;

#[cfg(all(test, tests_sim_world_a_b))]
#[path = "bridge_parity_harness_tests.rs"]
mod bridge_parity_harness_tests;

const WAKE_DRAW_FLAGS: u32 = 0x600;

pub(crate) fn wake_anchor_for(
    entity: &crate::sim::game_entity::GameEntity,
    rules: crate::sim::movement::SpeedRules<'_>,
    underwater: bool,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
) -> Option<crate::sim::anim_class::AnimWorldCoord> {

    if entity.sinking.is_active() {
        return None;
    }
    let on_cadence = match entity.locomotor.as_ref().map(|loco| loco.active_kind()) {
        Some(crate::rules::locomotor_type::LocomotorKind::Drive) => binary_frame.is_multiple_of(10),

        Some(crate::rules::locomotor_type::LocomotorKind::Hover) => {
            binary_frame.is_multiple_of(10) && entity.active_tube().is_none()
        }
        Some(crate::rules::locomotor_type::LocomotorKind::Ship) => {
            binary_frame.is_multiple_of(8) && !underwater
        }
        _ => false,
    };
    if !on_cadence
        || !crate::sim::movement::motion_query::is_moving_now(entity, rules, binary_frame)
    {
        return None;
    }
    if entity.on_bridge() {
        return None;
    }
    let cell = terrain?.cell(entity.position.rx(), entity.position.ry())?;
    if cell.land_type != crate::rules::terrain_rules::LandType::Water.as_index() {
        return None;
    }
    Some(crate::sim::movement::ground_pose::object_location(entity, terrain).into())
}

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "tibtre_oracle_tests.rs"]
mod tibtre_oracle_tests;

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "ore_spread_oracle_tests.rs"]
mod ore_spread_oracle_tests;

#[cfg(all(test, tests_sim_world_c_o))]
mod drop_as_bomb_integration_tests;

mod airstrike_aircraft;

#[cfg(all(test, tests_sim_world_p_s))]
mod radiation_overlap_tests;

#[cfg(all(test, tests_sim_world_a_b))]
mod building_occupant_storage_tests;

#[derive(Default)]
struct SyncedWorld {
    terrain: Option<ResolvedTerrainGrid>,
    overlays: Option<crate::sim::overlay_grid::OverlayGrid>,
    smudges: Option<crate::sim::smudge_grid::SmudgeGrid>,
    terrain_objects: crate::sim::terrain_object::TerrainObjectStore,
    interner: crate::sim::intern::StringInterner,
    occupancy: OccupancyGrid,
    raw_cell_occupation: crate::sim::occupancy::RawCellOccupationGrid,
    hidden_occupation: crate::sim::occupancy::HiddenOccupationGrid,
    air_slots: crate::sim::occupancy::AirSlotGrid,
}

impl SyncedWorld {
    fn take(
        occupancy: &mut OccupancyGrid,
        raw_occupation: &mut crate::sim::occupancy::RawCellOccupationGrid,
        hidden_occupation: &mut crate::sim::occupancy::HiddenOccupationGrid,
        air_slots: &mut crate::sim::occupancy::AirSlotGrid,
        interner: &mut StringInterner,
        terrain_objects: &mut crate::sim::terrain_object::TerrainObjectStore,
        resolved_terrain: &mut Option<ResolvedTerrainGrid>,
        overlay_grid: &mut Option<OverlayGrid>,
        smudge_grid_slot: &mut Option<crate::sim::smudge_grid::SmudgeGrid>,
    ) -> Self {
        Self {
            terrain: resolved_terrain.take(),
            overlays: overlay_grid.take(),
            smudges: smudge_grid_slot.take(),
            terrain_objects: std::mem::take(&mut *terrain_objects),
            interner: std::mem::take(&mut *interner),
            occupancy: std::mem::take(&mut *occupancy),
            raw_cell_occupation: std::mem::take(&mut *raw_occupation),
            hidden_occupation: std::mem::take(&mut *hidden_occupation),
            air_slots: std::mem::take(&mut *air_slots),
        }
    }

    fn put(
        self,
        occupancy: &mut OccupancyGrid,
        raw_occupation: &mut crate::sim::occupancy::RawCellOccupationGrid,
        hidden_occupation: &mut crate::sim::occupancy::HiddenOccupationGrid,
        air_slots: &mut crate::sim::occupancy::AirSlotGrid,
        interner: &mut StringInterner,
        terrain_objects: &mut crate::sim::terrain_object::TerrainObjectStore,
        resolved_terrain: &mut Option<ResolvedTerrainGrid>,
        overlay_grid: &mut Option<OverlayGrid>,
        smudge_grid_slot: &mut Option<crate::sim::smudge_grid::SmudgeGrid>,
    ) {
        *resolved_terrain = self.terrain;
        *overlay_grid = self.overlays;
        *smudge_grid_slot = self.smudges;
        *terrain_objects = self.terrain_objects;
        *interner = self.interner;
        *occupancy = self.occupancy;
        *raw_occupation = self.raw_cell_occupation;
        *hidden_occupation = self.hidden_occupation;
        *air_slots = self.air_slots;
    }

    fn sync_into(&mut self, mirror: &mut Self) {
        fn sync_option<T: Clone>(
            own: &mut Option<T>,
            copy: &mut Option<T>,
            sync: impl FnOnce(&mut T, &mut T),
        ) {
            match own {

                Some(own) => sync(own, copy.get_or_insert_with(|| own.clone())),
                None => *copy = None,
            }
        }

        let Self {
            terrain,
            overlays,
            smudges,
            terrain_objects,
            interner,
            occupancy,
            raw_cell_occupation,
            hidden_occupation,
            air_slots,
        } = self;
        use crate::sim::parallel::alongside;
        alongside(
            || sync_option(terrain, &mut mirror.terrain, ResolvedTerrainGrid::sync_into),
            || {
                alongside(
                    || occupancy.sync_into(&mut mirror.occupancy),
                    || {
                        alongside(
                            || {
                                raw_cell_occupation.sync_into(&mut mirror.raw_cell_occupation);
                                hidden_occupation.sync_into(&mut mirror.hidden_occupation);
                                air_slots.sync_into(&mut mirror.air_slots);
                            },
                            || {
                                sync_option(overlays, &mut mirror.overlays, |own, copy| {
                                    own.sync_into(copy)
                                });
                                sync_option(smudges, &mut mirror.smudges, |own, copy| {
                                    own.sync_into(copy)
                                });
                                terrain_objects.sync_into(&mut mirror.terrain_objects);
                                interner.sync_into(&mut mirror.interner);
                            },
                        )
                    },
                )
            },
        );
    }
}
