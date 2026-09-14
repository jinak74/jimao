use std::collections::{BTreeMap, BTreeSet};

use crate::sim::world::CallFollowUp;
use crate::sim::world::FrameEffects;
use serde::{Deserialize, Serialize};

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::mind_control_rules::CaptureReason;
use crate::rules::object_type::ObjectType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::anim_owner_coords;
use crate::sim::anim_class::destroy_anim;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::anim_class::{AnimId, AnimWorldCoord};
use crate::sim::building_entry::foot_enter_bio_reactor;
use crate::sim::building_entry::foot_enter_grinder;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::particles::spawn::spawn_particle_system;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::projectile::{ProjectileDetonation, ProjectileTarget};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::team_script_vm::leave_team;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUps;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::announce_building_capture;
use crate::sim::world::effective_shared_cell_dummy;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::house_is_human_player;
use crate::sim::world::{SimSoundEvent, Simulation};

const OVERLOAD_FIRST_CHECK_FRAMES: i32 = 30;

const RING_ANIM_DRAW_FLAGS: u32 = 0x600;

const BUILDING_RING_Z_ADJUST: i32 = -1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ControlNode {

    victim: u64,

    original_owner: InternedId,

    line_timer: crate::sim::timer::CdTimer,
}

#[derive(Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CaptureManagerState {

    max_control: i32,

    infinite: bool,

    nodes: Vec<ControlNode>,

    overload_sound_played: bool,

    overload_countdown: i32,

    overload_pip_countdown: i32,
}

impl Clone for CaptureManagerState {
    fn clone(&self) -> Self {
        Self {
            nodes: self.nodes.clone(),
            ..*self
        }
    }

    fn clone_from(&mut self, source: &Self) {
        let mut nodes = std::mem::take(&mut self.nodes);
        nodes.clone_from(&source.nodes);
        *self = Self { nodes, ..*source };
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CaptureManagerStore {
    records: BTreeMap<u64, CaptureManagerState>,
}

impl CaptureManagerStore {

    pub(crate) fn get(&self, controller: u64) -> Option<&CaptureManagerState> {
        self.records.get(&controller)
    }

    pub(crate) fn update<T>(
        &mut self,
        entities: &mut EntityStore,
        controller: u64,
        mut update: impl FnMut(&mut CaptureManagerState) -> T,
    ) -> Option<T> {
        let record = self.records.get_mut(&controller)?;
        let result = update(record);
        if entities
            .get(controller)
            .and_then(|entity| entity.capture_manager())
            == Some(&*record)
        {
            return Some(result);
        }
        if let Some(cached) = entities
            .get_mut(controller)
            .and_then(|entity| entity.capture_manager_mut())
        {
            cached.clone_from(record);
        } else if let Some(entity) = entities.get_mut(controller) {
            entity.install_capture_manager(Box::new(record.clone()));
        }
        Some(result)
    }

    pub(crate) fn import_cache(&mut self, entity: &GameEntity, controller: u64) {
        if let Some(manager) = entity.capture_manager().cloned() {
            self.records.insert(controller, manager);
        }
    }

    fn rebuild(&mut self, entities: &EntityStore) {
        let mut keep = BTreeSet::new();
        for (id, entity) in entities.iter_sorted() {
            let Some(manager) = entity.capture_manager() else {
                continue;
            };
            keep.insert(id);
            match self.records.entry(id) {
                std::collections::btree_map::Entry::Occupied(mut occupied) => {
                    occupied.get_mut().clone_from(manager);
                }
                std::collections::btree_map::Entry::Vacant(vacant) => {
                    vacant.insert(manager.clone());
                }
            }
        }
        self.records.retain(|id, _| keep.contains(id));
    }

    fn remove(&mut self, entities: &mut EntityStore, controller: u64) {
        self.records.remove(&controller);
        if let Some(entity) = entities.get_mut(controller) {
            entity.clear_capture_manager();
        }
    }
}

impl ObjectSubstrate {
    pub(crate) fn capture_manager(&self, controller: u64) -> Option<&CaptureManagerState> {
        self.capture_managers.get(controller).or_else(|| {
            self.entities
                .get(controller)
                .and_then(|entity| entity.capture_manager())
        })
    }

    pub(crate) fn update_capture_manager<T>(
        &mut self,
        controller: u64,
        update: impl FnMut(&mut CaptureManagerState) -> T,
    ) -> Option<T> {
        if self.capture_managers.get(controller).is_none() {
            self.import_capture_manager_cache(controller);
        }
        self.capture_managers
            .update(&mut self.entities, controller, update)
    }

    pub(crate) fn import_capture_manager_cache(&mut self, controller: u64) {
        if let Some(entity) = self.entities.get(controller) {
            self.capture_managers.import_cache(entity, controller);
        }
    }

    pub(crate) fn rebuild_capture_managers(&mut self) {
        self.capture_managers.rebuild(&self.entities);
        #[cfg(debug_assertions)]
        self.debug_assert_capture_managers();
    }

    pub(crate) fn remove_capture_manager(&mut self, controller: u64) {
        self.capture_managers.remove(&mut self.entities, controller);
    }

    #[cfg(debug_assertions)]
    pub(crate) fn debug_assert_capture_managers(&self) {
        for (id, entity) in self.entities.iter_sorted() {
            debug_assert_eq!(
                entity.capture_manager(),
                self.capture_managers.get(id),
                "capture manager cache differs from its authoritative record"
            );
        }
        debug_assert_eq!(
            self.capture_managers.records.len(),
            self.entities
                .iter_sorted()
                .filter(|(_, entity)| entity.capture_manager().is_some())
                .count(),
            "capture manager table contains a missing controller"
        );
    }
}

impl CaptureManagerState {

    pub(crate) fn restart_timers_after_load(&mut self, frame: i32) {
        for node in &mut self.nodes {
            node.line_timer.start(frame, 0);
        }
    }

    fn constructed(max_control: i32, infinite: bool) -> Self {
        Self {
            max_control,
            infinite,
            nodes: Vec::new(),
            overload_sound_played: false,
            overload_countdown: OVERLOAD_FIRST_CHECK_FRAMES,
            overload_pip_countdown: 0,
        }
    }

    pub fn is_full(&self, effective_count: i32) -> bool {
        !self.infinite && effective_count >= self.max_control
    }

    pub(crate) fn has_any(&self) -> bool {
        !self.nodes.is_empty()
    }

    pub fn count(&self) -> i32 {
        i32::try_from(self.nodes.len()).unwrap_or(i32::MAX)
    }

    pub fn max_control(&self) -> i32 {
        self.max_control
    }

    pub fn overload_pip_state(&self, effective_count: i32) -> Option<bool> {
        (self.infinite && effective_count > self.max_control)
            .then_some(self.overload_pip_countdown > 0)
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn controlled_total_size(&self, mut size_of: impl FnMut(u64) -> i32) -> i32 {
        self.nodes.iter().fold(0_i32, |total, node| {
            total.wrapping_add(size_of(node.victim))
        })
    }

    pub(crate) fn victims(&self) -> impl DoubleEndedIterator<Item = u64> + '_ {
        self.nodes.iter().map(|node| node.victim)
    }

    pub(crate) fn original_owner(&self, victim: u64) -> Option<InternedId> {
        self.nodes
            .iter()
            .rev()
            .find(|node| node.victim == victim)
            .map(|node| node.original_owner)
    }

    pub(crate) fn set_original_owner(&mut self, victim: u64, house: InternedId) {
        for node in self.nodes.iter_mut().rev() {
            if node.victim == victim {
                node.original_owner = house;
            }
        }
    }

    pub(crate) fn pointer_expired(&mut self, stable_id: u64) {
        self.nodes.retain(|node| node.victim != stable_id);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn with_victims_for_test(max_control: i32, infinite: bool, victims: &[u64]) -> Self {
        crate::sim::game_entity::NameNote::fixture();
        let mut state = Self::constructed(max_control, infinite);
        state.nodes = victims
            .iter()
            .map(|&victim| ControlNode {
                victim,
                original_owner: InternedId::default(),
                line_timer: Default::default(),
            })
            .collect();
        state
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn reverse_nodes_for_test(&mut self) {
        self.nodes.reverse();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn with_nodes_for_test(nodes: &[(u64, InternedId)]) -> Self {
        crate::sim::game_entity::NameNote::fixture();
        let mut state = Self::constructed(3, false);
        state.nodes = nodes
            .iter()
            .map(|&(victim, original_owner)| ControlNode {
                victim,
                original_owner,
                line_timer: Default::default(),
            })
            .collect();
        state
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureLinkCoordinates {

    pub victim: u64,
    pub from: crate::sim::components::DriveCoord,
    pub to: crate::sim::components::DriveCoord,
    pub owner: InternedId,

    #[cfg(feature = "phobos")]
    pub visible_to: crate::rules::phobos_shields::AffectedHouse,
}

impl Simulation {

    pub fn capture_link_coordinates(
        &self,
        id: u64,
        rules: &RuleSet,
    ) -> Vec<CaptureLinkCoordinates> {
        capture_link_coordinates(
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            self.resolved_terrain.as_ref(),
            &self.shared_cell_dummy,
            self.session.binary_frame(),
            id,
            rules,
        )
    }
}

pub fn capture_link_coordinates(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> Vec<CaptureLinkCoordinates> {
    capture_link_coordinates_inner(
        entities,
        interner,
        terrain_objects,
        terrain,
        shared_cell_dummy,
        binary_frame,
        id,
        rules,
        false,
    )
}

impl Simulation {

    pub fn selected_capture_link_coordinates(
        &self,
        id: u64,
        rules: &RuleSet,
    ) -> Vec<CaptureLinkCoordinates> {
        selected_capture_link_coordinates(
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            self.resolved_terrain.as_ref(),
            &self.shared_cell_dummy,
            self.session.binary_frame(),
            id,
            rules,
        )
    }
}

pub fn selected_capture_link_coordinates(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> Vec<CaptureLinkCoordinates> {
    let mut links = capture_link_coordinates_inner(
        entities,
        interner,
        terrain_objects,
        terrain,
        shared_cell_dummy,
        binary_frame,
        id,
        rules,
        false,
    );
    if !rules.npatch_fixes() {
        return links;
    }
    let Some(entity) = entities.get(id) else {
        return links;
    };
    if entity.capture_manager().is_some() {
        return links;
    }
    if let Some(cargo) = entity.passenger_role().cargo() {
        for passenger in cargo.passengers() {
            links.extend(capture_link_coordinates_inner(
                entities,
                interner,
                terrain_objects,
                terrain,
                shared_cell_dummy,
                binary_frame,
                *passenger,
                rules,
                true,
            ));
        }
    }
    links
}

fn capture_link_coordinates_inner(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
    force_selected: bool,
) -> Vec<CaptureLinkCoordinates> {
    use crate::rules::flh::Flh;
    use crate::sim::combat::fire_coord::{FireSource, fire_coordinate};
    use crate::sim::movement::ground_pose::position_world_coord;
    let Some(controller) = entities.get(id) else {
        return Vec::new();
    };
    let Some(manager) = controller.capture_manager() else {
        return Vec::new();
    };
    let Some(object) = interner.object_type(controller.type_ref(), rules) else {
        return Vec::new();
    };
    let selected = force_selected || controller.seldom.selection.is_selected();

    let origin = if rules.npatch_fixes() {
        outermost_transporter(entities, id).unwrap_or(id)
    } else {
        id
    };
    let Some(origin_entity) = entities.get(origin) else {
        return Vec::new();
    };
    #[cfg(feature = "phobos")]
    let visible_to = rules.mind_control_link_visible_to_house_for(object);

    effective_shared_cell_dummy(terrain, shared_cell_dummy).detached(|| {
        manager
            .nodes
            .iter()
            .enumerate()
            .rev()
            .filter_map(|(index, node)| {
                let victim = entities.get(node.victim)?;
                if !selected
                    && !victim.seldom.selection.is_selected()
                    && node.line_timer.remaining(binary_frame as i32) <= 0
                {
                    return None;
                }
                let victim_type = interner.object_type(victim.type_ref(), rules)?;
                let mut to = position_world_coord(&victim.position);
                to.z = to.z.wrapping_add(victim_type.lepton_mind_control_offset);
                let from = fire_coordinate(
                    entities,
                    interner,
                    terrain_objects,
                    terrain,
                    binary_frame,
                    rules,
                    &FireSource::of_entity_at(controller, origin_entity),
                    object,
                    -1 - (index % 5) as i32,
                    controller.seldom.weapon_burst.index() as u8,
                    Flh::default(),
                )
                .coord;
                Some(CaptureLinkCoordinates {
                    victim: node.victim,
                    from: crate::sim::components::DriveCoord {
                        x: from.x,
                        y: from.y,
                        z: from.z,
                    },
                    to,
                    owner: controller.owner(),
                    #[cfg(feature = "phobos")]
                    visible_to,
                })
            })
            .collect()
    })
}

impl Simulation {

    pub fn is_object_cloaked(&self, id: u64) -> bool {
        is_object_cloaked(&self.substrate.entities, id)
    }
}

pub fn is_object_cloaked(entities: &EntityStore, id: u64) -> bool {
    entities
        .get(id)
        .and_then(|entity| entity.cloak())
        .is_some_and(|cloak| cloak.state() != 0)
}

pub(crate) fn outermost_transporter(entities: &EntityStore, id: u64) -> Option<u64> {
    let mut current = id;
    for _ in 0..8 {
        let Some(next) = entities
            .get(current)
            .and_then(|entity| entity.passenger_role().transporter())
        else {
            break;
        };
        if next == id || entities.get(next).is_none() {
            break;
        }
        current = next;
    }
    (current != id).then_some(current)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MindControlLink {
    controller: Option<u64>,
    ring_anim: Option<AnimId>,

    permanent: bool,

    #[serde(default)]
    house_controller: Option<InternedId>,

    #[serde(default)]
    house_original_owner: Option<InternedId>,
}

impl std::hash::Hash for MindControlLink {
    fn hash<H: std::hash::Hasher>(&self, hasher: &mut H) {
        self.controller.hash(hasher);
        self.ring_anim.hash(hasher);
        if self.permanent {
            0x2c4_u32.hash(hasher);
        }
        if self.house_controller.is_some() || self.house_original_owner.is_some() {
            b"trigger-house-control-v1".hash(hasher);
            self.house_controller.hash(hasher);
            self.house_original_owner.hash(hasher);
        }
    }
}

impl MindControlLink {

    pub(crate) fn anim_pointer_expired(&mut self, animation: AnimId) {
        if self.ring_anim == Some(animation) {
            self.ring_anim = None;
        }
    }

    pub fn is_mind_controlled(&self) -> bool {
        self.controller.is_some() || self.permanent
    }

    pub fn controller(&self) -> Option<u64> {
        self.controller
    }

    pub(crate) fn permanent(&self) -> bool {
        self.permanent
    }

    pub(crate) fn house_controller(&self) -> Option<InternedId> {
        self.house_controller
    }

    pub(crate) fn clear_house_controller(&mut self) {
        self.house_controller = None;
    }

    pub(crate) fn house_original_owner(&self) -> Option<InternedId> {
        self.house_original_owner
    }

    pub(crate) fn clear_house_original_owner_on_owner_change(&mut self) {
        self.house_original_owner = None;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn controlled_by_for_test(controller: u64) -> Self {
        Self {
            controller: Some(controller),
            ..Self::default()
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn controlled_by_house_for_test(
        controller: InternedId,
        original: InternedId,
    ) -> Self {
        Self {
            house_controller: Some(controller),
            house_original_owner: Some(original),
            ..Self::default()
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn permanent_for_test() -> Self {
        Self {
            permanent: true,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CaptureVictimFacts {
    owner: InternedId,
    capturable: bool,

    mind_control_size: i32,
}

impl CaptureVictimFacts {

    pub(crate) fn of(target: &GameEntity, target_obj: &ObjectType, frame: u32, ares: bool) -> Self {

        let refused = target_obj.immune_to_psionics
            || (target.category() == EntityCategory::Unit
                && target.bunker.link().installed_in().is_some())
            || target.seldom.mind_control.is_mind_controlled()
            || target.seldom.mind_control.house_controller.is_some()
            || crate::sim::superweapon::invulnerability::is_invulnerable(
                target.invulnerability.as_ref(),
                frame,
            )

            || matches!(
                target.mission.current().known(),
                Some(MissionType::Construction | MissionType::Selling)
            );

        let refused = refused || (ares && target.driver_killed());
        #[cfg(feature = "phobos")]
        let mind_control_size = target_obj.mind_control_size;
        #[cfg(not(feature = "phobos"))]
        let mind_control_size = 1;
        Self {
            owner: target.owner(),
            capturable: !refused,
            mind_control_size,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CaptureControllerFacts {
    owner: InternedId,
    max_control: i32,
    count: i32,
    total_size: i32,
    infinite: bool,
    ignore_size: bool,
    release_victim: bool,
}

impl CaptureControllerFacts {

    pub(crate) fn of(
        entities: &EntityStore,
        interner: &StringInterner,
        controller: &GameEntity,
        rules: &RuleSet,
    ) -> Option<Self> {
        #[cfg(not(feature = "phobos"))]
        let _ = interner;
        #[cfg(not(feature = "phobos"))]
        let _ = entities;
        let manager = controller.capture_manager()?;
        #[cfg(feature = "phobos")]
        let (ignore_size, release_victim) = {
            let object = interner.object_type(controller.type_ref(), rules)?;
            (
                rules.mind_control_ignore_size_for(object),
                rules.multi_mind_control_release_victim_for(object),
            )
        };
        #[cfg(not(feature = "phobos"))]
        let (ignore_size, release_victim) = {
            let _ = rules;
            (true, false)
        };

        #[cfg(feature = "phobos")]
        let total_size = if manager.infinite || manager.max_control == 1 || ignore_size {
            0
        } else {
            manager.controlled_total_size(|victim| {
                mind_control_size_of(entities, interner, victim, rules)
            })
        };
        #[cfg(not(feature = "phobos"))]
        let total_size = 0;
        Some(Self {
            owner: controller.owner(),
            max_control: manager.max_control,
            count: manager.count(),
            total_size,
            infinite: manager.infinite,
            ignore_size,
            release_victim,
        })
    }
}

pub(crate) fn can_capture_facts(
    controller: CaptureControllerFacts,
    victim: CaptureVictimFacts,
) -> bool {
    victim.owner != controller.owner && victim.capturable && capacity_admits(controller, victim)
}

#[cfg(feature = "phobos")]
fn capacity_admits(controller: CaptureControllerFacts, victim: CaptureVictimFacts) -> bool {
    if controller.max_control <= 0 {
        return false;
    }
    if controller.infinite || controller.max_control == 1 {
        return true;
    }
    if controller.ignore_size {
        !(controller.count >= controller.max_control && !controller.release_victim)
    } else {
        let available = if controller.release_victim {
            controller.max_control
        } else {
            controller.max_control - controller.total_size
        };
        victim.mind_control_size <= available
    }
}

#[cfg(not(feature = "phobos"))]
fn capacity_admits(controller: CaptureControllerFacts, _victim: CaptureVictimFacts) -> bool {
    controller.infinite || controller.count < controller.max_control || controller.max_control == 1
}

pub(crate) fn init_capture_manager(
    object_type: &ObjectType,
    rules: &RuleSet,
) -> Option<CaptureManagerState> {
    let weapon_name =
        crate::sim::combat::combat_weapon::weapon_for_index(object_type, 0, 0)?.weapon_id?;
    let weapon = rules.weapon(weapon_name)?;
    let warhead = rules.weapon_warhead(weapon)?;
    warhead.mind_control.then(|| {
        if rules.ra2() {

            CaptureManagerState::constructed(1, false)
        } else {
            CaptureManagerState::constructed(weapon.damage, weapon.infinite_mind_control)
        }
    })
}

impl Simulation {

    pub(crate) fn control_house_buildings(
        &mut self,
        incoming: InternedId,
        selected: InternedId,
        restore: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let source = if restore { incoming } else { selected };
        let destination = if restore { selected } else { incoming };
        let mut count = self
            .houses
            .get(&source)
            .map_or(0, |house| house.base_projection().buildings().len());
        while count != 0 {
            count -= 1;
            let Some(id) = self
                .houses
                .get(&source)
                .and_then(|house| house.base_projection().buildings().get(count))
                .copied()
            else {
                continue;
            };
            if restore
                && self.substrate.entities.get(id).is_none_or(|entity| {
                    entity.seldom.mind_control.house_original_owner != Some(selected)
                })
            {
                continue;
            }
            self.change_owner_with_rules(id, destination, rules, registry, frame_effects);
            if let Some(entity) = self.substrate.entities.get_mut(id) {

                entity.seldom.mind_control.house_original_owner = (!restore).then_some(selected);
                entity.seldom.mind_control.house_controller = (!restore).then_some(incoming);
            }
        }
    }
}

#[cfg(feature = "phobos")]
fn mind_control_size_of(
    entities: &EntityStore,
    interner: &StringInterner,
    victim: u64,
    rules: &RuleSet,
) -> i32 {
    entities
        .get(victim)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .map_or(0, |object| object.mind_control_size)
}

impl Simulation {

    #[cfg(feature = "phobos")]
    pub fn capture_effective_count(&self, controller_id: u64, rules: &RuleSet) -> Option<i32> {
        capture_effective_count(
            &self.substrate.entities,
            &self.interner,
            controller_id,
            rules,
        )
    }
}

#[cfg(feature = "phobos")]
pub fn capture_effective_count(
    entities: &EntityStore,
    interner: &StringInterner,
    controller_id: u64,
    rules: &RuleSet,
) -> Option<i32> {
    let controller = entities.get(controller_id)?;
    let object = interner.object_type(controller.type_ref(), rules)?;
    let manager = controller.capture_manager()?;
    Some(if rules.mind_control_ignore_size_for(object) {
        manager.count()
    } else {
        manager
            .controlled_total_size(|victim| mind_control_size_of(entities, interner, victim, rules))
    })
}

impl Simulation {

    #[cfg(not(feature = "phobos"))]
    pub fn capture_effective_count(&self, controller_id: u64, _rules: &RuleSet) -> Option<i32> {
        capture_effective_count(
            &self.substrate.entities,
            &self.interner,
            controller_id,
            _rules,
        )
    }
}

#[cfg(not(feature = "phobos"))]
pub fn capture_effective_count(
    entities: &EntityStore,
    _interner: &StringInterner,
    controller_id: u64,
    _rules: &RuleSet,
) -> Option<i32> {
    entities
        .get(controller_id)?
        .capture_manager()
        .map(CaptureManagerState::count)
}

pub(crate) fn capture_manager_is_full(
    entities: &EntityStore,
    interner: &StringInterner,
    controller_id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(manager) = entities
        .get(controller_id)
        .and_then(|controller| controller.capture_manager())
    else {
        return false;
    };
    let count = capture_effective_count(entities, interner, controller_id, rules)
        .unwrap_or_else(|| manager.count());
    manager.is_full(count)
}

impl Simulation {

    #[cfg(feature = "phobos")]
    pub(crate) fn apply_mind_control_range_limit(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(controller_id) = self
            .substrate
            .entities
            .get(id)
            .and_then(|victim| victim.seldom.mind_control.controller)
        else {
            return;
        };
        let Some(controller) = self.substrate.entities.get(controller_id) else {
            return;
        };
        let Some(object) = self.object_type(controller.type_ref(), rules) else {
            return;
        };
        let limit = object.mind_control_range_limit;
        if limit <= 0 {
            return;
        }
        let distance = crate::sim::combat::object_distance_to(
            controller_id,
            &crate::sim::combat::TargetKind::Entity(id),
            &self.substrate.entities,
            &self.terrain_objects,
            &self.projectiles,
            self.resolved_terrain.as_ref(),
        );
        if distance.is_some_and(|distance| distance > limit) {
            self.free_unit(controller_id, id, rules, registry, frame_effects);
        }
    }

    #[cfg(test)]
    pub(crate) fn can_capture(&self, controller_id: u64, target_id: u64, rules: &RuleSet) -> bool {
        can_capture(
            &self.substrate.entities,
            &self.interner,
            self.session.binary_frame(),
            controller_id,
            target_id,
            rules,
        )
    }
}

pub(crate) fn can_capture(
    entities: &EntityStore,
    interner: &StringInterner,
    binary_frame: u32,
    controller_id: u64,
    target_id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(controller) = entities.get(controller_id) else {
        return false;
    };
    let Some(controller) = CaptureControllerFacts::of(entities, interner, controller, rules) else {
        return false;
    };
    let Some(target) = entities.get(target_id) else {
        return false;
    };
    let Some(target_obj) = interner.object_type(target.type_ref(), rules) else {
        return false;
    };
    can_capture_facts(
        controller,
        CaptureVictimFacts::of(target, target_obj, binary_frame, rules.ares_form()),
    )
}

fn announce_controlled_building(
    entities: &EntityStore,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    target_id: u64,
    new_owner: InternedId,
    rules: &RuleSet,
) {
    if entities
        .get(target_id)
        .is_some_and(|target| target.category() == EntityCategory::Structure)
    {
        announce_building_capture(
            entities, interner, session, sounds, houses, target_id, new_owner, rules,
        );
    }
}

impl Simulation {

    pub(crate) fn capture_unit(
        &mut self,
        controller_id: u64,
        target_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        self.capture_unit_with_ring(
            controller_id,
            target_id,
            None,
            rules,
            registry,
            frame_effects,
        )
    }

    #[cfg(feature = "phobos")]
    fn phobos_release_before_capture(
        &mut self,
        controller_id: u64,
        target_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(controller) = self.substrate.entities.get(controller_id) else {
            return false;
        };
        let (Some(controller_object), Some(manager)) = (
            self.object_type(controller.type_ref(), rules),
            controller.capture_manager(),
        ) else {
            return false;
        };
        let ignore_size = rules.mind_control_ignore_size_for(controller_object);
        let release_victim = rules.multi_mind_control_release_victim_for(controller_object);
        let (max_control, infinite) = (manager.max_control, manager.infinite);
        let Some(target_size) = self
            .substrate
            .entities
            .get(target_id)
            .and_then(|target| self.object_type(target.type_ref(), rules))
            .map(|object| object.mind_control_size)
        else {
            return false;
        };
        if infinite {
            return true;
        }
        loop {
            let Some(manager) = self
                .substrate
                .entities
                .get(controller_id)
                .and_then(|controller| controller.capture_manager())
            else {
                break;
            };
            let count = manager.count();
            let Some(first) = manager.nodes.first().map(|node| node.victim) else {
                break;
            };
            let should_release = if max_control == 1 {
                count == 1
            } else if !release_victim {
                false
            } else if ignore_size {
                count == max_control
            } else {
                let total = manager.controlled_total_size(|victim| {
                    mind_control_size_of(&self.substrate.entities, &self.interner, victim, rules)
                });
                target_size > max_control - total
            };
            if !should_release
                || !self.free_unit(controller_id, first, rules, registry, frame_effects)
            {
                break;
            }
        }
        true
    }

    pub(crate) fn capture_unit_with_ring(
        &mut self,
        controller_id: u64,
        target_id: u64,
        ring_anim: Option<&str>,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        if !can_capture(
            &self.substrate.entities,
            &self.interner,
            self.session.binary_frame(),
            controller_id,
            target_id,
            rules,
        ) {
            return false;
        }
        #[cfg(feature = "phobos")]
        if !self.phobos_release_before_capture(
            controller_id,
            target_id,
            rules,
            registry,
            frame_effects,
        ) {
            return false;
        }

        #[cfg(not(feature = "phobos"))]
        {
            let released: Vec<u64> = self
                .substrate
                .entities
                .get(controller_id)
                .and_then(|controller| controller.capture_manager())
                .filter(|manager| manager.max_control == 1)
                .map(|manager| manager.victims().rev().collect())
                .unwrap_or_default();
            for victim in released {
                self.free_unit(controller_id, victim, rules, registry, frame_effects);
            }
        }
        let (Some(controller_owner), Some(original_owner)) = (
            self.substrate
                .entities
                .get(controller_id)
                .map(GameEntity::owner),
            self.substrate
                .entities
                .get(target_id)
                .map(GameEntity::owner),
        ) else {
            return false;
        };

        announce_controlled_building(
            &self.substrate.entities,
            &mut self.interner,
            &self.session,
            &mut self.sound_events,
            &self.houses,
            target_id,
            controller_owner,
            rules,
        );
        self.change_owner_by_mind_control(
            target_id,
            controller_owner,
            rules,
            registry,
            frame_effects,
        );
        if let Some(controller) = self.substrate.entities.get_mut(controller_id) {

            let _ = controller.note_names();
        }
        let node = ControlNode {
            victim: target_id,
            original_owner,
            line_timer: crate::sim::timer::CdTimer::started(
                self.session.binary_frame() as i32,
                rules.mind_control.attack_line_frames,
            ),
        };
        self.substrate
            .update_capture_manager(controller_id, |manager| manager.nodes.push(node));
        if let Some(target) = self.substrate.entities.get_mut(target_id) {
            target.seldom.mind_control.controller = Some(controller_id);
        }
        reset_captured_orders(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            target_id,
            rules,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        self.decide_unit_fate(controller_id, target_id, rules, frame_effects);
        let ring = ring_anim
            .filter(|name| {
                let upper = name.to_ascii_uppercase();
                rules.anim_type_names.contains(&upper)
            })
            .or(rules.mind_control.controlled_anim.as_deref());
        if let Some(ring) = ring {
            attach_control_ring(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                target_id,
                ring,
                rules,
            );
        }
        true
    }
}

pub(crate) fn can_be_perma_mind_controlled(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(object) = entities.get(id) else {
        return false;
    };

    if rules.ares_form() && object.driver_killed() {
        return false;
    }
    if object.category() == EntityCategory::Structure {
        return false;
    }
    let Some(object_type) = interner.object_type(object.type_ref(), rules) else {
        return false;
    };
    !object_type.immune_to_psionics
        && !crate::sim::superweapon::invulnerability::is_invulnerable(
            object.invulnerability.as_ref(),
            binary_frame,
        )
        && !object_type.balloon_hover
        && !crate::sim::movement::air_movement::is_high_flying(
            object,
            terrain,
            Some((rules, interner)),
        )
}

impl Simulation {

    pub(crate) fn perma_capture(
        &mut self,
        id: u64,
        house: InternedId,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if let Some(controller) = self
            .substrate
            .entities
            .get(id)
            .and_then(|object| object.seldom.mind_control.controller)
        {
            self.free_unit(controller, id, rules, registry, frame_effects);
        }
        self.change_owner_by_mind_control(id, house, rules, registry, frame_effects);
        if let Some(object) = self.substrate.entities.get_mut(id) {
            object.seldom.mind_control.permanent = true;
        }
        if let Some(ring) = rules.mind_control.perma_controlled_anim.as_deref() {
            attach_control_ring(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                id,
                ring,
                rules,
            );
        }
    }

    pub(crate) fn ares_apply_perma_mc(
        &mut self,
        id: u64,
        house: InternedId,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(object) = self.substrate.entities.get(id) else {
            return false;
        };
        let Some(object_type) = self.object_type(object.type_ref(), rules) else {
            return false;
        };
        if object_type.immune_to_psionics
                || object_type
                    .promotion_abilities()
                    .is_some_and(|abilities| abilities.psionics_immune(object.veterancy.raw())) {
            return false;
        }
        if let Some(controller) = object.seldom.mind_control.controller {
            self.free_unit(controller, id, rules, registry, frame_effects);
        }
        self.change_owner_by_mind_control(id, house, rules, registry, frame_effects);
        let ring = self.substrate.entities.get_mut(id).and_then(|object| {
            object.seldom.mind_control.permanent = true;
            crate::sim::mission::authority::queue_entity_mission_deferred(
                object,
                MissionId::from_known(MissionType::Guard),
            );
            object.seldom.mind_control.ring_anim.take()
        });
        if let Some(ring) = ring {
            destroy_anim(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.building_upgrade_art_names,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.fog,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.expiry_listeners,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &self.power_states,
                &mut self.alpha_shapes,
                ring,
                rules,
            );
        }
        if let Some(ring) = rules.mind_control.perma_controlled_anim.as_deref() {
            attach_control_ring(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                id,
                ring,
                rules,
            );
        }
        true
    }

    pub(crate) fn ares_dominate(
        &mut self,
        id: u64,
        house: InternedId,
        permanent: bool,
        ring: Option<&str>,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if let Some(controller) = self
            .substrate
            .entities
            .get(id)
            .and_then(|object| object.seldom.mind_control.controller)
        {
            self.free_unit(controller, id, rules, registry, frame_effects);
        }
        self.change_owner_by_mind_control(id, house, rules, registry, frame_effects);
        let old_ring = self.substrate.entities.get_mut(id).and_then(|object| {
            object.seldom.mind_control.permanent = permanent;
            object.seldom.mind_control.ring_anim.take()
        });
        if let Some(old_ring) = old_ring {
            destroy_anim(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.building_upgrade_art_names,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.fog,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.expiry_listeners,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &self.power_states,
                &mut self.alpha_shapes,
                old_ring,
                rules,
            );
        }
        if let Some(ring) = ring {
            attach_control_ring(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                id,
                ring,
                rules,
            );
        }
    }
}

pub(crate) fn clear_permanent_control_and_ring(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &RuleSet,
) {
    let ring = substrate.entities.get_mut(id).and_then(|object| {
        object.seldom.mind_control.permanent = false;
        object.seldom.mind_control.ring_anim.take()
    });
    if let Some(ring) = ring {
        destroy_anim(
            object_placement_scope_depth,
            substrate,
            interner,
            building_upgrade_art_names,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            fog,
            lifecycle_test_events,
            sounds,
            projectiles,
            waves,
            expiry_listeners,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            power_states,
            alpha_shapes,
            ring,
            rules,
        );
    }
}

impl Simulation {

    pub(crate) fn mind_control_detonation(
        &mut self,
        detonation: ProjectileDetonation,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let initial = self.projectiles.current_detonation(detonation);
        let Some(firer) = self.substrate.entities.get(initial.source_id) else {
            return;
        };
        if firer.capture_manager().is_none() {
            return;
        }

        let (actor, target_owner) = match initial.target {
            ProjectileTarget::Entity(id) => self
                .substrate
                .entities
                .get(id)
                .map_or((None, None), |target| {
                    (Some((id, target.is_object_alive())), Some(target.owner()))
                }),
            ProjectileTarget::Terrain(id) => (
                self.terrain_objects
                    .objects()
                    .get(&id)
                    .map(|target| (id, target.object_alive())),
                None,
            ),
            ProjectileTarget::Cell { .. }
            | ProjectileTarget::DummyCell
            | ProjectileTarget::None => (None, None),
        };

        if let Some((actor, true)) = actor {
            let mut context =
                crate::sim::world::UninitContext::new(rules).with_effects(frame_effects);
            if self.dispatch_object_tag_event(
                actor,
                6,
                Some(actor),
                Some(initial.source_id),
                context.reborrow(),
            ) {

                let current = self.projectiles.current_detonation(detonation);
                self.dispatch_object_tag_event(
                    actor,
                    44,
                    Some(actor),
                    (current.source_id != crate::sim::combat::RAD_NO_ATTACKER)
                        .then_some(current.source_id),
                    context,
                );
            }
        }

        let current = self.projectiles.current_detonation(detonation);
        let ProjectileTarget::Entity(target_id) = current.target else {
            return;
        };

        #[cfg(feature = "phobos")]
        let ring_anim = self
            .interner
            .warhead_type(current.payload.warhead, rules)
            .and_then(|warhead| warhead.mind_control_anim.as_deref());
        #[cfg(not(feature = "phobos"))]
        let ring_anim: Option<&str> = None;
        if !self.capture_unit_with_ring(
            current.source_id,
            target_id,
            ring_anim,
            rules,
            registry,
            frame_effects,
        ) {
            return;
        }
        let Some(sound) = rules.mind_control.mind_control_sound.as_deref() else {
            return;
        };

        let current = self.projectiles.current_detonation(detonation);
        let Some(firer_owner) = self
            .substrate
            .entities
            .get(current.source_id)
            .map(GameEntity::owner)
        else {
            return;
        };
        let location = match initial.target {
            ProjectileTarget::Entity(id) => self.substrate.entities.get(id).map(|target| {
                let location = crate::sim::movement::ground_pose::object_location(
                    target,
                    self.resolved_terrain.as_ref(),
                );
                AnimWorldCoord {
                    x: location.x,
                    y: location.y,
                    z: location.z,
                }
            }),
            ProjectileTarget::Terrain(id) => {
                self.terrain_objects.objects().get(&id).map(|target| {
                    let location = target.world_coord();
                    AnimWorldCoord {
                        x: location.x,
                        y: location.y,
                        z: location.z,
                    }
                })
            }
            ProjectileTarget::Cell { .. }
            | ProjectileTarget::DummyCell
            | ProjectileTarget::None => None,
        };
        let Some(location) = location else {
            return;
        };
        let (rx, ry, sub_x, sub_y, _) = location.to_cell_sub_z();
        self.sound_events.emit(SimSoundEvent::VocAt {
            sound_id: rules.sound_name(sound),
            audible_to: Some([firer_owner, target_owner.unwrap_or(firer_owner)]),
            rx,
            ry,
            sub_x,
            sub_y,
            world_z_leptons: location.z,
        });
    }
}

fn reset_captured_orders(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    target_id: u64,
    rules: &RuleSet,
) {
    let Some(target) = entities.get(target_id) else {
        return;
    };
    let simple_deployer_unloading = target.category() == EntityCategory::Unit
        && target.mission.current().known() == Some(MissionType::Unload)
        && interner
            .object_type(target.type_ref(), rules)
            .is_some_and(|object| object.is_simple_deployer);
    if simple_deployer_unloading || target.constructing_or_selling() {
        return;
    }

    call_follow_ups.push(CallFollowUp::GuardOrders { id: target_id });
}

fn attach_control_ring(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    target_id: u64,
    anim_name: &str,
    rules: &RuleSet,
) {
    let Some(target) = substrate.entities.get(target_id) else {
        return;
    };
    let Some(object) = interner.object_type(target.type_ref(), rules) else {
        return;
    };
    let building = target.category() == EntityCategory::Structure;
    let offset = if building {

        let height = rules
            .art()
            .get(&object.image)
            .or_else(|| rules.art().get(&object.id))
            .map_or(2, |art| art.height);
        height.wrapping_mul(crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS)
    } else {
        object.mind_control_ring_offset
    };
    let Some(centre) = anim_owner_coords(
        &substrate.entities,
        &*terrain_objects,
        resolved_terrain.as_ref(),
        target_id,
    ) else {
        return;
    };
    let coord = AnimWorldCoord {
        x: centre.x,
        y: centre.y,
        z: centre.z.wrapping_add(offset),
    };
    let type_id = interner.intern(anim_name);
    let (rx, ry, sub_x, sub_y, z) = coord.to_cell_sub_z();
    let descriptor = crate::sim::components::AnimClassSpawnDescriptor {
        delay: 0,
        loop_count: 1,
        draw_flags: RING_ANIM_DRAW_FLAGS,
        z_adjust: 0,
        reverse: false,
        owner: Some(target_id),
        ..crate::sim::components::AnimClassSpawnDescriptor::new(type_id, rx, ry, sub_x, sub_y, z)
    };
    let anim_id = match spawn_anim_at_world(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        coord,
    ) {
        Ok(anim_id) => anim_id,
        Err(error) => {
            log::debug!("capture ring [{anim_name}] did not construct: {error}");
            return;
        }
    };
    if let Some(target) = substrate.entities.get_mut(target_id) {
        target.seldom.mind_control.ring_anim = Some(anim_id);
    }
    if building {
        substrate.set_anim_z_adjust(anim_id, BUILDING_RING_Z_ADJUST);
    }
}

pub(crate) fn update_disguise_ring_visibility(
    substrate: &mut ObjectSubstrate,
    session: &ScenarioSession,
    houses: &Houses,
    id: u64,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    let Some(ring) = entity.seldom.mind_control.ring_anim else {
        return;
    };
    let owner = entity.owner();
    let disguised = entity
        .seldom
        .disguise
        .as_ref()
        .is_some_and(|d| d.is_disguised());
    if disguised && session.execution_topology().is_lockstep() {
        substrate.set_anim_viewer_hidden(ring, vec![(owner, false)], true);
        return;
    }
    let hidden = disguised && !house_is_human_player(session, houses, owner);
    substrate.set_anim_hidden(ring, hidden);
}

impl Simulation {

    pub(crate) fn free_unit(
        &mut self,
        controller_id: u64,
        victim_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(manager) = self
            .substrate
            .entities
            .get(controller_id)
            .and_then(|controller| controller.capture_manager())
        else {
            return false;
        };
        let matches: Vec<(usize, InternedId)> = manager
            .nodes
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, node)| node.victim == victim_id)
            .map(|(index, node)| (index, node.original_owner))
            .collect();
        let controller_owner = self
            .substrate
            .entities
            .get(controller_id)
            .map(|controller| controller.owner());
        for (index, original_owner) in matches {

            if let Some(ring) = self
                .substrate
                .entities
                .get_mut(victim_id)
                .and_then(|victim| victim.seldom.mind_control.ring_anim.take())
            {
                destroy_anim(
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &self.building_upgrade_art_names,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.fog,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.expiry_listeners,
                    &mut self.resolved_terrain,
                    &self.shared_cell_dummy,
                    &mut self.overlay_grid,
                    &mut self.smudge_grid,
                    &mut self.dirty_cells,
                    &self.power_states,
                    &mut self.alpha_shapes,
                    ring,
                    rules,
                );
            }
            if let Some(victim) = self.substrate.entities.get(victim_id) {
                let sound = self
                    .object_type(victim.type_ref(), rules)
                    .and_then(|object| object.mind_cleared_sound.as_deref())
                    .or(rules.mind_control.mind_cleared_sound.as_deref());
                if let Some(sound) = sound {

                    let audience = controller_owner
                        .filter(|_| rules.npatch_fixes())
                        .map(|controller| [controller, original_owner]);
                    let event = SimSoundEvent::voc_at_for(
                        rules.sound_name(sound),
                        audience,
                        &victim.position,
                    );
                    self.sound_events.emit(event);
                }
            }

            announce_controlled_building(
                &self.substrate.entities,
                &mut self.interner,
                &self.session,
                &mut self.sound_events,
                &self.houses,
                victim_id,
                original_owner,
                rules,
            );
            self.change_owner_by_mind_control(
                victim_id,
                original_owner,
                rules,
                registry,
                frame_effects,
            );

            self.decide_unit_fate(controller_id, victim_id, rules, frame_effects);
            if let Some(victim) = self.substrate.entities.get_mut(victim_id) {
                victim.seldom.mind_control.controller = None;
            }
            self.substrate
                .update_capture_manager(controller_id, |manager| {
                    if index < manager.nodes.len() {
                        manager.nodes.remove(index);
                    }
                });
        }
        true
    }

    pub(crate) fn free_all_captures(
        &mut self,
        controller_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let victims: Vec<u64> = self
            .substrate
            .entities
            .get(controller_id)
            .and_then(|controller| controller.capture_manager())
            .map(|manager| manager.victims().rev().collect())
            .unwrap_or_default();
        for victim in victims {
            self.free_unit(controller_id, victim, rules, registry, frame_effects);
        }
    }

    fn decide_unit_fate(
        &mut self,
        controller_id: u64,
        unit_id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(unit) = self.substrate.entities.get(unit_id) else {
            return;
        };
        let unit_is_foot = unit.category() != EntityCategory::Structure;
        if unit_is_foot {
            leave_team(
                self.object_placement_scope_depth(),
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.session,
                &mut self.team_script_vm,
                &self.houses,
                &mut self.trigger_runtime,
                unit_id,
                false,
            );
            self.apply_call_follow_ups(rules, frame_effects);
        }

        Self::temporal_release_if_warping(
            &mut self.substrate,
            &mut self.houses,
            &mut self.power_states,
            unit_id,
            rules.ares_form(),
        );
        let Some(unit) = self.substrate.entities.get(unit_id) else {
            return;
        };
        let Some(object) = self.object_type(unit.type_ref(), rules) else {
            return;
        };
        let strength = object.strength;

        self.open_topped_passengers_take_target(unit_id, None, rules, frame_effects);
        let Some(unit) = self.substrate.entities.get(unit_id) else {
            return;
        };
        let (unit_owner, health) = (unit.owner(), unit.health);

        if self
            .houses
            .get(&unit_owner)
            .is_none_or(|house| house.is_human())
        {
            return;
        }

        if rules.ares_form() && !unit_is_foot {
            let now = self.session.binary_frame();
            let _ = mission_queue_exact(
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &self.interner,
                &self.houses,
                self.resolved_terrain.as_ref(),
                self.session.binary_frame(),
                unit_id,
                MissionId::from_known(MissionType::Guard),
                0,
                now,
                &crate::sim::mission::authority::LiveReadyInputProvider { rules },
            );
            return;
        }
        let Some(controller_owner) = self
            .substrate
            .entities
            .get(controller_id)
            .map(GameEntity::owner)
        else {
            return;
        };

        let changed_house = unit_owner != controller_owner;
        let reason = capture_reason(
            &self.houses,
            &self.power_states,
            controller_owner,
            health,
            strength,
            rules,
        );

        let roll = self.scenario_rng.next_range_i32_inclusive(1, 100);

        let Some(choice) = capture_decision(rules.mind_control.ai_capture_table(reason), roll)
        else {
            return;
        };
        let mut choice = i32::from(choice);
        let controller_team = self.team_script_vm.team_of(controller_id);
        if let Some(decision) = controller_team
            .and_then(|team_id| self.team_script_vm.mind_control_decision(team_id))
            .filter(|&decision| decision != 0)
        {
            choice = decision;
        }

        if choice == 5 {
            return;
        }
        if choice == 1
            && !changed_house
            && unit_is_foot
            && let Some(team_id) = controller_team
            && self.team_add_member(team_id, unit_id, true, rules, frame_effects)
        {
            return;
        }

        if choice == 2 && unit_is_foot {
            let found = foot_enter_grinder(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.house_alliances,
                &self.houses,
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                unit_id,
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
            if found {
                return;
            }
        }

        let entered = choice == 3
            && unit_is_foot
            && foot_enter_bio_reactor(
                &mut self.substrate,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &self.houses,
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                &self.ares_tunnels,
                unit_id,
                rules,
            );
        self.apply_call_follow_ups(rules, frame_effects);
        if entered {
            return;
        }
        let now = self.session.binary_frame();
        let readiness = crate::sim::mission::authority::LiveReadyInputProvider { rules };
        let _ = mission_queue_exact(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.interner,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            unit_id,
            MissionId::from_known(MissionType::Hunt),
            0,
            now,
            &readiness,
        );
    }
}

fn capture_reason(
    houses: &Houses,
    power_states: &PowerStates,
    controller_owner: InternedId,
    health: crate::sim::combat::Health,
    strength: i32,
    rules: &RuleSet,
) -> CaptureReason {
    let mind_control = &rules.mind_control;
    if crate::sim::credit_income::available_money(houses, controller_owner)
        < mind_control.ai_capture_low_money_mark
    {
        return CaptureReason::LowMoney;
    }

    if power_states
        .get(&controller_owner)
        .is_some_and(|power| !power.has_full_power())
    {
        return CaptureReason::LowPower;
    }

    use crate::util::native_x87::MaskedX87Ordering;
    match health.compare_ratio(strength, f64::from(mind_control.ai_capture_wounded_mark)) {
        MaskedX87Ordering::Less | MaskedX87Ordering::Unordered => CaptureReason::Wounded,
        MaskedX87Ordering::Equal | MaskedX87Ordering::Greater => CaptureReason::Normal,
    }
}

impl Simulation {

    pub(crate) fn capture_manager_update(
        &mut self,
        controller_id: u64,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let table = &rules.mind_control;

        let Some(infinite) = self
            .substrate
            .entities
            .get(controller_id)
            .and_then(|controller| controller.capture_manager())
            .map(|manager| manager.infinite)
        else {
            return;
        };
        if !infinite {
            return;
        }

        let effective_count = capture_effective_count(
            &self.substrate.entities,
            &self.interner,
            controller_id,
            rules,
        );
        let Some(position) = self
            .substrate
            .entities
            .get(controller_id)
            .map(|entity| entity.position)
        else {
            return;
        };
        let Some((damage, sound_played, index)) = self
            .substrate
            .update_capture_manager(controller_id, |manager| {

                if manager.overload_pip_countdown > 0 {
                    manager.overload_pip_countdown -= 1;
                }
                if manager.overload_countdown > 0 {
                    manager.overload_countdown -= 1;
                    return None;
                }

                let Some(&first) = table.overload_count.first() else {
                    return None;
                };
                let count = effective_count.unwrap_or_else(|| manager.count());
                let mut index = 0;
                if count > first {
                    while index + 1 < table.overload_count.len() {
                        index += 1;
                        if count <= table.overload_count[index] {
                            break;
                        }
                    }
                }
                manager.overload_countdown = table.overload_frames.get(index).copied().unwrap_or(0);
                let damage = table.overload_damage.get(index).copied().unwrap_or(0);
                if damage <= 0 {

                    manager.overload_sound_played = false;
                    return None;
                }

                manager.overload_pip_countdown = 10;
                Some((damage, manager.overload_sound_played, index))
            })
            .flatten()
        else {
            return;
        };
        let location = crate::sim::movement::ground_pose::position_world_coord(&position);

        let warhead = self.interner.intern(&rules.bridge_warheads.c4_name);
        let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
            controller_id,
            damage,
            0,
            crate::sim::combat::RAD_NO_ATTACKER,
            None,
            warhead,
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: false,
                arg6: false,
            },
        );
        self.commit_direct_damage_receiver(rules, overlay_registry, event, frame_effects);
        if !sound_played {
            if let Some(sound) = rules.mind_control.overload_sound.as_deref() {
                self.sound_events
                    .emit(SimSoundEvent::voc_at(rules.sound_name(sound), &position));
            }
            self.substrate
                .update_capture_manager(controller_id, |manager| {
                    manager.overload_sound_played = true;
                });
        }

        let spark_type = rules
            .combat_damage
            .default_spark_system
            .as_deref()
            .and_then(|name| rules.ps_type_id_by_name(name));
        for _ in 0..5 {
            let dy = self.scenario_rng.next_range_i32_inclusive(-200, 200);
            let dx = self.scenario_rng.next_range_i32_inclusive(-200, 200);
            if let Some(system_type) = spark_type {
                spawn_particle_system(
                    &mut self.substrate,
                    &self.interner,
                    &mut self.terrain_objects,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    self.resolved_terrain.as_ref(),
                    self.smudge_grid.as_ref(),
                    &mut self.alpha_shapes,
                    system_type,
                    glam::IVec3::new(
                        location.x.wrapping_add(dx),
                        location.y.wrapping_add(dy),
                        location.z.wrapping_add(100),
                    ),
                    None,
                    None,
                    glam::IVec3::ZERO,
                    None,
                    rules,
                );
            }
        }

        let alive = self
            .substrate
            .entities
            .get(controller_id)
            .is_some_and(|controller| controller.lifecycle.object_alive());
        if index > 0 && alive {
            let lean_left = self.scenario_rng.next_range_i32_inclusive(0, 100) < 50;
            let magnitude = if index == 1 { 0x3c75_c28f } else { 0x3cf5_c28f };
            let velocity = crate::util::native_x87::NativeF32Bits::from_bits(
                magnitude | if lean_left { 0x8000_0000 } else { 0 },
            );
            self.substrate
                .entities
                .get_mut(controller_id)
                .expect("live overload controller remains represented")
                .rocking_mut()
                .set_vel_sideways_native(velocity);
        }
    }
}

fn capture_decision(table: &[i32], roll: i32) -> Option<u8> {
    let mut choice = 0_u8;
    let mut sum = 0_i32;
    for &weight in table {
        if choice == 6 {
            return None;
        }
        choice += 1;
        sum = sum.wrapping_add(weight);
        if roll <= sum {
            return Some(choice);
        }
    }
    None
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "capture_manager_tests.rs"]
mod tests;
