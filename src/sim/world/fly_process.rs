use super::Simulation;
use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::air_movement::{self, AirMovementTickStats};
use crate::sim::movement::fly_height::{ARRIVAL_STOP, ARRIVAL_THREE_QUARTERS};

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::aircraft::aircraft_may_leave_map;
use crate::sim::entity_store::EntityStore;
use crate::sim::hunter_seeker::ares_hunter_seeker_detonate;
use crate::sim::hunter_seeker::ares_hunter_seeker_height;
use crate::sim::hunter_seeker::ares_hunter_seeker_update_target;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_ready_to_commence;
use crate::sim::movement::coord_cell;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::ground_pose;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::aircraft_move::aircraft_find_attack_cell;
use crate::sim::world::fly_landing::fly_building_at;
use crate::sim::world::shroud_refresh::deselect_over_player_shroud;
use crate::sim::world::sim_map_services::map_rect;
use crate::sim::world::sim_map_services::map_size_diamond;
use crate::sim::world::world_orders::house_is_human_player;
use crate::sim::world::world_spawn::is_evacuation_civilian;
use crate::util::native_x87::NativeF64Bits;

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "fly_process_tests.rs"]
mod tests;

const NULL_COORD: DriveCoord = DriveCoord { x: 0, y: 0, z: 0 };

const ARRIVAL_FACING_DISTANCE: i32 = 0x100;

const STRAFE_HOLD_DISTANCE: i32 = 0x300;
const STRAFE_HOLD_ANGLE: i32 = 0x2000;

const LANDING_DRIFT_STEP: i32 = 5;

const MAP_EDGE_PUSH: i32 = 0x80;
const MAP_EDGE_SCATTER: i32 = 0x40;

#[derive(Debug, Clone, Copy)]
pub(crate) struct FlyMapEdge {

    width: i32,
    height: i32,

    bounds: crate::sim::cell_rect::PlayfieldBounds,

    span: i32,
}

pub(crate) fn fly_map_edge(
    candidate: DriveCoord,
    edge: &FlyMapEdge,
    may_leave: bool,
    fly_by_aircraft: bool,
    rng: &mut SimRng,
) -> (DriveCoord, bool) {
    let in_bounds = |coord: DriveCoord| {
        crate::map::playfield::size_diamond_contains(edge.width, edge.height, coord_cell(coord))
    };
    if in_bounds(candidate) || !may_leave || fly_by_aircraft {
        return (candidate, true);
    }
    let (local_x, _) =
        crate::map::playfield::cell_to_local_packed(edge.bounds, coord_cell(candidate));
    let pushed = DriveCoord {
        x: if i32::from(local_x) >= edge.span / 2 {
            candidate.x.wrapping_sub(MAP_EDGE_PUSH)
        } else {
            candidate.x.wrapping_add(MAP_EDGE_PUSH)
        },
        ..candidate
    };
    if in_bounds(pushed) {
        return (pushed, true);
    }
    let (x, y) = crate::sim::combat::inviso_scatter::random_direction_coord(
        crate::map::cell_index::CellGrid::for_map_size(edge.width, edge.height),
        rng,
        pushed.x,
        pushed.y,
        MAP_EDGE_SCATTER,
        crate::sim::combat::inviso_scatter::RandomDirectionSnap::Preserve,
    );
    let scattered = DriveCoord { x, y, ..pushed };
    (scattered, in_bounds(scattered))
}

fn fly_type_flight_level(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> i32 {
    let entity = entities.get(id).expect("Fly owner");
    air_movement::type_flight_level(entity, Some((rules, interner)))
}

impl Simulation {

    pub(super) fn fly_process(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> AirMovementTickStats {
        let mut stats = AirMovementTickStats::default();
        let flight_level =
            fly_type_flight_level(&self.substrate.entities, &self.interner, id, rules);
        let Some(entity) = self.substrate.entities.get_mut(id) else {
            return stats;
        };
        entity.ensure_fly_secondary_facing();
        let living = entity.health.current() > 0;
        let Some(state) = entity
            .locomotor
            .as_mut()
            .and_then(|locomotor| locomotor.fly_runtime_mut())
        else {
            return stats;
        };
        state.restore_flight_level(flight_level);
        let in_phase = state.has_phase_callback();

        let in_phase = if rules.ares() && self.ares_hunter_seeker_process(id, rules, frame_effects)
        {
            self.substrate
                .entities
                .get(id)
                .and_then(|entity| entity.locomotor.as_ref())
                .and_then(|locomotor| locomotor.fly_runtime())
                .is_some_and(|state| state.has_phase_callback())
        } else {
            in_phase
        };
        if living
            && !in_phase
            && mission_ready_to_commence(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.interner,
                &self.houses,
                self.resolved_terrain.as_ref(),
                self.session.binary_frame(),
                id,
                rules,
            )
        {
            let _ = self
                .substrate
                .mission_commence_exact(id, self.session.binary_frame());
        }
        fly_spin_step(
            &mut self.substrate.entities,
            self.session.binary_frame(),
            id,
        );
        if self.fly_update_flight_motion(id, rules, registry, frame_effects) {
            stats.impact = true;
            return stats;
        }
        let Some(entity) = self.substrate.entities.get(id) else {
            return stats;
        };
        let Some(state) = entity
            .locomotor
            .as_ref()
            .filter(|locomotor| locomotor.is_powered())
            .and_then(|locomotor| locomotor.fly_runtime())
        else {
            return stats;
        };
        if !entity.lifecycle.object_alive() {
            return stats;
        }
        let destination = state.destination();
        if entity.health.current() > 0
            && destination != NULL_COORD
            && !state.has_phase_callback()
            && air_movement::current_fly_height(entity, self.resolved_terrain.as_ref()) > 0
        {
            self.fly_horizontal_step(id, destination, true, rules, frame_effects);

            self.apply_call_follow_ups(rules, frame_effects);
        }
        if self
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.health.current() > 0)
        {
            self.complete_fly_phase(id, rules, registry, frame_effects);
        }
        fly_playfield_latch(
            self.playfield_bounds(),
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            self.resolved_terrain.as_ref(),
            id,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        stats
    }
}

fn fly_spin_step(entities: &mut EntityStore, binary_frame: u32, id: u64) {
    let frame = binary_frame;
    let Some(entity) = entities
        .get_mut(id)
        .filter(|entity| entity.health.current() > 0)
    else {
        return;
    };
    let Some(turn) = entity.locomotor.as_mut().and_then(|locomotor| {
        let powered = locomotor.is_powered();
        locomotor
            .fly_runtime_mut()
            .and_then(|state| state.spin_step(powered))
    }) else {
        return;
    };
    let current = entity.body_facing.current(frame);
    entity.body_facing.snap(current.wrapping_add(turn), frame);
}

impl Simulation {

    fn fly_update_flight_motion(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(entity) = self.substrate.entities.get(id) else {
            return false;
        };
        let cell = coord_cell(ground_pose::object_location(
            entity,
            self.resolved_terrain.as_ref(),
        ));
        let moving_now = entity
            .locomotor
            .as_ref()
            .and_then(|locomotor| locomotor.fly_runtime())
            .is_some_and(crate::sim::movement::fly_height::FlyRuntime::is_moving_now);
        if cell != entity.air_tracker_cell() && moving_now {
            Self::aircraft_tracker_update_cell(&self.session, &mut self.substrate, id, cell);
        }
        let entity = self.substrate.entities.get_mut(id).unwrap();
        let mission = entity.mission.effective();
        if let Some(state) = entity
            .locomotor
            .as_mut()
            .and_then(|locomotor| locomotor.fly_runtime_mut())
        {
            state.prepare_process(mission);
        }
        if self.fly_crash_fall(id, rules, frame_effects) {
            return true;
        }

        if rules.ares() {
            ares_hunter_seeker_update_target(
                &mut self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                &self.shared_cell_dummy,
                self.session.binary_frame(),
                id,
                rules,
            );
        }
        self.substrate.fly_guard_to_move(id);
        let Some(entity) = self.substrate.entities.get(id) else {
            return false;
        };
        if crate::sim::movement::motion_query::is_moving(entity) != Some(true) {
            return false;
        }
        self.fly_flight_step(id, rules, registry, frame_effects);
        false
    }

    fn fly_flight_step(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let frame = self.session.binary_frame();
        foot_mark_remove(
            self.playfield_bounds(),
            &mut self.substrate,
            &self.interner,
            &mut self.lifecycle_test_events,
            &mut self.zone_grid,
            &mut self.path_grid,
            &self.structure_navigation_cells,
            &mut self.resolved_terrain,
            &mut self.overlay_grid,
            id,
            rules,
            registry,
        );
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        let object = self.interner.object_type(entity.type_ref(), rules);
        let dropship = object.is_some_and(|object| object.is_dropship);
        let location = ground_pose::object_location(entity, self.resolved_terrain.as_ref());
        let speed = air_movement::current_fly_speed(
            object.map_or(0, |object| {
                crate::util::fixed_math::ra2_speed_to_leptons_per_frame(object.speed)
            }),
            entity
                .locomotor
                .as_ref()
                .and_then(|locomotor| locomotor.fly_runtime())
                .map_or(NativeF64Bits::POSITIVE_ZERO, |state| state.current_speed()),
        );

        let mut candidate = location;
        if speed > 0 {
            let [x, y] = crate::util::native_trig::facing_step_world_xy(
                [location.x, location.y],
                entity.body_facing.current(frame),
                speed,
            );
            candidate = DriveCoord { x, y, ..location };
        }
        if let Some(coord) = fly_map_edge_admission(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.entities,
            &self.terrain_objects,
            &self.session,
            &mut self.scenario_rng,
            &self.team_script_vm,
            self.resolved_terrain.as_ref(),
            id,
            candidate,
            object,
        ) {
            ground_pose::foot_set_location(
                &mut self.substrate.entities,
                id,
                coord,
                rules,
                &self.interner,
            );
        }
        let terrain = self.resolved_terrain.as_ref();
        let entity = self.substrate.entities.get_mut(id).unwrap();
        let placed = ground_pose::object_location(entity, terrain);
        let destination = entity
            .locomotor
            .as_ref()
            .and_then(|locomotor| locomotor.fly_runtime())
            .map_or(NULL_COORD, |state| state.destination());
        let distance = crate::sim::cell_kernel::native_xy_distance(
            destination.x.wrapping_sub(placed.x),
            destination.y.wrapping_sub(placed.y),
        );
        let height =
            air_movement::update_fly_height(entity, terrain, Some((rules, &self.interner)));
        if height.descended() {
            Self::fly_landing_drift(
                &self.interner,
                &mut self.substrate,
                &self.resolved_terrain,
                id,
                rules,
            );
        }
        let terrain = self.resolved_terrain.as_ref();
        let rules_context = Some((rules, &*self.interner));
        let entity = self.substrate.entities.get_mut(id).unwrap();
        let facts = air_movement::fly_speed_facts(entity, distance, terrain, rules_context);
        if let Some(state) = entity
            .locomotor
            .as_mut()
            .and_then(|locomotor| locomotor.fly_runtime_mut())
        {
            state.write_target_speed(&facts);
        }
        if let Some(object) = object.filter(|_| dropship)
            && entity.health.current() > 0
            && entity
                .locomotor
                .as_ref()
                .and_then(|locomotor| locomotor.fly_runtime())
                .is_some_and(|state| state.current_speed_is_positive() && !state.taking_off())
        {
            entity
                .flight_attitude
                .approach(distance, object.slowdown_distance, object.pitch_angle);
        }
        if fly_landing_trigger(&self.substrate.entities, self.resolved_terrain.as_ref(), id) {
            self.begin_fly_landing(id, rules, frame_effects);
        }
        if let Some(entity) = self.substrate.entities.get_mut(id)
            && entity.health.current() > 0
            && let Some(state) = entity
                .locomotor
                .as_mut()
                .and_then(|locomotor| locomotor.fly_runtime_mut())
        {
            state.ramp_speed();
        }

        if self
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.lifecycle.object_alive() && !entity.lifecycle.in_limbo())
        {
            foot_mark_put(
                self.playfield_bounds(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &self.interner,
                &self.session,
                &self.fog,
                &mut self.lifecycle_test_events,
                &mut self.houses,
                &mut self.zone_grid,
                &mut self.path_grid,
                &self.structure_navigation_cells,
                &mut self.resolved_terrain,
                &mut self.overlay_grid,
                &mut self.power_states,
                &self.trigger_runtime,
                id,
                rules,
                registry,
            );
        }
    }
}

fn fly_map_edge_admission(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    teams: &TeamScriptVm,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    candidate: DriveCoord,
    object: Option<&ObjectType>,
) -> Option<DriveCoord> {
    let (Some((width, height)), Some(bounds), Some([_, _, span, _])) = (
        map_size_diamond(playfield_bounds, playfield_size_height),
        playfield_bounds,
        map_rect(playfield_bounds, playfield_size_height),
    ) else {
        return Some(candidate);
    };
    let aircraft = entities
        .get(id)
        .is_some_and(|entity| entity.category() == EntityCategory::Aircraft);
    let edge = FlyMapEdge {
        width,
        height,
        bounds,
        span,
    };
    let may_leave = aircraft
        && aircraft_may_leave_map(
            playfield_bounds,
            entities,
            terrain_objects,
            session,
            teams,
            terrain,
            id,
        );
    let (coord, placed) = fly_map_edge(
        candidate,
        &edge,
        may_leave,
        aircraft && object.is_some_and(|object| object.fly_by),
        &mut *rng,
    );
    placed.then_some(coord)
}

impl Simulation {

    fn fly_landing_drift(
        interner: &StringInterner,
        substrate: &mut ObjectSubstrate,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        rules: &RuleSet,
    ) {
        let Some(entity) = substrate.entities.get(id) else {
            return;
        };
        let destination = entity
            .locomotor
            .as_ref()
            .and_then(|locomotor| locomotor.fly_runtime())
            .map_or(NULL_COORD, |state| state.destination());
        if entity.health.current() <= 0 || destination == NULL_COORD {
            return;
        }
        let entering_helipad = entity.mission.effective()
            == MissionId::from_known(MissionType::Enter)
            && entity
                .navigation
                .nav_com()
                .and_then(|nav_com| match nav_com {
                    NavTargetRef::Cell { .. } => None,
                    NavTargetRef::Object { id } => substrate.entities.get(id),
                })
                .filter(|building| building.category() == EntityCategory::Structure)
                .and_then(|building| interner.object_type(building.type_ref(), rules))
                .is_some_and(|object| object.helipad);
        if entering_helipad {
            return;
        }
        let location = ground_pose::object_location(entity, resolved_terrain.as_ref());
        let (cell_x, cell_y) = coord_cell(destination);
        let centre = [
            i32::from(cell_x).wrapping_mul(256).wrapping_add(0x80),
            i32::from(cell_y).wrapping_mul(256).wrapping_add(0x80),
        ];
        let facing =
            crate::util::direction_tables::facing16_between([location.x, location.y], centre);
        let [x, y] = crate::util::native_trig::facing_step_world_xy(
            [location.x, location.y],
            facing,
            LANDING_DRIFT_STEP,
        );
        ground_pose::foot_set_location(
            &mut substrate.entities,
            id,
            DriveCoord { x, y, ..location },
            rules,
            interner,
        );
    }
}

fn fly_landing_trigger(
    entities: &EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    let Some(state) = entity
        .locomotor
        .as_ref()
        .and_then(|locomotor| locomotor.fly_runtime())
    else {
        return false;
    };
    let location = ground_pose::object_location(entity, terrain);
    !state.cruise_mode()
        && entity.health.current() > 0
        && !state.has_phase_callback()
        && coord_cell(state.destination()) == coord_cell(location)
        && state.target_speed_is_zero()
        && (entity.attack_target.target().is_none()
            || entity.ammo().map_or(-1, |ammo| ammo.current()) == 0)
}

impl Simulation {

    fn fly_horizontal_step(
        &mut self,
        id: u64,
        coord: DriveCoord,
        may_slow: bool,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> i32 {
        let frame = self.session.binary_frame();
        let Some(entity) = self.substrate.entities.get(id) else {
            return 0;
        };
        let object = self.interner.object_type(entity.type_ref(), rules);
        let aircraft = entity.category() == EntityCategory::Aircraft;
        let strafe = aircraft
            && object.is_some_and(|object| {
                crate::sim::combat::combat_weapon::aircraft_strafes(
                    rules,
                    object,
                    entity.veterancy.rank(),
                )
            });
        let locked = aircraft
            && entity
                .mission_leaf
                .as_aircraft()
                .is_some_and(|leaf| leaf.action_latch() != 0);
        let target = entity.attack_target.target();
        let ammo = entity.ammo().map_or(-1, |ammo| ammo.current());
        let hunter_seeker = object.is_some_and(|object| object.hunter_seeker);
        let armed = target.is_some() && ammo != 0;
        let may_slow = may_slow
            && !(aircraft && armed && strafe)
            && !(aircraft && object.is_some_and(|object| object.fly_by));

        let mut aim = coord;
        if !hunter_seeker
            && let Some(building) = fly_building_at(
                &self.substrate.occupancy,
                self.resolved_terrain.as_ref(),
                coord,
            )
        {
            if entity.seldom.radio_contacts.contains(building) {
                if let Some(dock) = crate::sim::movement::building_dock_coordinate(
                    &self.substrate.entities,
                    building,
                    Some(id),
                    self.resolved_terrain.as_ref(),
                    rules,
                    &self.interner,
                ) {
                    aim = dock;
                }
            } else if aircraft {
                aim = aircraft_find_attack_cell(
                    self.playfield_bounds(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.substrate.voxel_anims,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    *self.object_placement_scope_depth,
                    &mut self.scenario_rng,
                    &self.team_script_vm,
                    self.zone_grid.as_ref(),
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    id,
                    Some(NavTargetRef::object(building)),
                    rules,
                )
                .and_then(|cell| {
                    let cells = self
                        .resolved_terrain
                        .as_ref()
                        .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
                    ground_pose::target_get_coords(
                        TargetKind::from(cell),
                        &self.substrate.entities,
                        &self.substrate.voxel_anims,
                        &self.terrain_objects,
                        cells.as_ref(),
                    )
                })
                .unwrap_or(NULL_COORD);
            }
        }
        let entity = self.substrate.entities.get(id).unwrap();
        let terrain = self.resolved_terrain.as_ref();
        let owner = ground_pose::object_get_coords(entity, terrain);
        let distance = crate::sim::cell_kernel::native_xy_distance(
            owner.x.wrapping_sub(aim.x),
            owner.y.wrapping_sub(aim.y),
        );

        let toward =
            crate::util::direction_tables::facing16_between([owner.x, owner.y], [coord.x, coord.y]);
        let primary = (!locked
            && !(strafe
                && crate::sim::cell_kernel::native_xy_distance(
                    owner.x.wrapping_sub(coord.x),
                    owner.y.wrapping_sub(coord.y),
                ) <= STRAFE_HOLD_DISTANCE
                && i32::from(toward.wrapping_sub(entity.body_facing.current(frame)) as i16).abs()
                    > STRAFE_HOLD_ANGLE))
            .then_some(toward);

        let secondary = if distance < ARRIVAL_FACING_DISTANCE && may_slow && !hunter_seeker {
            match target.filter(|_| armed && !(aircraft && strafe)) {
                Some(target) => (!locked).then(|| {
                    let cells =
                        terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
                    let at = ground_pose::target_get_coords(
                        target,
                        &self.substrate.entities,
                        &self.substrate.voxel_anims,
                        &self.terrain_objects,
                        cells.as_ref(),
                    )
                    .unwrap_or(owner);
                    crate::util::direction_tables::facing16_between(
                        [owner.x, owner.y],
                        [at.x, at.y],
                    )
                }),
                None => {
                    let direction = if aircraft {
                        crate::sim::aircraft::landing_base::landing_direction(
                            entity,
                            &self.substrate.entities,
                            frame,
                            rules.general.pose_dir,
                        )
                        .wrapping_shl(13)
                    } else {
                        0
                    };
                    (!locked).then_some(direction as u16)
                }
            }
        } else {
            (!locked).then_some(toward)
        };

        let ares_level = if rules.ares() {
            match ares_hunter_seeker_height(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                &self.shared_cell_dummy,
                self.session.binary_frame(),
                id,
                rules,
            ) {
                crate::sim::hunter_seeker::HunterSeekerHeight::Stock => None,
                crate::sim::hunter_seeker::HunterSeekerHeight::Level(level) => Some(level),
                crate::sim::hunter_seeker::HunterSeekerHeight::Detonate => {
                    let entity = self.substrate.entities.get_mut(id).unwrap();
                    if let Some(primary) = primary {
                        entity.body_facing.set(primary, frame);
                    }
                    if let Some(secondary) = secondary {
                        entity.ensure_fly_secondary_facing();
                        if let Some(facing) = entity.barrel_facing.as_mut() {
                            facing.set(secondary, frame);
                        }
                    }
                    ares_hunter_seeker_detonate(
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &mut self.interner,
                        self.resolved_terrain.as_ref(),
                        id,
                        rules,
                    );
                    return 0;
                }
            }
        } else {
            None
        };
        let flight_level =
            fly_type_flight_level(&self.substrate.entities, &self.interner, id, rules);
        let entity = self.substrate.entities.get(id).unwrap();
        let state = entity
            .locomotor
            .as_ref()
            .and_then(|locomotor| locomotor.fly_runtime())
            .expect("Horizontal_Step owner flies");
        let cruise = state.cruise_mode();
        let level = if cruise && distance < ARRIVAL_THREE_QUARTERS {
            let destination = state.destination();
            let ground = ground_pose::ground_surface_z_at(
                [destination.x, destination.y],
                false,
                self.resolved_terrain.as_ref(),
                None,
            )
            .unwrap_or(0);
            destination.z.wrapping_sub(ground)
        } else if object
            .is_some_and(|object| object.is_dropship && distance < object.slowdown_distance)
        {

            flight_level / 3
        } else {
            flight_level
        };
        let level = ares_level.unwrap_or(level);
        let slow = air_movement::fly_speed_facts(
            entity,
            distance,
            self.resolved_terrain.as_ref(),
            Some((rules, &self.interner)),
        )
        .slow;
        let arrival = !hunter_seeker && air_movement::fly_may_slow(state.landing(), cruise, &slow);
        let land = arrival
            && distance < ARRIVAL_STOP
            && !cruise
            && state.current_speed_below_landing_threshold();

        let entity = self.substrate.entities.get_mut(id).unwrap();
        if let Some(primary) = primary {
            entity.body_facing.set(primary, frame);
        }
        if let Some(secondary) = secondary {
            entity.ensure_fly_secondary_facing();
            if let Some(facing) = entity.barrel_facing.as_mut() {
                facing.set(secondary, frame);
            }
        }
        let state = entity
            .locomotor
            .as_mut()
            .and_then(|locomotor| locomotor.fly_runtime_mut())
            .unwrap();
        state.set_flight_level(level);
        if arrival && may_slow {
            state.slow_for_arrival(distance);
        }
        if land {
            self.begin_fly_landing(id, rules, frame_effects);
        }

        deselect_over_player_shroud(
            &mut self.substrate.entities,
            &self.session,
            &self.fog,
            &mut self.lifecycle_outputs,
            self.resolved_terrain.as_ref(),
            id,
            |_, session, _, _, _, owner| house_is_human_player(session, &self.houses, owner),
        );
        distance
    }
}

fn fly_playfield_latch(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) {
    let Some(bounds) = playfield_bounds else {
        return;
    };
    let Some(entity) = entities.get(id) else {
        return;
    };
    let location = ground_pose::object_location(entity, terrain);
    let retreat = entity.mission.effective() == MissionId::from_known(MissionType::Retreat);
    if crate::sim::cell_rect::cell_is_in_playfield_leptons(
        (location.x, location.y, location.z),
        Some(bounds),
        terrain,
    ) {

        entities.get_mut(id).unwrap().in_playfield.enter();
        return;
    }
    if retreat {
        call_follow_ups.push(super::CallFollowUp::Teardown(super::Teardown::FlyRetreat {
            id,
        }));
    }
}

impl Simulation {

    pub(crate) fn fly_retreat_teardown(
        &mut self,
        id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let mut context = super::UninitContext::new(rules).with_effects(frame_effects);
        while let Some((passenger, _)) = self
            .substrate
            .entities
            .get_mut(id)
            .and_then(|owner| owner.passenger_role_mut().cargo_mut())
            .and_then(|cargo| cargo.unload_first())
        {
            if is_evacuation_civilian(&self.substrate.entities, &self.interner, passenger, rules) {
                let owner = self.substrate.entities.get(passenger).unwrap().owner();
                if let Some(house) = self.houses.get_mut(&owner) {
                    house.mark_civilians_evacuated();
                }
            }
            self.team_script_vm.mark_member_team_leaving_map(passenger);

            if let Some(passenger) = self.substrate.entities.get_mut(passenger) {
                passenger.passenger_role_mut().clear_carrier_relation();
            }
            self.uninit_with_context(passenger, context.reborrow());
        }
        self.team_script_vm.mark_member_team_leaving_map(id);
        self.stun(id, context.reborrow());
        self.uninit_with_context(id, context);
    }
}

impl crate::sim::world::ObjectSubstrate {

    fn fly_guard_to_move(&mut self, id: u64) {
        let Some(entity) = self.entities.get_mut(id) else {
            return;
        };
        let airport_bound = entity
            .locomotor
            .as_ref()
            .and_then(|locomotor| locomotor.fly_runtime())
            .is_none_or(|state| state.airport_bound());
        if entity.health.current() <= 0
            || entity.navigation.nav_com().is_none()
            || entity.mission.effective() != MissionId::from_known(MissionType::Guard)
            || entity.mission.queued() != MissionId::NONE
            || airport_bound
        {
            return;
        }
        crate::sim::mission::authority::queue_entity_mission_deferred(
            entity,
            MissionId::from_known(MissionType::Move),
        );
    }
}
