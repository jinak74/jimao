use crate::map::entities::EntityCategory;
#[cfg(any(test, feature = "test-support"))]
use crate::map::houses::HouseAllianceMap;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::{LocomotorKind, MovementZone, SpeedType};
use crate::sim::cell_rect::PlayfieldBounds;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::entity_store::EntityStore;
use crate::sim::pathfinding::PathGrid;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig;
use crate::sim::pathfinding::zone_map::ZoneGrid;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::rng::SimRng;

pub(crate) mod at_coord;
mod building_coordinate;
pub(crate) use building_coordinate::exit_coordinate as building_exit_coordinate;
pub(crate) use building_coordinate::{factory_exit_track_coordinate, war_factory_exit_cell};
mod cell_contact;
mod drive_locomotion;
mod foot_approach;
mod foot_coordinate;
pub(crate) mod foot_mark;
mod foot_path;
#[cfg(all(test, tests_sim_movement))]
mod foot_path_window_tests;
pub(crate) use drive_locomotion::drive_do_turn;
#[cfg(test)]
pub(crate) mod approach_oracle_seam;
pub(crate) use foot_path::Code2Chain;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use foot_path::FindPathResult;
pub(crate) use foot_path::FootPathOutcome;
pub(crate) use foot_path::coord_cell;
pub(crate) use track_fresh::{BlockingObject, ProcessMovementArgs};
mod foot_range_stop;
mod foot_speed;
pub mod ground_pose;
pub(crate) mod infantry_action;
pub(crate) mod infantry_entry;
mod infantry_jumpjet_destination;
mod infantry_scatter;
pub(crate) mod locomotor_owner;
pub(crate) mod locomotor_ready;
mod locomotor_turn;
pub(crate) use locomotor_turn::locomotor_do_turn;
mod mech;
pub mod motion_query;
pub(crate) mod movement_bridge;
mod movement_commands;
mod movement_path;
mod movement_step;
pub(crate) mod movement_tick;
mod nav_list;
pub(crate) mod navcom;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use navcom::set_walk_destination_coord;
pub(crate) use navcom::{building_dock_cell, building_dock_coordinate, nav_target_coordinate};
#[cfg(test)]
pub(crate) mod fresh_oracle_seam;
pub(crate) mod path_batch;
pub use path_batch::PathBatchStats;
mod path_markers;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use path_markers::fixture_path_replay;
mod per_cell;
pub(crate) use per_cell::PerCellReason;
pub(crate) mod ready_producer;
mod scatter;
#[cfg(test)]
pub(crate) use infantry_scatter::answered_process;
pub(crate) use scatter::{DamageRetaliation, ScatterFlags};
mod burrowing;
#[cfg(all(test, tests_sim_movement))]
mod burrowing_tests;
mod scatter_cell;
pub mod slope_transition;
mod track_continuation;
mod track_fresh;
mod track_fresh_dispatch;
pub(crate) mod track_head;
mod track_host;
mod track_path;
pub(crate) use track_path::SetterForceReassign;
pub mod track_process;
mod track_speed;
pub(crate) mod track_turn;
pub mod tunnel_movement;
mod tunnel_process;
#[cfg(all(test, tests_sim_movement))]
mod tunnel_tests;
mod walk_admission;
pub(crate) mod walk_head;
mod walk_host;
mod walk_path;
mod walk_step;

pub mod air_movement;
pub mod bump_crush;
pub mod drive_track;
pub mod facing_class;
pub mod fly_height;
pub mod group_destination;
pub mod hover;
pub mod jumpjet_movement;
pub mod locomotion;
pub mod locomotor;
pub mod parachute_descent;
pub mod rocket_movement;
mod teleport_chrono;
pub mod teleport_movement;
pub mod tube_movement;
pub mod turret;

pub use facing_class::FacingClass;

#[cfg(any(test, feature = "test-support"))]
pub use drive_locomotion::{DriveLocomotionRuntime, ShipLocomotionRuntime};
#[cfg(test)]
pub(crate) use foot_speed::owner_current_speed_from_fraction;
pub use foot_speed::owner_speed_bonus;
pub use foot_speed::{SpeedRules, owner_current_speed};

pub use movement_commands::DestinationTiming;
pub(crate) use movement_commands::can_accept_destination;
pub use movement_commands::movement_goal_cell;
#[cfg(test)]
pub(crate) use movement_commands::prepare_walk_destination;
pub(crate) use navcom::target_cell_coord;
#[cfg(test)]
pub(crate) use navcom::track_stop_moving;

pub(crate) use foot_approach::owns_foot_approach;
pub(crate) use foot_coordinate::foot_current_coordinate;
pub(crate) use foot_coordinate::foot_navigation_coordinate;
pub(crate) use foot_coordinate::foot_should_be_on_bridge;
#[cfg(test)]
pub(crate) use foot_path::estimate_zone_cost;
pub(crate) use foot_path::estimate_zone_cost_in_query;
#[cfg(test)]
pub(crate) use foot_path::find_path_goal_for_answer;
pub(crate) use foot_path::foot_allows_outside_playfield;
pub(crate) use foot_path::foot_is_in_same_zone_as;
#[cfg(test)]
pub(crate) use foot_path::foot_path_zone_precheck;
pub(crate) use foot_path::foot_stop_driver;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use foot_speed::current_speed_for_test;
pub(crate) use infantry_scatter::infantry_destination_inputs_available;
pub(crate) use infantry_scatter::infantry_setter_receiver;
pub(crate) use infantry_scatter::set_infantry_null_destination;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use movement_tick::tick_movement_with_grids;
pub(crate) use nav_list::queue_navigation_list;
pub(crate) use scatter::foot_idle_scatter;
pub(crate) use scatter::receive_damage_scatter;
pub(crate) use scatter::scatter_cell_objects;
pub(crate) use scatter::scatter_target_cell_from;
pub(crate) use track_continuation::begin_track_end_continuation;
pub(crate) use track_fresh::find_blocking_object;
pub(crate) use track_fresh::scatter_cell_contacts;
pub(crate) use track_host::force_track;
pub(crate) use track_path::assign_null_destination;
pub(crate) use track_path::complete_pending_order;
pub(crate) use track_path::set_unit_null_destination;
pub(crate) use track_path::unit_setter_receiver;
pub(crate) use tunnel_process::tunnel_cell_allows_burrowing;
pub(crate) use tunnel_process::tunnel_move_to;
#[cfg(test)]
pub(crate) use walk_host::finish_walk_navigation;
pub(crate) use walk_host::run_walk_boundary;
pub(crate) use walk_path::infantry_stop_driver;
pub(crate) use walk_path::walk_stop_moving;

#[derive(Clone, Copy)]
pub(super) struct PathfindingContext<'a> {
    pub path_grid: Option<&'a PathGrid>,
    pub zone_grid: Option<&'a ZoneGrid>,
    pub resolved_terrain: Option<&'a ResolvedTerrainGrid>,
    pub playfield_bounds: Option<PlayfieldBounds>,
    pub blocker_neighbor_counts: Option<&'a crate::sim::pathfinding::BlockerNeighborCounts>,
}

pub(super) struct MoverSnapshot {
    pub category: EntityCategory,
    pub speed_type: Option<SpeedType>,
    pub movement_zone: MovementZone,
    pub omni_crusher: bool,
    pub regular_crusher: bool,

    pub locomotor_kind: Option<LocomotorKind>,

    pub allow_zone_hierarchy: bool,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct MovementTickStats {
    pub movers_total: u32,
    pub moved_steps: u32,
}

impl MovementTickStats {
    pub(crate) fn merge(&mut self, other: Self) {
        self.movers_total = self.movers_total.saturating_add(other.movers_total);
        self.moved_steps = self.moved_steps.saturating_add(other.moved_steps);
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn tick_movement(
    entities: &mut EntityStore,
    interner: &mut crate::sim::intern::StringInterner,
) {
    let empty_alliances: HouseAllianceMap = HouseAllianceMap::new();
    let mut rng: SimRng = SimRng::new(0);
    let mut empty_occupancy = crate::sim::occupancy::OccupancyGrid::new();
    let _ = tick_movement_with_grid(
        entities,
        None,
        &empty_alliances,
        &mut empty_occupancy,
        &mut rng,
        0,
        interner,
    );
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn tick_movement_with_grid(
    entities: &mut EntityStore,
    path_grid: Option<&PathGrid>,
    alliances: &HouseAllianceMap,
    occupancy: &mut crate::sim::occupancy::OccupancyGrid,
    rng: &mut SimRng,
    sim_tick: u64,
    interner: &mut crate::sim::intern::StringInterner,
) -> MovementTickStats {
    let mut sound_events: Vec<crate::sim::world::SimSoundEvent> = Vec::new();
    let mut raw_cell_occupation = crate::sim::occupancy::RawCellOccupationGrid::new();
    tick_movement_with_grids(
        entities,
        None,
        path_grid,
        alliances,
        occupancy,
        &mut raw_cell_occupation,
        rng,
        sim_tick,
        sim_tick as u32,
        None,
        None,
        None,
        &TerrainSpeedConfig::default(),
        interner,
        None,
        &mut sound_events,
    )
}

#[cfg(all(test, tests_sim_movement))]
mod balloon_hover_tests;
#[cfg(all(test, any(tests_sim_movement, tests_sim_h_o, tests_sim_combat_a_c)))]
pub(crate) mod bridge_layer_oracle_tests;
#[cfg(all(test, tests_sim_movement))]
mod ground_pose_tests;
#[cfg(all(test, tests_sim_movement))]
mod movement_bridge_retail_tests;
#[cfg(all(test, tests_sim_movement))]
mod movement_tests;

#[cfg(all(test, tests_sim_movement))]
mod foot_timer_migration_tests;

#[cfg(all(test, tests_sim_movement))]
mod drop_as_bomb_oracle_tests;

#[cfg(all(test, tests_sim_movement))]
mod paratrooper_crush_tests;
