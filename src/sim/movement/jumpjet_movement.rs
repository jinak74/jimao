use super::foot_path::coord_cell;
#[path = "jumpjet_flight.rs"]
pub mod jumpjet_flight;

use crate::sim::cell_kernel::{WorldCoordinate, cell_center};
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::houses::Houses;
use crate::sim::mission::authority::mission_jumpjet_move_to_completion_exact;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::map_size_diamond;
use crate::util::lepton::lepton_to_cell_packed;
use jumpjet_flight::{FlightOwnerKind, STATE_ASCEND, STATE_DESCEND};

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct JumpjetRuntime {
    destination: DriveCoord,
    moving: bool,
    phase: i32,

    params: jumpjet_flight::JumpjetFlightParams,

    flight: jumpjet_flight::JumpjetFlight,

    #[serde(default)]
    landing_latched: bool,
}

impl Default for JumpjetRuntime {
    fn default() -> Self {
        Self {
            destination: Self::NULL,
            moving: false,
            phase: 0,
            params: Default::default(),
            flight: Default::default(),
            landing_latched: false,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct MoveToOutcome {

    pub lifted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StopOutcome {

    Idle,

    Retargeted(MoveToOutcome),

    SearchFailed,
}

pub(crate) trait JumpjetOrderHost {

    fn withdraw_landing(&mut self, destination: DriveCoord);

    fn owner_kind(&self) -> FlightOwnerKind;

    fn balloon_hover(&self) -> bool;

    fn mission_is_enter(&self) -> bool;

    fn location(&self) -> DriveCoord;

    fn stop_search(&mut self, seed: (i16, i16)) -> Option<(i16, i16)>;

    fn move_search(
        &mut self,
        seed: (i16, i16),
        alt: bool,
        allow_bridge: bool,
    ) -> Option<(i16, i16)>;

    fn cell_coords(&self, xy: [i32; 2]) -> [i32; 2];

    fn floor_height(&self, xy: [i32; 2]) -> i32;

    fn cell_high_bridge(&self, xy: [i32; 2]) -> bool;
    fn bridge_deck_z(&self, xy: [i32; 2], ground: i32) -> Option<i32> {
        self.cell_high_bridge(xy)
            .then(|| ground.wrapping_add(crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS))
    }

    fn infantry_destination(&mut self, centre: DriveCoord) -> Option<DriveCoord>;

    fn set_nav_com(&mut self, destination: DriveCoord);
}

pub(crate) fn owner_mission_is_enter(owner: &crate::sim::game_entity::GameEntity) -> bool {
    owner.mission.queued().raw() == 7 || owner.mission.effective().raw() == 7
}

fn unit_destination(centre: DriveCoord, host: &impl JumpjetOrderHost) -> DriveCoord {
    let [x, y] = host.cell_coords([centre.x, centre.y]);
    let ground = host.floor_height([x, y]);
    let z = host.bridge_deck_z([x, y], ground).unwrap_or(ground);
    DriveCoord { x, y, z }
}

impl JumpjetRuntime {
    pub(crate) const NULL: DriveCoord = DriveCoord { x: 0, y: 0, z: 0 };

    pub fn destination(&self) -> DriveCoord {
        self.destination
    }

    pub fn moving(&self) -> bool {
        self.moving
    }

    pub fn phase(&self) -> i32 {
        self.phase
    }

    pub fn params(&self) -> jumpjet_flight::JumpjetFlightParams {
        self.params
    }

    pub fn flight(&self) -> jumpjet_flight::JumpjetFlight {
        self.flight
    }

    pub fn landing_latched(&self) -> bool {
        self.landing_latched
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn with_destination_for_test(mut self, destination: DriveCoord) -> Self {
        self.destination = destination;
        self
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn with_moving_for_test(mut self, moving: bool) -> Self {
        self.moving = moving;
        self
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn with_phase_for_test(mut self, phase: i32) -> Self {
        self.phase = phase;
        self
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn with_params_for_test(
        mut self,
        params: jumpjet_flight::JumpjetFlightParams,
    ) -> Self {
        self.params = params;
        self
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn with_flight_for_test(mut self, flight: jumpjet_flight::JumpjetFlight) -> Self {
        self.flight = flight;
        self
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn with_landing_latched_for_test(mut self, landing_latched: bool) -> Self {
        self.landing_latched = landing_latched;
        self
    }

    pub(crate) fn coordinate(&self, current: DriveCoord) -> DriveCoord {
        if self.phase == 0 {
            current
        } else {
            self.destination
        }
    }

    pub(crate) fn link(&mut self, type_params: &crate::rules::jumpjet_params::JumpjetParams) {
        self.params = jumpjet_flight::JumpjetFlightParams::link(type_params);
        self.flight = jumpjet_flight::JumpjetFlight::linked(&self.params);
    }

    fn withdraw_landing(&mut self, host: &mut impl JumpjetOrderHost) {
        if self.destination != Self::NULL && self.phase != 0 && self.landing_latched {
            host.withdraw_landing(self.destination);
            self.landing_latched = false;
        }
    }

    fn mark_all_occupation_bits_remove(
        &mut self,
        current: DriveCoord,
        remove: impl FnOnce(DriveCoord),
    ) -> bool {
        let head = self.coordinate(current);
        if head == Self::NULL || (self.phase != 0 && !self.landing_latched) {
            return false;
        }
        remove(head);
        self.landing_latched = false;
        true
    }

    pub(crate) fn move_to(
        &mut self,
        request: DriveCoord,
        host: &mut impl JumpjetOrderHost,
    ) -> MoveToOutcome {
        self.withdraw_landing(host);
        self.destination = request;
        if request == Self::NULL {
            self.moving = false;
            return MoveToOutcome::default();
        }
        let unit = host.owner_kind() == FlightOwnerKind::Unit;
        let balloon = host.balloon_hover();
        let seed = coord_cell(request);
        let cell = if unit && !balloon {
            host.move_search(seed, false, false)
        } else {
            let alt = host.cell_high_bridge([request.x, request.y]);
            host.move_search(seed, alt, true)
        }
        .unwrap_or((0, 0));
        let centre = DriveCoord::from(cell_center(cell.into(), 0));
        let adjusted = if unit {
            Some(unit_destination(centre, host))
        } else {
            host.infantry_destination(centre)
        };
        let Some(adjusted) = adjusted.filter(|adjusted| *adjusted != Self::NULL) else {
            return MoveToOutcome::default();
        };
        let entering = host.mission_is_enter();
        if !unit || !(balloon || entering) {
            self.destination = adjusted;
        }
        if !entering {
            host.set_nav_com(self.destination);
        }
        self.moving = true;
        let lifted = self.phase == STATE_DESCEND;
        if lifted {
            self.phase = STATE_ASCEND;
            self.flight.lift_to(self.params.height());
        }
        MoveToOutcome { lifted }
    }

    pub(crate) fn stop_moving(&mut self, host: &mut impl JumpjetOrderHost) -> StopOutcome {
        if !self.moving {
            return StopOutcome::Idle;
        }
        self.withdraw_landing(host);
        let here = host.location();
        let Some(cell) = host.stop_search(coord_cell(here)) else {
            return StopOutcome::SearchFailed;
        };
        let WorldCoordinate { x, y, .. } = cell_center(cell.into(), 0);
        let ground = host.floor_height([x, y]);
        let z = host.bridge_deck_z([x, y], ground).unwrap_or(ground);
        StopOutcome::Retargeted(self.move_to(DriveCoord { x, y, z }, host))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn activate(&mut self) {
        if self.phase == 0 && self.moving {
            self.phase = 1;
        }
    }

    pub(crate) fn clear_failed_stop_destination(&mut self) {
        self.destination = Self::NULL;
    }
}

pub(crate) fn publish_owner_runtime(entities: &mut EntityStore, id: u64, runtime: &JumpjetRuntime) {
    *entities
        .get_mut(id)
        .and_then(|entity| entity.locomotor.as_mut())
        .and_then(|locomotor| locomotor.jumpjet_runtime_mut())
        .expect("Jumpjet owner call retains its installed instance") = runtime.clone();
}

pub(crate) fn reclaim_owner_runtime(entities: &EntityStore, id: u64, runtime: &mut JumpjetRuntime) {
    if let Some(installed) = entities
        .get(id)
        .and_then(|entity| entity.locomotor.as_ref())
        .and_then(|locomotor| locomotor.jumpjet_runtime())
    {
        runtime.clone_from(installed);
    }
}

pub(crate) fn installed_jumpjet_runtime(entities: &EntityStore, id: u64) -> Option<JumpjetRuntime> {
    Some(
        entities
            .get(id)?
            .locomotor
            .as_ref()?
            .jumpjet_runtime()?
            .clone(),
    )
}

pub(crate) fn reinstall_jumpjet_runtime(
    entities: &mut EntityStore,
    id: u64,
    runtime: JumpjetRuntime,
) {
    if let Some(installed) = entities
        .get_mut(id)
        .and_then(|entity| entity.locomotor.as_mut())
        .and_then(|locomotor| locomotor.jumpjet_runtime_mut())
    {
        *installed = runtime;
    }
}

pub(crate) fn infantry_destination_coordinate(
    input: DriveCoord,
    terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
    raw: &crate::sim::occupancy::RawCellOccupationGrid,
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    entities: &crate::sim::entity_store::EntityStore,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &crate::sim::intern::StringInterner,
    rng: &mut crate::sim::rng::SimRng,
) -> Option<DriveCoord> {
    let (slot, bridge) = super::bump_crush::pick_infantry_sublocation(
        Some(terrain),
        raw,
        occupancy,
        entities,
        rules,
        interner,
        rng,
        input,
    )?;
    let first_ground =
        super::ground_pose::ground_surface_z_at([input.x, input.y], false, Some(terrain), None)?;
    let mut adjusted = super::walk_head::selected_head(input, slot, first_ground, bridge);
    adjusted.z = super::ground_pose::ground_surface_z_at(
        [adjusted.x, adjusted.y],
        false,
        Some(terrain),
        None,
    )?;
    let selected_cell =
        terrain.native_cell_identity(((adjusted.x / 256) as i16, (adjusted.y / 256) as i16));
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    if cells.flags(selected_cell) & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL != 0 {
        adjusted.z = super::ground_pose::deck_surface_z(&cells, selected_cell, adjusted.z);
    }
    Some(adjusted)
}

struct WorldOrderHost<'a> {
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &'a mut ObjectSubstrate,
    interner: &'a crate::sim::intern::StringInterner,
    terrain_objects: &'a TerrainObjectStore,
    rng: &'a mut crate::sim::rng::SimRng,
    zone_grid: Option<&'a ZoneGrid>,
    path_grid_slot: &'a Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &'a Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&'a OverlayGrid>,
    binary_frame: u32,
    id: u64,
    rules: &'a crate::rules::ruleset::RuleSet,
}

impl WorldOrderHost<'_> {
    fn owner(&self) -> &crate::sim::game_entity::GameEntity {
        self.substrate
            .entities
            .get(self.id)
            .expect("Jumpjet order owner exists")
    }
    fn terrain(&self) -> &crate::map::resolved_terrain::ResolvedTerrainGrid {
        self.resolved_terrain
            .as_ref()
            .expect("Jumpjet order map admitted")
    }
    fn search(
        &self,
        seed: (i16, i16),
        passability: crate::sim::find_nearby_cell::PassabilityArgs,
        allow_bridge_cells: bool,
    ) -> Option<(i16, i16)> {
        use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint};
        nearby_passable_cell(
            self.playfield_bounds,
            self.playfield_size_height,
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            self.terrain_objects,
            self.zone_grid,
            self.path_grid_slot.as_deref(),
            self.resolved_terrain.as_ref(),
            self.overlays,
            self.binary_frame,
            (i32::from(seed.0), i32::from(seed.1)),
            NearbyArgs {
                allow_bridge_cells,
                ..NearbyArgs::plain(passability, NearbyFootprint::SINGLE)
            },
        )
        .filter(|cell| *cell != (0, 0))
        .map(|(x, y)| (x as i16, y as i16))
    }
    fn cell_identity(&self, xy: [i32; 2]) -> crate::map::cell_index::NativeCellIdentity {
        self.terrain()
            .native_cell_identity((lepton_to_cell_packed(xy[0]), lepton_to_cell_packed(xy[1])))
    }
}

impl JumpjetOrderHost for WorldOrderHost<'_> {
    fn withdraw_landing(&mut self, destination: DriveCoord) {
        Simulation::object_raw_receiver_at(
            &mut *self.substrate,
            self.path_grid_slot,
            self.resolved_terrain,
            self.id,
            destination,
            false,
            self.rules.ares_form(),
        );
    }
    fn owner_kind(&self) -> FlightOwnerKind {
        FlightOwnerKind::of(self.owner().category())
    }

    fn balloon_hover(&self) -> bool {
        self.owner().locomotor.as_ref().unwrap().balloon_hover()
    }
    fn mission_is_enter(&self) -> bool {
        owner_mission_is_enter(self.owner())
    }

    fn location(&self) -> DriveCoord {
        super::ground_pose::position_world_coord(&self.owner().position)
    }
    fn stop_search(&mut self, seed: (i16, i16)) -> Option<(i16, i16)> {
        let locomotor = self.owner().locomotor.as_ref().unwrap();
        let passability = crate::sim::find_nearby_cell::PassabilityArgs {
            speed_type: locomotor.speed_type(),
            required_zone_id: None,
            movement_zone: locomotor.movement_zone(),
            bridge_aware_zone: false,
        };
        self.search(seed, passability, true)
    }
    fn move_search(
        &mut self,
        seed: (i16, i16),
        alt: bool,
        allow_bridge: bool,
    ) -> Option<(i16, i16)> {
        self.search(
            seed,
            crate::sim::find_nearby_cell::PassabilityArgs {
                speed_type: crate::rules::locomotor_type::SpeedType::Hover,
                required_zone_id: None,
                movement_zone: crate::rules::locomotor_type::MovementZone::Fly,
                bridge_aware_zone: alt,
            },
            allow_bridge,
        )
    }
    fn cell_coords(&self, xy: [i32; 2]) -> [i32; 2] {
        let cell = self.terrain().native_cell_coord(self.cell_identity(xy));
        let WorldCoordinate { x, y, .. } = cell_center(cell.into(), 0);
        [x, y]
    }
    fn floor_height(&self, xy: [i32; 2]) -> i32 {
        super::ground_pose::ground_surface_z_at(xy, false, Some(self.terrain()), None).unwrap_or(0)
    }
    fn cell_high_bridge(&self, xy: [i32; 2]) -> bool {
        self.terrain().native_cell_flags(self.cell_identity(xy)) & 0x100 != 0
    }
    fn bridge_deck_z(&self, xy: [i32; 2], ground: i32) -> Option<i32> {
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(self.terrain());
        let cell = self.cell_identity(xy);
        (cells.flags(cell) & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL != 0)
            .then(|| super::ground_pose::deck_surface_z(&cells, cell, ground))
    }
    fn infantry_destination(&mut self, centre: DriveCoord) -> Option<DriveCoord> {
        infantry_destination_coordinate(
            centre,
            self.resolved_terrain.as_ref().unwrap(),
            &self.substrate.raw_cell_occupation,
            &self.substrate.occupancy,
            &self.substrate.entities,
            self.rules,
            self.interner,
            &mut *self.rng,
        )
    }

    fn set_nav_com(&mut self, destination: DriveCoord) {
        let (x, y) = self
            .terrain()
            .native_cell_coord(self.cell_identity([destination.x, destination.y]));
        let entity = self.substrate.entities.get_mut(self.id).unwrap();
        let note = entity.note_names();
        entity.navigation.store_nav_com(
            Some(crate::sim::components::NavTargetRef::cell(
                x as u16, y as u16,
            )),
            note,
        );
    }
}

impl Simulation {

    #[cfg(test)]
    pub(crate) fn with_jumpjet_process<R>(
        &mut self,
        id: u64,
        process: impl FnOnce(&mut JumpjetRuntime, &mut Simulation) -> R,
    ) -> Option<R> {
        let mut runtime = installed_jumpjet_runtime(&self.substrate.entities, id)?;
        let result = process(&mut runtime, self);
        reinstall_jumpjet_runtime(&mut self.substrate.entities, id, runtime);
        Some(result)
    }
}

pub(crate) fn release_jumpjet_occupation_before_foot_limbo(
    substrate: &mut ObjectSubstrate,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    ares: bool,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    if entity.lifecycle.in_limbo() {
        return;
    }
    let eligible = entity.locomotor.as_ref().is_some_and(|locomotor| {
        locomotor.active_kind() == crate::rules::locomotor_type::LocomotorKind::Jumpjet
    });
    if !eligible {
        return;
    }
    let current = super::ground_pose::position_world_coord(&entity.position);
    let Some(mut runtime) = installed_jumpjet_runtime(&substrate.entities, id) else {
        return;
    };
    runtime.mark_all_occupation_bits_remove(current, |head| {
        Simulation::object_raw_receiver_at(
            &mut *substrate,
            path_grid_slot,
            resolved_terrain,
            id,
            head,
            false,
            ares,
        );
    });
    reinstall_jumpjet_runtime(&mut substrate.entities, id, runtime);
}

fn run_jumpjet_order<R>(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    rng: &mut crate::sim::rng::SimRng,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
    order: impl FnOnce(&mut JumpjetRuntime, &mut WorldOrderHost<'_>) -> R,
) -> Option<R> {
    map_size_diamond(playfield_bounds, playfield_size_height)?;
    resolved_terrain.as_ref()?;
    let mut runtime = substrate
        .entities
        .get(id)?
        .locomotor
        .as_ref()?
        .jumpjet_runtime()?
        .clone();
    let mut host = WorldOrderHost {
        playfield_bounds,
        playfield_size_height,
        substrate: &mut *substrate,
        interner,
        terrain_objects,
        rng: &mut *rng,
        zone_grid,
        path_grid_slot,
        resolved_terrain,
        overlays,
        binary_frame,
        id,
        rules,
    };
    let result = order(&mut runtime, &mut host);
    if let Some(installed) = substrate
        .entities
        .get_mut(id)
        .and_then(|entity| entity.locomotor.as_mut())
        .and_then(|locomotor| locomotor.jumpjet_runtime_mut())
    {
        *installed = runtime;
    }
    Some(result)
}

pub(crate) fn jumpjet_move_to(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    rng: &mut crate::sim::rng::SimRng,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    request: DriveCoord,
    rules: &crate::rules::ruleset::RuleSet,
) -> Option<MoveToOutcome> {
    let outcome = run_jumpjet_order(
        playfield_bounds,
        playfield_size_height,
        substrate,
        interner,
        terrain_objects,
        rng,
        zone_grid,
        path_grid_slot,
        resolved_terrain,
        overlays,
        binary_frame,
        id,
        rules,
        |runtime, host| runtime.move_to(request, host),
    )?;
    if outcome.lifted {
        substrate.entities.get_mut(id)?.clear_landing_for_deploy();
        jumpjet_lift_ends_unload(
            &substrate.occupancy,
            &mut substrate.entities,
            interner,
            houses,
            resolved_terrain.as_ref(),
            binary_frame,
            id,
            rules,
        );
    }
    Some(outcome)
}

fn jumpjet_lift_ends_unload(
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    entities: &mut crate::sim::entity_store::EntityStore,
    interner: &crate::sim::intern::StringInterner,
    houses: &Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) {
    use crate::sim::mission::authority::LiveReadyInputProvider;
    let unloading = entities.get(id).is_some_and(|entity| {
        entity.mission.effective().known() == Some(crate::sim::mission::MissionType::Unload)
    });
    if !unloading {
        return;
    }
    let now = binary_frame;
    let _ = mission_jumpjet_move_to_completion_exact(
        occupancy,
        entities,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        now,
        &LiveReadyInputProvider { rules },
    );
}

pub(crate) fn jumpjet_stop_moving(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    rng: &mut crate::sim::rng::SimRng,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> bool {
    if object_placement_scope_active(object_placement_scope_depth) {
        return true;
    }
    let jumpjet = substrate.entities.get(id).is_some_and(|entity| {
        entity
            .locomotor
            .as_ref()
            .and_then(|locomotor| locomotor.jumpjet_runtime())
            .is_some()
    });
    if !jumpjet {
        return true;
    }
    match run_jumpjet_order(
        playfield_bounds,
        playfield_size_height,
        substrate,
        interner,
        terrain_objects,
        rng,
        zone_grid,
        path_grid_slot,
        resolved_terrain,
        overlays,
        binary_frame,
        id,
        rules,
        |runtime, host| runtime.stop_moving(host),
    ) {
        None => false,
        Some(StopOutcome::Idle) => true,
        Some(StopOutcome::Retargeted(moved)) => {
            if moved.lifted {
                if let Some(entity) = substrate.entities.get_mut(id) {
                    entity.clear_landing_for_deploy();
                }
                jumpjet_lift_ends_unload(
                    &substrate.occupancy,
                    &mut substrate.entities,
                    interner,
                    houses,
                    resolved_terrain.as_ref(),
                    binary_frame,
                    id,
                    rules,
                );
            }
            true
        }
        Some(StopOutcome::SearchFailed) => {
            jumpjet_failed_stop(&substrate.entities, &mut substrate.call_follow_ups, id);
            true
        }
    }
}

fn jumpjet_failed_stop(
    entities: &crate::sim::entity_store::EntityStore,
    call_follow_ups: &mut CallFollowUps,
    id: u64,
) {
    let Some(health) = entities.get(id).map(|e| e.health.current()) else {
        return;
    };
    if health <= 0 {
        return;
    }
    call_follow_ups.push(crate::sim::world::CallFollowUp::SelfDestruct {
        id,
        then: crate::sim::world::SelfDestructTail::JumpjetDestination,
    });
}

pub(super) fn jumpjet_foot_destination(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    rng: &mut crate::sim::rng::SimRng,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    requested: crate::sim::components::NavTargetRef,
    rules: &crate::rules::ruleset::RuleSet,
) -> bool {
    let Some(terrain) = resolved_terrain.as_ref() else {
        return false;
    };
    let input = match super::navcom::nav_target_coordinate(
        requested,
        Some(id),
        &substrate.entities,
        &substrate.voxel_anims,
        terrain_objects,
        Some(terrain),
        Some((rules, interner)),
    ) {
        Ok(input) => input,
        Err(cause) => {
            log::debug!("Jumpjet {id} destination refused: {cause}");
            return false;
        }
    };
    let entity = substrate.entities.get_mut(id).expect("selected mover");
    super::navcom::publish_nav_com(entity, requested);
    if jumpjet_move_to(
        playfield_bounds,
        playfield_size_height,
        substrate,
        interner,
        terrain_objects,
        rng,
        houses,
        zone_grid,
        path_grid_slot,
        resolved_terrain,
        overlays,
        binary_frame,
        id,
        input,
        rules,
    )
    .is_none()
    {
        return false;
    }
    if let Some(entity) = substrate.entities.get_mut(id) {

        super::DestinationTiming::from_rules(binary_frame, rules).accept(entity);
    }
    true
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;
    use crate::map::resolved_terrain::ResolvedTerrainGrid;
    use crate::sim::{
        entity_store::EntityStore,
        intern::{InternedId, StringInterner},
        occupancy::{OccupancyGrid, RawCellOccupationGrid},
        rng::SimRng,
    };
    use crate::util::forked::Forked;

    #[test]
    fn mark_all_occupation_remove_uses_the_retained_landing_head_and_null_gate() {
        let current = DriveCoord {
            x: 2688,
            y: 2688,
            z: 0,
        };
        let destination = DriveCoord {
            x: 3456,
            y: 2944,
            z: 0,
        };
        let mut calls = Vec::new();
        let mut runtime = JumpjetRuntime::default();
        assert!(runtime.mark_all_occupation_bits_remove(current, |head| calls.push(head)));
        runtime.phase = 4;
        runtime.destination = destination;
        assert!(!runtime.mark_all_occupation_bits_remove(current, |head| calls.push(head)));
        runtime.landing_latched = true;
        assert!(runtime.mark_all_occupation_bits_remove(current, |head| calls.push(head)));
        assert!(!runtime.landing_latched);
        runtime.destination = JumpjetRuntime::NULL;
        runtime.landing_latched = true;
        assert!(!runtime.mark_all_occupation_bits_remove(current, |head| calls.push(head)));
        assert!(runtime.landing_latched);
        assert_eq!(calls, [current, destination]);
    }

    struct CorpusHost<'a> {
        terrain: &'a ResolvedTerrainGrid,
        raw: &'a RawCellOccupationGrid,
        occupancy: &'a OccupancyGrid,
        entities: &'a EntityStore,
        interner: &'a StringInterner,
        rng: &'a mut SimRng,
        fail: bool,
    }

    impl JumpjetOrderHost for CorpusHost<'_> {
        fn withdraw_landing(&mut self, _destination: DriveCoord) {}
        fn owner_kind(&self) -> FlightOwnerKind {
            FlightOwnerKind::Infantry
        }
        fn balloon_hover(&self) -> bool {
            false
        }
        fn mission_is_enter(&self) -> bool {
            false
        }
        fn location(&self) -> DriveCoord {
            DriveCoord {
                x: 2496,
                y: 2624,
                z: 0,
            }
        }
        fn stop_search(&mut self, _seed: (i16, i16)) -> Option<(i16, i16)> {
            (!self.fail).then_some((10, 10))
        }
        fn move_search(
            &mut self,
            _seed: (i16, i16),
            _alt: bool,
            _allow_bridge: bool,
        ) -> Option<(i16, i16)> {
            (!self.fail).then_some((10, 10))
        }
        fn cell_coords(&self, xy: [i32; 2]) -> [i32; 2] {
            let cell = (lepton_to_cell_packed(xy[0]), lepton_to_cell_packed(xy[1]));
            let WorldCoordinate { x, y, .. } = cell_center(cell.into(), 0);
            [x, y]
        }
        fn floor_height(&self, xy: [i32; 2]) -> i32 {
            super::super::ground_pose::ground_surface_z_at(xy, false, Some(self.terrain), None)
                .unwrap_or(0)
        }
        fn cell_high_bridge(&self, xy: [i32; 2]) -> bool {
            let cell = self
                .terrain
                .native_cell_identity((lepton_to_cell_packed(xy[0]), lepton_to_cell_packed(xy[1])));
            self.terrain.native_cell_flags(cell) & 0x100 != 0
        }
        fn infantry_destination(&mut self, centre: DriveCoord) -> Option<DriveCoord> {
            infantry_destination_coordinate(
                centre,
                self.terrain,
                self.raw,
                self.occupancy,
                self.entities,
                crate::rules::ruleset::RuleSet::empty_for_test(),
                self.interner,
                self.rng,
            )
        }
        fn set_nav_com(&mut self, _destination: DriveCoord) {}
    }

}
