use super::track_process::TrackFamily;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::front_vec::FrontVec;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::{GameEntity, NameNote};
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::movement::jumpjet_movement::jumpjet_stop_moving;
use crate::sim::movement::tunnel_process::tunnel_stop_moving;
use crate::sim::movement::walk_path::walk_stop_moving;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUp;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::fly_stop_moving;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
#[cfg(test)]
use crate::util::fixed_math::SimFixed;

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct NavigationState {

    #[serde(default)]
    neighbor_state: crate::sim::cell_neighbors::FootNeighborState,

    #[serde(default)]
    path_runtime: crate::sim::components::FootPathRuntime,

    #[serde(default)]
    path_replay: crate::sim::components::FootPathQueue,

    #[serde(default)]
    nav_com_aux: Option<NavTargetRef>,

    #[serde(default)]
    nav_com: Option<NavTargetRef>,

    #[serde(default)]
    suspended_nav_com: Option<NavTargetRef>,

    #[serde(default)]
    nav_queue: FrontVec<NavTargetRef>,

    #[serde(default)]
    nav_list: FrontVec<NavTargetRef>,

    #[serde(default)]
    nav_list_loops: bool,

    #[serde(default)]
    pending_destination_setter: bool,

    #[serde(default = "default_threat_avoidance_coefficient")]
    threat_avoidance_coefficient: crate::util::native_x87::NativeF64Bits,
}

const fn default_threat_avoidance_coefficient() -> crate::util::native_x87::NativeF64Bits {
    crate::util::native_x87::NativeF64Bits::POSITIVE_ZERO
}

impl Default for NavigationState {
    fn default() -> Self {
        Self::at_frame(0)
    }
}

impl NavigationState {
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_neighbor_state_for_test(
        &mut self,
        value: crate::sim::cell_neighbors::FootNeighborState,
    ) {
        self.neighbor_state = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_path_replay_for_test(&mut self, value: crate::sim::components::FootPathQueue) {
        self.path_replay = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_path_runtime_for_test(&mut self, value: crate::sim::components::FootPathRuntime) {
        self.path_runtime = value;
    }

    pub(crate) fn neighbor_state(&self) -> &crate::sim::cell_neighbors::FootNeighborState {
        &self.neighbor_state
    }

    pub(crate) fn neighbor_state_mut(
        &mut self,
    ) -> &mut crate::sim::cell_neighbors::FootNeighborState {
        &mut self.neighbor_state
    }

    pub fn path_runtime(&self) -> &crate::sim::components::FootPathRuntime {
        &self.path_runtime
    }

    pub(crate) fn path_runtime_mut(&mut self) -> &mut crate::sim::components::FootPathRuntime {
        &mut self.path_runtime
    }

    pub fn path_replay(&self) -> &crate::sim::components::FootPathQueue {
        &self.path_replay
    }

    pub(crate) fn path_replay_mut(&mut self) -> &mut crate::sim::components::FootPathQueue {
        &mut self.path_replay
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn path_runtime_mut_for_test(&mut self) -> &mut crate::sim::components::FootPathRuntime {
        &mut self.path_runtime
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn path_replay_mut_for_test(&mut self) -> &mut crate::sim::components::FootPathQueue {
        &mut self.path_replay
    }

    pub(crate) fn at_frame(frame: u32) -> Self {
        Self {
            neighbor_state: Default::default(),
            path_runtime: crate::sim::components::FootPathRuntime::at_frame(frame),
            path_replay: Default::default(),
            nav_com_aux: None,
            nav_com: None,
            suspended_nav_com: None,
            nav_queue: FrontVec::new(),
            nav_list: FrontVec::new(),
            nav_list_loops: false,
            pending_destination_setter: false,
            threat_avoidance_coefficient: default_threat_avoidance_coefficient(),
        }
    }

    pub fn nav_com(&self) -> Option<NavTargetRef> {
        self.nav_com
    }

    pub(crate) fn nav_com_aux(&self) -> Option<NavTargetRef> {
        self.nav_com_aux
    }

    pub fn suspended_nav_com(&self) -> Option<NavTargetRef> {
        self.suspended_nav_com
    }

    pub(crate) fn publish_nav_com(&mut self, nav_com: Option<NavTargetRef>, _: NameNote) {
        self.nav_com_aux = None;
        self.nav_com = nav_com;
        self.pending_destination_setter = false;
    }

    pub(crate) fn stop_moving(&mut self) {
        self.nav_com_aux = None;
        self.nav_com = None;
    }

    pub(crate) fn expire_nav_com(&mut self) {
        self.nav_com_aux = None;
        self.nav_com = None;
    }

    pub(crate) fn clear_nav_com_aux(&mut self) {
        self.nav_com_aux = None;
    }

    pub(crate) fn set_nav_com_aux(&mut self, target: Option<NavTargetRef>) {
        self.nav_com_aux = target;
    }

    pub(crate) fn store_nav_com(&mut self, nav_com: Option<NavTargetRef>, _: NameNote) {
        self.nav_com = nav_com;
    }

    pub(crate) fn suspend_nav_com(&mut self) {
        self.suspended_nav_com = self.nav_com;
    }

    pub(crate) fn clear_suspended_nav_com(&mut self) {
        self.suspended_nav_com = None;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_nav_com_for_test(&mut self, nav_com: Option<NavTargetRef>) {
        self.store_nav_com(nav_com, NameNote::fixture());
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_nav_com_aux_for_test(&mut self, nav_com_aux: Option<NavTargetRef>) {
        self.nav_com_aux = nav_com_aux;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_suspended_nav_com_for_test(&mut self, suspended_nav_com: Option<NavTargetRef>) {
        NameNote::fixture();
        self.suspended_nav_com = suspended_nav_com;
    }

    pub fn nav_queue(&self) -> &[NavTargetRef] {
        self.nav_queue.as_slice()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_nav_queue_for_test(&mut self, nav_queue: Vec<NavTargetRef>) {
        NameNote::fixture();
        self.nav_queue = FrontVec::from(nav_queue);
    }

    pub(crate) fn clear_nav_queue(&mut self) {
        self.nav_queue.clear();
    }

    pub(crate) fn push_nav_queue_front(&mut self, target: NavTargetRef, _: NameNote) {
        self.nav_queue.push_front(target);
    }

    pub(crate) fn pop_nav_queue_front(&mut self) -> Option<NavTargetRef> {
        self.nav_queue.pop_front()
    }

    pub(crate) fn append_nav_queue(&mut self, target: NavTargetRef, _: NameNote) {
        self.nav_queue.push(target);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn push_nav_queue_for_test(&mut self, target: NavTargetRef) {
        self.append_nav_queue(target, NameNote::fixture());
    }

    pub(crate) fn retain_nav_queue(&mut self, keep: impl FnMut(&NavTargetRef) -> bool) {
        self.nav_queue.retain(keep);
    }

    pub(crate) fn nav_list(&self) -> &[NavTargetRef] {
        self.nav_list.as_slice()
    }

    pub(crate) fn nav_list_loops(&self) -> bool {
        self.nav_list_loops
    }

    pub(crate) fn prepend_nav_list(&mut self, target: NavTargetRef, _: NameNote) {
        self.nav_list.push_front(target);
    }

    pub(crate) fn queue_nav_list(&mut self, target: NavTargetRef, names_self: bool, _: NameNote) {
        if names_self && !self.nav_list.is_empty() {
            self.nav_list_loops = true;
            return;
        }
        if self.nav_list.is_empty() {
            self.nav_list_loops = false;
        }
        self.nav_list.push(target);
    }

    pub(crate) fn rotate_nav_list(&mut self, head: NavTargetRef, _: NameNote) {
        if !self.nav_list.is_empty() {
            self.nav_list.pop_front();
        }
        if self.nav_list_loops {
            self.nav_list.push(head);
        }
    }

    pub(crate) fn clear_nav_list(&mut self) {
        self.nav_list.clear();
    }

    pub(crate) fn retain_nav_list(&mut self, keep: impl FnMut(&NavTargetRef) -> bool) {
        self.nav_list.retain(keep);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_nav_list_for_test(&mut self, nav_list: Vec<NavTargetRef>, loops: bool) {
        NameNote::fixture();
        self.nav_list = FrontVec::from(nav_list);
        self.nav_list_loops = loops;
    }

    pub(crate) fn pending_destination_setter(&self) -> bool {
        self.pending_destination_setter
    }

    pub(crate) fn owe_destination_setter(&mut self) {
        self.pending_destination_setter = true;
    }

    pub(crate) fn settle_destination_setter(&mut self) {
        self.pending_destination_setter = false;
    }

    pub(crate) fn destination_setter_owed(&self) -> bool {
        self.pending_destination_setter
    }

    pub(crate) fn take_destination_setter(&mut self) -> bool {
        std::mem::take(&mut self.pending_destination_setter)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_pending_destination_setter_for_test(&mut self, pending: bool) {
        self.pending_destination_setter = pending;
    }

    pub(crate) const fn path_threat_coefficient(&self) -> crate::util::native_x87::NativeF64Bits {
        self.threat_avoidance_coefficient
    }

    pub(crate) fn path_threat_coefficient_for_team(
        &self,
        avoids_threats: bool,
    ) -> crate::util::native_x87::NativeF64Bits {
        if avoids_threats {
            crate::util::native_x87::NativeF64Bits::ONE
        } else {
            self.path_threat_coefficient()
        }
    }

    pub(crate) fn retain_threat_avoidance_after_unlimbo(
        &mut self,
        coefficient: crate::util::native_x87::NativeF64Bits,
    ) {
        self.threat_avoidance_coefficient = coefficient;
    }
}

const WALK_BRIDGE_LIFT_PIXELS: i32 = 60;

const TRACK_STOP_TARGET_FRACTION: crate::util::native_x87::NativeF64Bits =
    crate::util::native_x87::NativeF64Bits::from_bits(0x3fd3_3333_4000_0000);

pub(crate) fn set_walk_destination_coord(
    entity: &mut GameEntity,
    coord: DriveCoord,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
) {
    let Some(kind @ (LocomotorKind::Walk | LocomotorKind::Mech)) =
        entity.locomotor.as_ref().map(|loco| loco.active_kind())
    else {
        return;
    };

    if entity.is_under_emp()
        || super::locomotor_owner::owner_is_warping(entity)
        || (kind == LocomotorKind::Mech && entity.parasite.is_paralyzed(binary_frame))
    {
        return;
    }
    let loco = entity
        .locomotor
        .as_mut()
        .expect("installed Move_To receiver");
    let mut coord = coord;
    if (kind == LocomotorKind::Mech || coord != super::foot_coordinate::NULL_COORD)
        && let Some(terrain) = terrain
    {
        let cell = terrain.native_cell_identity(((coord.x / 256) as i16, (coord.y / 256) as i16));
        if terrain.native_cell_flags(cell) & 0x100 != 0 {
            coord.z = coord
                .z
                .wrapping_add(crate::util::lepton::native_pixel_height_leptons(
                    WALK_BRIDGE_LIFT_PIXELS,
                ));
        }
    }
    if kind == LocomotorKind::Mech {
        loco.mech_move_to(coord);
    } else {
        loco.set_walk_destination(Some(coord));
    }
}

fn is_drive_locomotor(entity: &GameEntity) -> bool {
    entity
        .locomotor
        .as_ref()
        .is_some_and(|loco| matches!(loco.active_kind(), LocomotorKind::Drive))
}

fn is_ship_locomotor(entity: &GameEntity) -> bool {
    entity
        .locomotor
        .as_ref()
        .is_some_and(|loco| matches!(loco.active_kind(), LocomotorKind::Ship))
}

fn is_hover_locomotor(entity: &GameEntity) -> bool {
    entity
        .locomotor
        .as_ref()
        .is_some_and(|loco| matches!(loco.active_kind(), LocomotorKind::Hover))
}

pub(crate) fn target_cell_coord(
    rx: u16,
    ry: u16,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> DriveCoord {
    if let Some(cells) = cells {
        return crate::sim::cell_rect::native_cell_ref(cells, cells.lookup((rx as i16, ry as i16)))
            .get_coords();
    }

    let point = crate::sim::cell_kernel::cell_center(
        crate::sim::cell_kernel::CellCoordinate {
            x: i32::from(rx as i16),
            y: i32::from(ry as i16),
        },
        0,
    );
    DriveCoord {
        x: point.x,
        y: point.y,
        z: point.z,
    }
}

pub(crate) fn retained_cell_coord(
    rx: u16,
    ry: u16,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> DriveCoord {
    let Some(cells) = cells else {
        return target_cell_coord(rx, ry, None);
    };
    let identity = crate::sim::combat::TargetKind::Cell(rx, ry)
        .cell_identity(cells.terrain())
        .expect("Cell target has a Cell allocation identity");
    crate::sim::cell_rect::native_cell_ref(cells, identity).get_coords()
}

fn adjusted_destination(
    mut coord: DriveCoord,
    terrain: Option<&ResolvedTerrainGrid>,
) -> Option<DriveCoord> {
    if coord == (DriveCoord { x: 0, y: 0, z: 0 }) {
        return None;
    }
    if let Some(terrain) = terrain {
        let rx = (coord.x / 256) as i16;
        let ry = (coord.y / 256) as i16;
        let cell = terrain.native_cell_identity((rx, ry));
        let structural = terrain.native_cell_flags(cell) & 0x100 != 0;
        if structural {
            use crate::util::lepton::{BRIDGE_DECK_HEIGHT_LEPTONS, GROUND_LEVEL_HEIGHT_LEPTONS};

            let lift = terrain
                .corrected_high_bridge_deck_at(cell)
                .and_then(|deck| {
                    super::ground_pose::ground_surface_z_at(
                        [coord.x, coord.y],
                        false,
                        Some(terrain),
                        None,
                    )
                    .map(|ground| i32::from(deck) * GROUND_LEVEL_HEIGHT_LEPTONS - ground)
                })
                .unwrap_or(BRIDGE_DECK_HEIGHT_LEPTONS);
            coord.z = coord.z.wrapping_add(lift);
        }
    }
    Some(coord)
}

pub(super) fn refresh_drive_destination_coord(
    entity: &mut GameEntity,
    coord: DriveCoord,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
) -> bool {
    let Some(loco) = entity
        .locomotor
        .as_ref()
        .filter(|l| l.has_track_state(TrackFamily::Drive))
    else {
        return false;
    };
    let requested = (coord != (DriveCoord { x: 0, y: 0, z: 0 })).then_some(coord);
    if loco.track_destination(TrackFamily::Drive) == requested {
        return false;
    }
    drive_set_destination(entity, coord, terrain, binary_frame)
}

pub(crate) fn building_dock_cell(
    entities: &EntityStore,
    building_id: u64,
    requester: Option<u64>,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &crate::sim::intern::StringInterner,
) -> Option<(u16, u16)> {
    let coord =
        building_dock_coordinate(entities, building_id, requester, terrain, rules, interner)?;
    let cell = |value: i32| u16::try_from(value / 256).ok();
    Some((cell(coord.x)?, cell(coord.y)?))
}

pub(crate) fn building_dock_coordinate(
    entities: &EntityStore,
    building_id: u64,
    requester: Option<u64>,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &crate::sim::intern::StringInterner,
) -> Option<DriveCoord> {
    let building = entities.get(building_id)?;
    let object = interner.object_type(building.type_ref(), rules)?;
    super::building_coordinate::dock_coordinate(
        super::ground_pose::object_location(building, terrain),
        super::ground_pose::object_get_coords(building, terrain),
        object,
        &building.seldom.radio_contacts,
        requester,
        || {
            let id = requester.ok_or("Bunker dock coordinate needs a requester")?;
            let entity = entities
                .get(id)
                .ok_or_else(|| format!("Dock requester {id} disappeared"))?;
            Ok(super::ground_pose::object_get_coords(entity, terrain))
        },
    )
    .ok()
}

pub(crate) fn nav_target_coordinate(
    target: NavTargetRef,
    requester: Option<u64>,
    entity_store: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
) -> Result<DriveCoord, String> {
    let id = match target {
        NavTargetRef::Cell { rx, ry } => {
            return Ok(retained_cell_coord(
                rx,
                ry,
                terrain
                    .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
                    .as_ref(),
            ));
        }
        NavTargetRef::Object { id } => id,
    };
    let entities = entity_store;
    let Some(entity) = entities.get(id) else {

        let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        return super::ground_pose::target_get_coords(
            crate::sim::combat::TargetKind::Entity(id),
            entity_store,
            voxel_anims,
            terrain_objects,
            cells.as_ref(),
        )
        .ok_or_else(|| format!("NavCom coordinate target {id} disappeared"));
    };
    object_navigation_coordinate(entity, requester, terrain, rules, || {
        let id = requester.expect("Bunker only reads a non-null requester");
        let entity = entities
            .get(id)
            .ok_or_else(|| format!("Navigation requester {id} disappeared"))?;
        Ok(super::ground_pose::object_get_coords(entity, terrain))
    })
}

pub(crate) fn object_navigation_coordinate(
    entity: &GameEntity,
    requester: Option<u64>,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
    requester_coordinate: impl FnOnce() -> Result<DriveCoord, String>,
) -> Result<DriveCoord, String> {
    let id = entity.stable_id();
    if entity.category() == crate::map::entities::EntityCategory::Structure {
        let (rules, interner) =
            rules.ok_or_else(|| format!("Building {id} navigation requires type data"))?;
        let object = interner
            .object_type(entity.type_ref(), rules)
            .ok_or_else(|| format!("Building {id} navigation type disappeared"))?;
        return super::building_coordinate::navigation_coordinate(
            super::ground_pose::object_location(entity, terrain),
            super::ground_pose::object_get_coords(entity, terrain),
            object,
            &entity.seldom.radio_contacts,
            requester,
            requester_coordinate,
        );
    }
    super::foot_coordinate::navigation_coordinate(entity, terrain)
}

impl crate::sim::world::Simulation {

    pub fn navigation_target_coordinate(
        &self,
        target: NavTargetRef,
        requester: Option<u64>,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Result<DriveCoord, String> {
        navigation_target_coordinate(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            self.resolved_terrain.as_ref(),
            target,
            requester,
            rules,
        )
    }
}

pub fn navigation_target_coordinate(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    target: NavTargetRef,
    requester: Option<u64>,
    rules: &crate::rules::ruleset::RuleSet,
) -> Result<DriveCoord, String> {
    nav_target_coordinate(
        target,
        requester,
        entities,
        voxel_anims,
        terrain_objects,
        terrain,
        Some((rules, interner)),
    )
}

#[cfg(test)]
pub(crate) fn set_destination_internal_cell(
    entity: &mut GameEntity,
    target: (u16, u16),
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
) -> bool {
    let coord = target_cell_coord(
        target.0,
        target.1,
        resolved_terrain
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
            .as_ref(),
    );
    set_destination_internal_coord(
        entity,
        NavTargetRef::cell(target.0, target.1),
        coord,
        resolved_terrain,
        binary_frame,
    )
}

pub(crate) fn set_destination_internal_coord(
    entity: &mut GameEntity,
    target: NavTargetRef,
    coord: DriveCoord,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
) -> bool {
    publish_nav_com(entity, target);

    if is_drive_locomotor(entity) {
        drive_set_destination(entity, coord, resolved_terrain, binary_frame);
    } else if is_ship_locomotor(entity) {
        ship_set_destination(entity, coord, resolved_terrain, binary_frame);
    } else {
        use super::hover::HoverMoveTo;

        if is_hover_locomotor(entity)
            && entity
                .navigation
                .path_runtime()
                .movement_timer()
                .expired(binary_frame as i32)
        {
            entity
                .navigation
                .path_runtime_mut()
                .start_movement(binary_frame, 1);
        }
        match super::hover::hover_move_to(entity, coord, resolved_terrain, binary_frame) {
            HoverMoveTo::PathStepOwed => return true,
            HoverMoveTo::Done => {}
            HoverMoveTo::NotHover => {
                set_walk_destination_coord(entity, coord, resolved_terrain, binary_frame)
            }
        }
    }
    false
}

pub(crate) fn publish_nav_com(entity: &mut GameEntity, target: NavTargetRef) {
    let note = entity.note_names();
    entity.navigation.publish_nav_com(Some(target), note);
    entity.release_fire_particle_system();
}

pub(super) fn publish_null_nav_com(entity: &mut GameEntity) {
    let note = entity.note_names();
    entity.navigation.publish_nav_com(None, note);
}

fn drive_set_destination(
    entity: &mut GameEntity,
    destination: DriveCoord,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
) -> bool {

    if entity.parasite.is_paralyzed(binary_frame)
        || super::locomotor_owner::owner_is_warping(entity)
    {
        return false;
    }
    let destination = adjusted_destination(destination, terrain);
    let Some(loco) = entity.locomotor.as_mut() else {
        return false;
    };
    loco.ensure_installed_track_state();

    loco.store_track_destination(TrackFamily::Drive, destination)
}

pub(super) fn track_move_to(
    entity: &mut GameEntity,
    coord: DriveCoord,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
) {
    if is_drive_locomotor(entity) {
        drive_set_destination(entity, coord, terrain, binary_frame);
    } else if is_ship_locomotor(entity) {
        ship_set_destination(entity, coord, terrain, binary_frame);
    }
}

pub(crate) fn track_stop_moving(entity: &mut GameEntity) -> bool {
    if is_drive_locomotor(entity) {
        drive_stop_moving(entity);
    } else if is_ship_locomotor(entity) {
        ship_stop_moving(entity);
    } else {
        return super::hover::hover_stop_moving(entity);
    }
    true
}

pub(super) struct TrackFollowers {
    first: Option<u64>,
    current: u64,
    seen: std::collections::BTreeSet<u64>,
}

impl TrackFollowers {
    pub(super) fn new(head: u64, first: u64) -> Self {
        Self {
            first: Some(first),
            current: head,
            seen: std::collections::BTreeSet::from([head]),
        }
    }

    pub(super) fn next(&mut self, entities: &EntityStore) -> Option<u64> {
        let id = if let Some(first) = self.first.take() {
            first
        } else {
            let next = entities.get(self.current)?.unit_follower()?;
            if entities.get(next)?.unit_follower() == Some(next) {
                return None;
            }
            next
        };
        if !self.seen.insert(id) {
            return None;
        }
        self.current = id;
        Some(id)
    }
}

fn drive_stop_moving(entity: &mut GameEntity) {
    let Some(loco) = entity.locomotor.as_mut() else {
        return;
    };
    loco.ensure_installed_track_state();

    if let Some(target) = loco.track_target_fraction_native(TrackFamily::Drive) {
        loco.store_track_target_fraction_native(
            TrackFamily::Drive,
            stopped_target_fraction(target),
        );
    }
    loco.store_track_destination(TrackFamily::Drive, None);

}

fn ship_set_destination(
    entity: &mut GameEntity,
    destination: DriveCoord,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
) {

    if entity.parasite.is_paralyzed(binary_frame)
        || super::locomotor_owner::owner_is_warping(entity)
    {
        return;
    }
    let destination = adjusted_destination(destination, terrain);
    let Some(loco) = entity.locomotor.as_mut() else {
        return;
    };
    loco.ensure_installed_track_state();

    loco.store_track_destination(TrackFamily::Ship, destination);
}

fn ship_stop_moving(entity: &mut GameEntity) {
    let Some(loco) = entity.locomotor.as_mut() else {
        return;
    };
    loco.ensure_installed_track_state();

    if let Some(target) = loco.track_target_fraction_native(TrackFamily::Ship) {
        loco.store_track_target_fraction_native(TrackFamily::Ship, stopped_target_fraction(target));
    }
    loco.store_track_destination(TrackFamily::Ship, None);

}

impl crate::sim::world::Simulation {

    pub(super) fn ground_foot_move_to(
        &mut self,
        id: u64,
        requested: NavTargetRef,
        coord: DriveCoord,
        rules: &crate::rules::ruleset::RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Result<(), crate::sim::world::FrameAdvanceError> {
        if let Some(actor) = self.substrate.entities.get_mut(id)
            && set_destination_internal_coord(
                actor,
                requested,
                coord,
                self.resolved_terrain.as_ref(),
                self.session.binary_frame(),
            )
        {
            self.hover_move_to_path_step(id, rules, effects)?;
        }
        Ok(())
    }
}

pub(crate) fn begin_foot_destination(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    id: u64,
    nonnull: bool,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    let refused = nonnull
        && (entity.lift.swap_active()
            || entity.passenger_role().in_open_transport()
            || entity.bunker.link().installed_in().is_some());
    let holds = entity.lift.target().is_some();
    entities.get_mut(id).unwrap().navigation.clear_nav_com_aux();
    if refused {
        return false;
    }

    if nonnull && holds {
        call_follow_ups.push(CallFollowUp::ReleaseLift { id });
    }
    true
}

impl crate::sim::world::Simulation {

    #[cfg(test)]
    pub(crate) fn foot_null_destination(
        &mut self,
        id: u64,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        foot_null_destination(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &self.team_script_vm,
            &self.houses,
            self.zone_grid.as_ref(),
            &self.path_grid,
            &self.resolved_terrain,
            &self.shared_cell_dummy,
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            &self.trigger_runtime,
            id,
            rules,
        )
    }
}

pub(crate) fn foot_null_destination(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) {
    use crate::sim::mission::{MissionId, MissionType};
    let Some(entity) = substrate.entities.get_mut(id) else {
        return;
    };
    publish_null_nav_com(entity);
    substrate.lifted_null_destination(id);
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    let attack = MissionId::from_known(MissionType::Attack);
    let attacking_aircraft = entity.category() == crate::map::entities::EntityCategory::Aircraft
        && (entity.mission.current() == attack || entity.mission.queued() == attack)
        && entity.attack_target.target().is_some();
    if !attacking_aircraft {
        let left = substrate.call_follow_ups.len();
        locomotor_stop_moving(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            session,
            debug_tools,
            rng,
            fog,
            alliances,
            lifecycle_test_events,
            sounds,
            teams,
            houses,
            zone_grid,
            path_grid_slot,
            resolved_terrain,
            shared_cell_dummy,
            overlays,
            ares_firestorm,
            triggers,
            id,
            rules,
        )
        .unwrap_or_else(|cause| panic!("Foot null destination {id}: {cause}"));
        if substrate.call_follow_ups.len() > left {
            substrate
                .call_follow_ups
                .push(crate::sim::world::CallFollowUp::FootNullTail { id });
            return;
        }
        if let Some(entity) = substrate.entities.get_mut(id) {
            let note = entity.note_names();
            entity.navigation.store_nav_com(None, note);
        }
    }
    let timing = super::DestinationTiming::from_rules(session.binary_frame(), rules);
    if let Some(entity) = substrate.entities.get_mut(id) {
        timing.accept(entity);
    }
}

impl crate::sim::world::Simulation {

    #[cfg(test)]
    pub(crate) fn locomotor_stop_moving(
        &mut self,
        id: u64,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Result<(), String> {
        locomotor_stop_moving(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &self.team_script_vm,
            &self.houses,
            self.zone_grid.as_ref(),
            &self.path_grid,
            &self.resolved_terrain,
            &self.shared_cell_dummy,
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            &self.trigger_runtime,
            id,
            rules,
        )
    }
}

pub(crate) fn locomotor_stop_moving(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> Result<(), String> {
    if let Some(cars) = train_cars_to_stop(&substrate.entities, &*interner, id, rules) {

        let mut pending = vec![(id, cars)];
        let mut expanded = std::collections::BTreeSet::from([id]);
        while let Some((engine, cars)) = pending.last_mut() {
            if let Some(car) = cars.next(&substrate.entities) {
                if let Some(followers) =
                    train_cars_to_stop(&substrate.entities, &*interner, car, rules)
                    && expanded.insert(car)
                {
                    pending.push((car, followers));
                } else {
                    stop_active_locomotor(
                        playfield_bounds,
                        playfield_size_height,
                        object_placement_scope_depth,
                        substrate,
                        interner,
                        terrain_objects,
                        session,
                        debug_tools,
                        rng,
                        fog,
                        alliances,
                        lifecycle_test_events,
                        sounds,
                        teams,
                        houses,
                        zone_grid,
                        path_grid_slot,
                        resolved_terrain,
                        shared_cell_dummy,
                        overlays,
                        ares_firestorm,
                        triggers,
                        car,
                        rules,
                    )?;
                }
            } else {
                stop_active_locomotor(
                    playfield_bounds,
                    playfield_size_height,
                    object_placement_scope_depth,
                    substrate,
                    interner,
                    terrain_objects,
                    session,
                    debug_tools,
                    rng,
                    fog,
                    alliances,
                    lifecycle_test_events,
                    sounds,
                    teams,
                    houses,
                    zone_grid,
                    path_grid_slot,
                    resolved_terrain,
                    shared_cell_dummy,
                    overlays,
                    ares_firestorm,
                    triggers,
                    *engine,
                    rules,
                )?;
                pending.pop();
            }
        }
        Ok(())
    } else {
        stop_active_locomotor(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            session,
            debug_tools,
            rng,
            fog,
            alliances,
            lifecycle_test_events,
            sounds,
            teams,
            houses,
            zone_grid,
            path_grid_slot,
            resolved_terrain,
            shared_cell_dummy,
            overlays,
            ares_firestorm,
            triggers,
            id,
            rules,
        )
    }
}

fn train_cars_to_stop(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> Option<TrackFollowers> {
    let unit = entities.get(id)?;
    let first = unit.unit_follower()?;
    if unit.is_unit_follower() || !interner.object_type(unit.type_ref(), rules)?.is_train {
        return None;
    }
    let locomotor = unit.locomotor.as_ref()?;
    let family = TrackFamily::from_kind(locomotor.active_kind())?;
    let head = locomotor.track_head(family)?;
    (head.x != 0 || head.y != 0 || head.z != 0).then(|| TrackFollowers::new(id, first))
}

fn stop_active_locomotor(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> Result<(), String> {
    let Some(entity) = substrate.entities.get_mut(id) else {
        return Ok(());
    };
    let Some(kind) = entity.locomotor.as_ref().map(|loco| loco.active_kind()) else {
        return Ok(());
    };
    match kind {
        LocomotorKind::Drive | LocomotorKind::Ship | LocomotorKind::Hover => {
            track_stop_moving(entity);
        }
        LocomotorKind::Walk | LocomotorKind::Mech => walk_stop_moving(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            session,
            debug_tools,
            rng,
            fog,
            alliances,
            lifecycle_test_events,
            sounds,
            teams,
            houses,
            zone_grid,
            path_grid_slot,
            resolved_terrain,
            shared_cell_dummy,
            overlays,
            ares_firestorm,
            triggers,
            id,
            rules,
        )?,
        LocomotorKind::Jumpjet => {
            if !jumpjet_stop_moving(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                substrate,
                &*interner,
                terrain_objects,
                rng,
                houses,
                zone_grid,
                path_grid_slot,
                resolved_terrain,
                overlays,
                session.binary_frame(),
                id,
                rules,
            ) {
                log::debug!("Jumpjet {id} Stop_Moving lacks the map or rules");
            }
        }
        LocomotorKind::Teleport => super::teleport_movement::teleport_stop_moving(entity),
        LocomotorKind::Fly => {
            if !fly_stop_moving(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                &substrate.occupancy,
                &substrate.raw_cell_occupation,
                &substrate.entities,
                &mut substrate.call_follow_ups,
                &substrate.voxel_anims,
                &*interner,
                terrain_objects,
                session,
                rng,
                lifecycle_test_events,
                teams,
                houses,
                zone_grid,
                path_grid_slot.as_deref(),
                resolved_terrain.as_ref(),
                overlays,
                id,
                rules,
            ) {
                log::debug!("Fly {id} Stop_Moving lacks the rules");
            }
        }
        LocomotorKind::Rocket => {}
        LocomotorKind::Tunnel => tunnel_stop_moving(
            playfield_bounds,
            playfield_size_height,
            &substrate.occupancy,
            &substrate.raw_cell_occupation,
            &mut substrate.entities,
            &mut substrate.call_follow_ups,
            terrain_objects,
            zone_grid,
            path_grid_slot.as_deref(),
            resolved_terrain.as_ref(),
            overlays,
            session.binary_frame(),
            id,
        ),
    }
    Ok(())
}

#[cfg(all(test, tests_sim_movement))]
#[path = "track_destination_tests.rs"]
mod native_destination_tests;

fn stopped_target_fraction(
    target: crate::util::native_x87::NativeF64Bits,
) -> crate::util::native_x87::NativeF64Bits {
    use crate::util::native_x87::{
        MaskedX87Chop53 as X,
        MaskedX87Ordering::{Less, Unordered},
    };
    let target = X::load_f64(target);
    let floor = X::load_f64(TRACK_STOP_TARGET_FRACTION);
    X::store_f64_masked_chop(if matches!(X::compare(target, floor), Less | Unordered) {
        target
    } else {
        floor
    })
}
