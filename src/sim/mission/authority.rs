use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::components::NavTargetRef;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;

#[cfg(any(test, feature = "test-support"))]
use super::concrete_effects::UnavailableConcreteMissionEffects;
use super::concrete_effects::{
    AuthorityUnavailable, ConcreteMissionEffects, ConcreteSetterRequest,
    RepresentedConcreteMissionEffects, RepresentedPrepared,
};
use super::readiness::{
    AircraftReadyView, BuildingReadyView, InfantryReadyView, ReadyLeptonPoint, ReadyResult,
    ReadyUnavailable, UnitReadyBuilding, UnitReadyContact, UnitReadyView, UnitReadyWorld,
    aircraft_ready_to_commence, building_ready_to_commence, infantry_ready_to_commence,
    unit_ready_to_commence,
};
use super::verb::{self, QueueContinuation};
use super::{MissionCom, MissionId};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::ObjectSubstrate;

mod ready_private {
    pub trait Sealed {}
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct SuspendedTarget {
    target: Option<crate::sim::combat::TargetKind>,
}

impl SuspendedTarget {

    pub const fn target(self) -> Option<crate::sim::combat::TargetKind> {
        self.target
    }

    pub(crate) fn archive(
        &mut self,
        target: Option<crate::sim::combat::TargetKind>,
        _: crate::sim::game_entity::NameNote,
    ) {
        self.target = target;
    }

    pub(crate) fn clear(&mut self) {
        self.target = None;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, target: Option<crate::sim::combat::TargetKind>) {
        self.archive(target, crate::sim::game_entity::NameNote::fixture());
    }
}

pub(crate) fn queue_entity_mission_deferred(
    entity: &mut crate::sim::game_entity::GameEntity,
    requested: MissionId,
) -> bool {
    if !aircraft_allows(entity, requested) {
        return false;
    }
    verb::queue_base(&mut entity.mission, requested) == QueueContinuation::Continue
}

pub(crate) fn queue_mission(entities: &mut EntityStore, id: u64, mission: super::MissionType) {
    if let Some(entity) = entities.get_mut(id) {
        queue_entity_mission_deferred(entity, MissionId::from_known(mission));
    }
}

const AIRCRAFT_ACTION_EXCEPTION: MissionId = MissionId::from_raw(0x1e);
const MISSION_GUARD: MissionId = MissionId::from_raw(5);

const MISSION_ATTACK: MissionId = MissionId::from_raw(1);
const AIRCRAFT_PROTECTED: [MissionId; 5] = [
    MissionId::from_raw(4),
    MissionId::from_raw(0x1a),
    MissionId::from_raw(0x1b),
    MissionId::from_raw(0x1e),
    MissionId::from_raw(0x1f),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OverridePacket {
    pub(crate) mission: MissionId,
    pub(crate) combat_target: Option<TargetKind>,
    pub(crate) destination: Option<NavTargetRef>,
}

#[derive(Debug, thiserror::Error)]
pub enum MissionAuthorityError {
    #[error("Mission receiver {0} does not exist")]
    MissingReceiver(u64),
    #[error(transparent)]
    Readiness(#[from] ReadyUnavailable),
    #[error(transparent)]
    AuthorityUnavailable(#[from] AuthorityUnavailable),
}

pub(crate) trait ReadyInputProvider: ready_private::Sealed {
    fn ready_to_commence(&self, world: ReadyWorld<'_>, receiver: u64, mission: &MissionCom)
    -> bool;
}

#[derive(Clone, Copy)]
pub(crate) struct ReadyWorld<'a> {
    pub(crate) entities: &'a EntityStore,
    pub(crate) occupancy: &'a OccupancyGrid,
    pub(crate) resolved_terrain: Option<&'a ResolvedTerrainGrid>,
    pub(crate) interner: &'a StringInterner,
    pub(crate) houses: &'a Houses,
    pub(crate) binary_frame: u32,
}

#[derive(Debug)]
pub(crate) struct LiveReadyInputProvider<'r> {
    pub(crate) rules: &'r RuleSet,
}

fn unit_signed_height(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    entity: &crate::sim::game_entity::GameEntity,
) -> i32 {
    crate::sim::movement::air_movement::current_fly_height(entity, resolved_terrain)
}

struct LiveUnitWorld<'a> {
    world: ReadyWorld<'a>,
    rules: &'a RuleSet,
    entity: &'a crate::sim::game_entity::GameEntity,
}

impl UnitReadyWorld for LiveUnitWorld<'_> {

    fn contact_slot_zero(&self) -> Result<Option<UnitReadyContact>, ReadyUnavailable> {
        let Some(contact_id) = self.entity.seldom.radio_contacts.slot(0) else {
            return Ok(None);
        };
        let Some(contact) = self.world.entities.get(contact_id) else {

            return Ok(Some(UnitReadyContact::Other));
        };
        if contact.category() != EntityCategory::Structure {
            return Ok(Some(UnitReadyContact::Other));
        }
        Ok(Some(UnitReadyContact::Building {
            weapons_factory: crate::sim::production::is_weapons_factory(
                self.world.entities,
                self.world.interner,
                contact_id,
                self.rules,
            ),
        }))
    }

    fn building_under_in_stored_order(
        &self,
        _unit_position: ReadyLeptonPoint,
    ) -> Result<Option<UnitReadyBuilding>, ReadyUnavailable> {
        let (rx, ry) = (self.entity.position.rx(), self.entity.position.ry());
        let Some(entity) = self
            .world
            .occupancy
            .first_building_on_layer(
                rx,
                ry,
                crate::sim::movement::locomotor::MovementLayer::Ground,
            )
            .and_then(|sid| self.world.entities.get(sid))
        else {
            return Ok(None);
        };

        let anchor = ReadyLeptonPoint::new(
            i32::from(entity.position.rx())
                .wrapping_mul(256)
                .wrapping_add(128),
            i32::from(entity.position.ry())
                .wrapping_mul(256)
                .wrapping_add(128),
        );
        Ok(Some(UnitReadyBuilding::new(
            crate::sim::production::is_weapons_factory(
                self.world.entities,
                self.world.interner,
                entity.stable_id(),
                self.rules,
            ),
            anchor,
        )))
    }

    fn signed_height(&self) -> i32 {
        unit_signed_height(self.world.resolved_terrain, self.entity)
    }
}

impl ready_private::Sealed for LiveReadyInputProvider<'_> {}

const DEGRADED_NOT_MOVING: crate::sim::movement::locomotor_ready::LocomotorReadyState =
    crate::sim::movement::locomotor_ready::LocomotorReadyState::Drive {
        turning_active: false,
        slot_moving: false,
        head_to_nonnull: false,
        owner_speed: 0,
    };

fn evaluate_ready(
    world: ReadyWorld<'_>,
    receiver: u64,
    mission: &MissionCom,
    rules: &RuleSet,
) -> ReadyResult {
    {
        let entity = world
            .entities
            .get(receiver)
            .ok_or(ReadyUnavailable::WorldLookup)?;

        let locomotor = crate::sim::movement::ready_producer::ready_state_for(
            entity,
            crate::sim::movement::SpeedRules::new(rules, world.interner, world.houses),
            world.binary_frame,
        )
        .or(Some(DEGRADED_NOT_MOVING));
        let attack_target_present = entity.attack_target.target().is_some();

        match entity.category() {
            EntityCategory::Unit => {
                let leaf = entity
                    .mission_leaf
                    .as_unit()
                    .ok_or(ReadyUnavailable::WorldLookup)?;
                let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&entity.position);
                let position = ReadyLeptonPoint::new(x, y);
                let unload_active = entity.miner().is_some_and(|miner| miner.unload_active());
                unit_ready_to_commence(UnitReadyView {
                    mission,
                    leaf,
                    unload_active,
                    locomotor,
                    attack_target_present,
                    position,
                    world: &LiveUnitWorld {
                        world,
                        rules,
                        entity,
                    },
                })
            }
            EntityCategory::Infantry => {
                let leaf = entity
                    .mission_leaf
                    .as_infantry()
                    .ok_or(ReadyUnavailable::WorldLookup)?;
                infantry_ready_to_commence(InfantryReadyView {
                    mission,
                    leaf,
                    object_is_falling_down: u8::from(entity.is_falling_down()),
                    locomotor,
                    attack_target_present,
                })
            }
            EntityCategory::Aircraft => {
                let leaf = entity
                    .mission_leaf
                    .as_aircraft()
                    .ok_or(ReadyUnavailable::WorldLookup)?;
                aircraft_ready_to_commence(AircraftReadyView { mission, leaf })
            }
            EntityCategory::Structure => {
                let leaf = entity
                    .mission_leaf
                    .as_building()
                    .ok_or(ReadyUnavailable::WorldLookup)?;
                building_ready_to_commence(BuildingReadyView { leaf })
            }
        }
    }
}

impl ReadyInputProvider for LiveReadyInputProvider<'_> {
    fn ready_to_commence(
        &self,
        world: ReadyWorld<'_>,
        receiver: u64,
        mission: &MissionCom,
    ) -> bool {
        ready_to_commence_answer(world, receiver, mission, self.rules)
    }
}

fn ready_to_commence_answer(
    world: ReadyWorld<'_>,
    receiver: u64,
    mission: &MissionCom,
    rules: &RuleSet,
) -> bool {
    evaluate_ready(world, receiver, mission, rules).unwrap_or(false)
}

fn aircraft_allows(entity: &crate::sim::game_entity::GameEntity, requested: MissionId) -> bool {
    let Some(_) = entity.mission_leaf.as_aircraft() else {
        return true;
    };
    entity.airstrike_link().is_some()
        || !AIRCRAFT_PROTECTED.contains(&entity.mission.current())
        || AIRCRAFT_PROTECTED.contains(&requested)
}

pub(crate) fn commence_entity_mission(
    entity: &mut crate::sim::game_entity::GameEntity,
    now: u32,
) -> bool {
    if entity.mission_leaf.as_aircraft().is_some() {
        let old_current = entity.mission.current();
        if old_current != AIRCRAFT_ACTION_EXCEPTION {
            entity.mission_leaf.clear_aircraft_action_for_commence();
        }
    }
    verb::commence_base(&mut entity.mission, now)
}

pub(crate) fn commence_entity_mission_writes(entity: &crate::sim::game_entity::GameEntity) -> bool {
    entity.mission_leaf.as_aircraft().is_some() || verb::commences(&entity.mission)
}

pub(crate) const RATE_EPILOGUE_JITTER_MAX_FRAMES: u32 = 2;

pub(crate) fn rate_epilogue(
    rules: &RuleSet,
    mission: super::MissionType,
    rng: &mut crate::sim::rng::SimRng,
) -> i32 {
    let base = rules.mission_control.rate_frames(mission);
    base.wrapping_add(rng.next_range_u32_inclusive(0, RATE_EPILOGUE_JITTER_MAX_FRAMES) as i32)
}

impl Simulation {

    pub(crate) fn mission_rate_epilogue_for(
        scenario_rng: &mut SimRng,
        substrate: &ObjectSubstrate,
        rules: &RuleSet,
        receiver: u64,
        dispatched: super::MissionType,
    ) -> i32 {
        let current = substrate
            .entities
            .get(receiver)
            .and_then(|entity| entity.mission.current().known())
            .unwrap_or(dispatched);
        rate_epilogue(rules, current, scenario_rng)
    }

    pub(crate) fn mission_host_promote(&mut self, receiver: u64, now: u32, rules: &RuleSet) {
        mission_host_promote(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.interner,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            receiver,
            now,
            rules,
        )
    }
}

pub(crate) fn mission_host_promote(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    receiver: u64,
    now: u32,
    rules: &RuleSet,
) {
    let queued = entities
        .get(receiver)
        .is_some_and(|entity| entity.mission.queued() != MissionId::NONE);
    if queued
        && mission_ready_to_commence(
            occupancy,
            &*entities,
            interner,
            houses,
            terrain,
            binary_frame,
            receiver,
            rules,
        )
        && let Some(entity) = entities.get_mut(receiver)
    {
        commence_entity_mission(entity, now);
    }
}

pub(crate) fn mission_ready_to_commence(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    receiver: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(receiver) else {
        return false;
    };
    let world = ReadyWorld {
        entities,
        occupancy,
        resolved_terrain: terrain,
        interner,
        houses,
        binary_frame,
    };
    ready_to_commence_answer(world, receiver, &entity.mission, rules)
}

impl Simulation {

    pub(crate) fn mission_queue_exact(
        &mut self,
        receiver: u64,
        requested: MissionId,
        commence_now: i32,
        now: u32,
        readiness: &impl ReadyInputProvider,
    ) -> Result<(), MissionAuthorityError> {
        mission_queue_exact(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.interner,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            receiver,
            requested,
            commence_now,
            now,
            readiness,
        )
    }
}

pub(crate) fn mission_queue_exact(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    receiver: u64,
    requested: MissionId,
    commence_now: i32,
    now: u32,
    readiness: &impl ReadyInputProvider,
) -> Result<(), MissionAuthorityError> {
    let entity = entities
        .get_mut(receiver)
        .ok_or(MissionAuthorityError::MissingReceiver(receiver))?;
    if !aircraft_allows(entity, requested)
        || verb::queue_base(&mut entity.mission, requested) == QueueContinuation::OuterGuardBlocked
    {
        return Ok(());
    }

    if commence_now as u8 == 0 {
        return Ok(());
    }
    let ready = {
        let entity = entities
            .get(receiver)
            .expect("receiver remains present during synchronous Queue");
        let world = ReadyWorld {
            entities: &*entities,
            occupancy,
            resolved_terrain: terrain,
            interner,
            houses,
            binary_frame,
        };
        readiness.ready_to_commence(world, receiver, &entity.mission)
    };
    if ready {
        let entity = entities
            .get_mut(receiver)
            .expect("receiver remains present during synchronous Commence");
        commence_entity_mission(entity, now);
    }
    Ok(())
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    fn mission_override_exact(
        &mut self,
        receiver: u64,
        packet: OverridePacket,
    ) -> Result<bool, MissionAuthorityError> {
        let mut effects = UnavailableConcreteMissionEffects;
        self.mission_override_exact_with_effects(receiver, packet, &mut effects)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn mission_restore_exact(
        &mut self,
        receiver: u64,
    ) -> Result<bool, MissionAuthorityError> {
        let mut effects = UnavailableConcreteMissionEffects;
        self.mission_restore_exact_with_effects(receiver, &mut effects)
    }

    pub fn assign_target_represented(
        &mut self,
        receiver: u64,
        requested: Option<TargetKind>,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), MissionAuthorityError> {
        let prepared = preflight_represented(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            receiver,
            ConcreteSetterRequest::Target { requested },
            rules,
        )?;
        RepresentedConcreteMissionEffects::new(rules, frame_effects.reborrow())
            .apply_target(self, &prepared, requested);
        Ok(())
    }

    pub(crate) fn assign_destination_represented(
        &mut self,
        receiver: u64,
        requested: Option<NavTargetRef>,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), MissionAuthorityError> {
        self.assign_destination_through(
            RepresentedConcreteMissionEffects::new(rules, frame_effects.reborrow()),
            receiver,
            requested,
            rules,
        )
    }

    pub(crate) fn assign_destination_keeping_queue(
        &mut self,
        receiver: u64,
        requested: Option<NavTargetRef>,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), MissionAuthorityError> {
        self.assign_destination_through(
            RepresentedConcreteMissionEffects::new(rules, frame_effects.reborrow()).keeping_queue(),
            receiver,
            requested,
            rules,
        )
    }
}

pub(crate) fn leave_target_represented(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    receiver: u64,
    requested: Option<TargetKind>,
    rules: &RuleSet,
    discard_effects: bool,
) -> Result<(), MissionAuthorityError> {
    preflight_represented(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        receiver,
        ConcreteSetterRequest::Target { requested },
        rules,
    )?;
    call_follow_ups.target(receiver, requested, discard_effects);
    Ok(())
}

pub(crate) fn leave_destination_represented(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    receiver: u64,
    requested: Option<NavTargetRef>,
    rules: &RuleSet,
    keep_queue: bool,
) -> Result<(), MissionAuthorityError> {
    preflight_represented(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        receiver,
        ConcreteSetterRequest::Destination { requested },
        rules,
    )?;
    call_follow_ups.destination(receiver, requested, keep_queue);
    Ok(())
}

fn preflight_represented(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    receiver: u64,
    request: ConcreteSetterRequest,
    rules: &RuleSet,
) -> Result<RepresentedPrepared, MissionAuthorityError> {
    if !entities.contains(receiver) {
        return Err(MissionAuthorityError::MissingReceiver(receiver));
    }

    Ok(
        RepresentedConcreteMissionEffects::new(rules, FrameEffects::empty()).preflight(
            entities,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            terrain,
            overlays,
            receiver,
            request,
        )?,
    )
}

impl Simulation {
    fn assign_destination_through(
        &mut self,
        mut effects: RepresentedConcreteMissionEffects<'_>,
        receiver: u64,
        requested: Option<NavTargetRef>,
        rules: &RuleSet,
    ) -> Result<(), MissionAuthorityError> {
        let prepared = preflight_represented(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            receiver,
            ConcreteSetterRequest::Destination { requested },
            rules,
        )?;
        effects.apply_destination(self, &prepared, requested);
        Ok(())
    }

    pub(crate) fn mission_restore_represented(
        &mut self,
        receiver: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<bool, MissionAuthorityError> {
        let mut effects = RepresentedConcreteMissionEffects::new(rules, frame_effects.reborrow());
        self.mission_restore_exact_with_effects(receiver, &mut effects)
    }

    pub(crate) fn mission_override_represented(
        &mut self,
        receiver: u64,
        packet: OverridePacket,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<bool, MissionAuthorityError> {
        let mut effects = RepresentedConcreteMissionEffects::new(rules, frame_effects.reborrow());
        self.mission_override_exact_with_effects(receiver, packet, &mut effects)
    }

    pub(crate) fn override_mission_on_damage_response(
        &mut self,
        receiver: u64,
        attacker: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        if !self.substrate.entities.contains(attacker)
            || !self.substrate.entities.contains(receiver)
        {
            return false;
        }

        self.mission_override_represented(
            receiver,
            OverridePacket {
                mission: MISSION_ATTACK,
                combat_target: Some(TargetKind::Entity(attacker)),
                destination: None,
            },
            rules,
            frame_effects,
        )
        .expect("present represented retaliation receiver has concrete setters")
    }

    pub(crate) fn mission_override_movement_blocker(
        &mut self,
        mover: u64,
        target: TargetKind,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        if !self.substrate.entities.contains(mover) {
            return false;
        }

        self.mission_override_represented(
            mover,
            OverridePacket {
                mission: MISSION_ATTACK,
                combat_target: Some(target),
                destination: None,
            },
            rules,
            frame_effects,
        )
        .expect("present represented blocker receiver has concrete setters")
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn mission_refinery_completion_exact(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    receiver: u64,
    now: u32,
    rules: &RuleSet,
) -> Result<(), MissionAuthorityError> {
    mission_queue_exact(
        occupancy,
        entities,
        interner,
        houses,
        terrain,
        binary_frame,
        receiver,
        MISSION_GUARD,
        0,
        now,
        &LiveReadyInputProvider { rules },
    )?;
    let entity = entities
        .get_mut(receiver)
        .expect("Queue resolved the refinery-completion receiver");
    entity.mission.set_movement_bypass_after_verified_queue();
    Ok(())
}

pub(crate) fn mission_jumpjet_move_to_completion_exact(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    receiver: u64,
    now: u32,
    readiness: &impl ReadyInputProvider,
) -> Result<(), MissionAuthorityError> {
    mission_queue_exact(
        occupancy,
        entities,
        interner,
        houses,
        terrain,
        binary_frame,
        receiver,
        MISSION_GUARD,
        1,
        now,
        readiness,
    )?;
    {
        let entity = entities
            .get_mut(receiver)
            .expect("Queue resolved the jumpjet-completion receiver");
        entity.mission.set_movement_bypass_after_verified_queue();
    }
    let ready = {
        let entity = entities
            .get(receiver)
            .expect("receiver remains present for the second Jumpjet gate");
        let world = ReadyWorld {
            entities: &*entities,
            occupancy,
            resolved_terrain: terrain,
            interner,
            houses,
            binary_frame,
        };
        readiness.ready_to_commence(world, receiver, &entity.mission)
    };
    if ready {
        let entity = entities
            .get_mut(receiver)
            .expect("receiver remains present for the second Jumpjet Commence");
        commence_entity_mission(entity, now);
    }
    Ok(())
}

impl Simulation {

    fn mission_override_exact_with_effects<E: ConcreteMissionEffects>(
        &mut self,
        receiver: u64,
        packet: OverridePacket,
        effects: &mut E,
    ) -> Result<bool, MissionAuthorityError> {
        let entity = self
            .substrate
            .entities
            .get(receiver)
            .ok_or(MissionAuthorityError::MissingReceiver(receiver))?;
        if !aircraft_allows(entity, packet.mission) {
            return Ok(false);
        }
        let request = match entity.category() {
            EntityCategory::Structure => ConcreteSetterRequest::Target {
                requested: packet.combat_target,
            },
            EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft => {
                ConcreteSetterRequest::TargetAndDestination {
                    requested_target: packet.combat_target,
                    requested_destination: packet.destination,
                }
            }
        };
        let prepared = effects.preflight(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            receiver,
            request,
        )?;

        {
            let entity = self
                .substrate
                .entities
                .get_mut(receiver)
                .expect("preflight cannot remove receiver");
            if entity.category() != EntityCategory::Structure {
                entity.navigation.suspend_nav_com();
            }
            let target = entity.attack_target.target();
            let note = entity.note_names();
            entity.seldom.suspended_attack_target.archive(target, note);
            verb::override_base(&mut entity.mission, packet.mission);
        }
        effects.apply_target(self, &prepared, packet.combat_target);
        if !matches!(
            self.substrate
                .entities
                .get(receiver)
                .map(|entity| entity.category()),
            Some(EntityCategory::Structure)
        ) {
            effects.apply_destination(self, &prepared, packet.destination);
        }
        Ok(true)
    }

    fn mission_restore_exact_with_effects<E: ConcreteMissionEffects>(
        &mut self,
        receiver: u64,
        effects: &mut E,
    ) -> Result<bool, MissionAuthorityError> {
        let entity = self
            .substrate
            .entities
            .get(receiver)
            .ok_or(MissionAuthorityError::MissingReceiver(receiver))?;
        if entity.mission.suspended() == MissionId::NONE {
            return Ok(false);
        }
        let saved_target = entity.seldom.suspended_attack_target.target();
        let saved_destination = entity.navigation.suspended_nav_com();
        let category = entity.category();
        let request = match category {
            EntityCategory::Structure => ConcreteSetterRequest::Target {
                requested: saved_target,
            },
            EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft => {
                ConcreteSetterRequest::TargetAndDestination {
                    requested_target: saved_target,
                    requested_destination: saved_destination,
                }
            }
        };
        let prepared = effects.preflight(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            receiver,
            request,
        )?;

        let restored = {
            let entity = self
                .substrate
                .entities
                .get_mut(receiver)
                .expect("preflight cannot remove receiver");
            verb::restore_base(&mut entity.mission)
        };
        debug_assert!(restored);
        effects.apply_target(self, &prepared, saved_target);
        if category != EntityCategory::Structure {
            let setter_ran = effects.apply_destination(self, &prepared, saved_destination);
            if saved_destination.is_some()
                && !setter_ran
                && let Some(entity) = self.substrate.entities.get_mut(receiver)
            {

                entity.navigation.owe_destination_setter();
            }
        }
        Ok(true)
    }
}

impl crate::sim::world::ObjectSubstrate {

    pub(crate) fn mission_assign_exact(
        &mut self,
        receiver: u64,
        requested: MissionId,
        now: u32,
    ) -> Result<(), MissionAuthorityError> {
        let entity = self
            .entities
            .get_mut(receiver)
            .ok_or(MissionAuthorityError::MissingReceiver(receiver))?;
        if !aircraft_allows(entity, requested) {
            return Ok(());
        }
        verb::assign_base(&mut entity.mission, requested, now);
        Ok(())
    }
    pub(crate) fn mission_commence_exact(
        &mut self,
        receiver: u64,
        now: u32,
    ) -> Result<bool, MissionAuthorityError> {
        let entity = self
            .entities
            .get_mut(receiver)
            .ok_or(MissionAuthorityError::MissingReceiver(receiver))?;
        Ok(commence_entity_mission(entity, now))
    }

    pub(crate) fn mission_building_ready_commence(
        &mut self,
        receiver: u64,
        now: u32,
    ) -> Result<bool, MissionAuthorityError> {
        let ready = {
            let entity = self
                .entities
                .get(receiver)
                .ok_or(MissionAuthorityError::MissingReceiver(receiver))?;
            let leaf = entity
                .mission_leaf
                .as_building()
                .ok_or(ReadyUnavailable::WorldLookup)?;
            building_ready_to_commence(BuildingReadyView { leaf })?
        };
        if !ready {
            return Ok(false);
        }

        let Some(entity) = self
            .entities
            .get_mut_if(receiver, commence_entity_mission_writes)
        else {
            return Ok(false);
        };
        if !commence_entity_mission(entity, now) {
            return Ok(false);
        }
        entity.mission_leaf.set_building_ready_latch(0);
        Ok(true)
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::collections::VecDeque;

    use super::super::MissionDispatchTimer;
    use super::super::concrete_effects::{ConcreteEffectEvent, RecordingConcreteMissionEffects};
    use super::super::leaf::MissionLeafState;
    use super::super::state::MissionTestFixture;
    use super::*;
    use crate::sim::combat::TargetKind;
    use crate::sim::game_entity::GameEntity;

    const GUARD: MissionId = MissionId::from_raw(5);
    const MOVE: MissionId = MissionId::from_raw(2);
    const ATTACK: MissionId = MissionId::from_raw(1);

    struct TestReadyProvider {
        ready: bool,
        reads: Cell<u32>,
        missions: RefCell<Vec<MissionCom>>,
    }

    struct SequencedReadyProvider {
        values: RefCell<VecDeque<bool>>,
        reads: Cell<u32>,
        missions: RefCell<Vec<MissionCom>>,
    }

    impl SequencedReadyProvider {
        fn new(values: impl IntoIterator<Item = bool>) -> Self {
            Self {
                values: RefCell::new(values.into_iter().collect()),
                reads: Cell::new(0),
                missions: RefCell::new(Vec::new()),
            }
        }
    }

    impl ready_private::Sealed for SequencedReadyProvider {}

    impl ReadyInputProvider for SequencedReadyProvider {
        fn ready_to_commence(
            &self,
            _world: ReadyWorld<'_>,
            _receiver: u64,
            mission: &MissionCom,
        ) -> bool {
            self.reads.set(self.reads.get() + 1);
            self.missions.borrow_mut().push(mission.clone());
            self.values
                .borrow_mut()
                .pop_front()
                .expect("sequenced readiness value")
        }
    }

    impl TestReadyProvider {
        fn ready(value: bool) -> Self {
            Self {
                ready: value,
                reads: Cell::new(0),
                missions: RefCell::new(Vec::new()),
            }
        }
    }

    impl ready_private::Sealed for TestReadyProvider {}

    impl ReadyInputProvider for TestReadyProvider {
        fn ready_to_commence(
            &self,
            _world: ReadyWorld<'_>,
            _receiver: u64,
            mission: &MissionCom,
        ) -> bool {
            self.reads.set(self.reads.get() + 1);
            self.missions.borrow_mut().push(mission.clone());
            self.ready
        }
    }

    fn entity(category: EntityCategory, current: MissionId) -> GameEntity {
        let mut entity = GameEntity::test_default(1, "MTNK", "Americans", 5, 5);
        entity.set_category_for_test(category);
        entity.mission_leaf = MissionLeafState::for_entity_category(category);
        entity.mission.apply_test_fixture(MissionTestFixture {
            current,
            suspended: MissionId::NONE,
            queued: MissionId::NONE,
            movement_bypass_latch: 0xa5,
            handler_state: 0x1122_3344,
            mission_start_frame: 0x5566_7788,
            ai_counter: 0x99aa_bbcc,
            dispatch_timer: MissionDispatchTimer::from_raw(-17, -29),
        });
        entity
    }

    fn sim_with(entity: GameEntity) -> Simulation {
        let mut sim = Simulation::new();
        sim.substrate.entities.insert(entity);
        sim
    }

    #[test]
    fn mission_authority_assign_applies_aircraft_gate_before_writes() {
        let mut aircraft = entity(EntityCategory::Aircraft, MissionId::from_raw(4));
        aircraft.mission_leaf = MissionLeafState::aircraft_raw_for_test(9, 1);
        let before = aircraft.mission.clone();
        let mut sim = sim_with(aircraft);

        sim.substrate
            .mission_assign_exact(1, MissionId::NONE, 10)
            .unwrap();
        assert_eq!(sim.substrate.entities.get(1).unwrap().mission, before);

        sim.substrate
            .mission_assign_exact(1, MissionId::from_raw(0x1a), 10)
            .unwrap();
        assert_eq!(
            sim.substrate.entities.get(1).unwrap().mission.current(),
            MissionId::from_raw(0x1a)
        );
    }

    #[test]
    fn mission_authority_assign_preserves_base_guard_and_raw_ids() {
        let mut sim = sim_with(entity(EntityCategory::Unit, MissionId::from_raw(28)));
        let before = sim.substrate.entities.get(1).unwrap().mission.clone();
        sim.substrate.mission_assign_exact(1, GUARD, 10).unwrap();
        assert_eq!(sim.substrate.entities.get(1).unwrap().mission, before);

        let unknown = MissionId::from_raw(0x1234_5678);
        sim.substrate.mission_assign_exact(1, unknown, 11).unwrap();
        assert_eq!(
            sim.substrate.entities.get(1).unwrap().mission.current(),
            unknown
        );
    }

    #[test]
    fn mission_authority_queue_writes_before_a_not_ready_answer() {
        let mut sim = sim_with(entity(EntityCategory::Unit, GUARD));

        mission_queue_exact(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            1,
            MOVE,
            1,
            10,
            &TestReadyProvider::ready(false),
        )
        .unwrap();

        let after = sim.substrate.entities.get(1).unwrap();
        assert_eq!(after.mission.current(), GUARD);
        assert_eq!(after.mission.queued(), MOVE);
        assert_eq!(after.mission.movement_bypass_latch(), 0);
    }

    #[test]
    fn mission_authority_queue_tests_only_low_byte_of_commence_now() {
        for commence_now in [0x100, 0x1_0000, i32::MIN] {
            let mut sim = sim_with(entity(EntityCategory::Unit, GUARD));
            let readiness = TestReadyProvider::ready(true);

            mission_queue_exact(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                1,
                MOVE,
                commence_now,
                10,
                &readiness,
            )
            .unwrap();

            let after = sim.substrate.entities.get(1).unwrap();
            assert_eq!(after.mission.current(), GUARD);
            assert_eq!(after.mission.queued(), MOVE);
            assert_eq!(readiness.reads.get(), 0);
        }

        let mut sim = sim_with(entity(EntityCategory::Unit, GUARD));
        let readiness = TestReadyProvider::ready(true);
        mission_queue_exact(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            1,
            MOVE,
            0x101,
            10,
            &readiness,
        )
        .unwrap();

        let after = sim.substrate.entities.get(1).unwrap();
        assert_eq!(after.mission.current(), MOVE);
        assert_eq!(after.mission.queued(), MissionId::NONE);
        assert_eq!(readiness.reads.get(), 1);
    }

    #[test]
    fn aircraft_mission_authority_queue_gate_covers_manager_unknown_and_none() {
        for requested in [MissionId::NONE, MissionId::from_raw(0x1234_5678)] {
            let mut aircraft = entity(EntityCategory::Aircraft, MissionId::from_raw(4));
            aircraft.mission_leaf = MissionLeafState::aircraft_raw_for_test(9, 1);
            let before_mission = aircraft.mission.clone();
            let before_leaf = aircraft.mission_leaf;
            let mut sim = sim_with(aircraft);
            let readiness = TestReadyProvider::ready(true);

            mission_queue_exact(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                1,
                requested,
                1,
                10,
                &readiness,
            )
            .unwrap();

            let after = sim.substrate.entities.get(1).unwrap();
            assert_eq!(after.mission, before_mission);
            assert_eq!(after.mission_leaf, before_leaf);
            assert_eq!(readiness.reads.get(), 0);
        }

        let mut protected_request = entity(EntityCategory::Aircraft, MissionId::from_raw(4));
        protected_request.mission_leaf = MissionLeafState::aircraft_raw_for_test(9, 1);
        let mut sim = sim_with(protected_request);
        mission_queue_exact(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            1,
            MissionId::from_raw(0x1a),
            0,
            10,
            &TestReadyProvider::ready(false),
        )
        .unwrap();
        assert_eq!(
            sim.substrate.entities.get(1).unwrap().mission.queued(),
            MissionId::from_raw(0x1a)
        );

        let mut managed = entity(EntityCategory::Aircraft, MissionId::from_raw(4));
        managed.mission_leaf = MissionLeafState::aircraft_raw_for_test(9, 1);
        managed.seldom.airstrike.set_test_link(Some(999));
        let unknown = MissionId::from_raw(0x1234_5678);
        let mut sim = sim_with(managed);
        mission_queue_exact(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            1,
            unknown,
            0,
            10,
            &TestReadyProvider::ready(false),
        )
        .unwrap();
        assert_eq!(
            sim.substrate.entities.get(1).unwrap().mission.queued(),
            unknown
        );
    }

    #[test]
    fn mission_authority_queue_outer_guards_do_not_read_readiness() {
        for (current, requested) in [
            (MissionId::from_raw(19), MOVE),
            (MissionId::from_raw(28), GUARD),
        ] {
            let mut sim = sim_with(entity(EntityCategory::Unit, current));
            let before = sim.substrate.entities.get(1).unwrap().mission.clone();
            let readiness = TestReadyProvider::ready(true);

            mission_queue_exact(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                1,
                requested,
                1,
                10,
                &readiness,
            )
            .unwrap();

            assert_eq!(sim.substrate.entities.get(1).unwrap().mission, before);
            assert_eq!(readiness.reads.get(), 0);
        }
    }

    #[test]
    fn mission_authority_queue_none_and_redundant_requests_still_read_once() {
        for requested in [MissionId::NONE, GUARD] {
            let mut sim = sim_with(entity(EntityCategory::Unit, GUARD));
            let before = sim.substrate.entities.get(1).unwrap().mission.clone();
            let readiness = TestReadyProvider::ready(false);

            mission_queue_exact(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                1,
                requested,
                1,
                10,
                &readiness,
            )
            .unwrap();

            assert_eq!(sim.substrate.entities.get(1).unwrap().mission, before);
            assert_eq!(readiness.reads.get(), 1);
        }
    }

    #[test]
    fn aircraft_queue_owned_commence_clears_action_except_for_old_1e() {
        for (old_current, requested, expected_action) in [
            (ATTACK, MOVE, 0),
            (AIRCRAFT_ACTION_EXCEPTION, MissionId::from_raw(0x1a), 9),
        ] {
            let mut aircraft = entity(EntityCategory::Aircraft, old_current);
            aircraft.mission_leaf = MissionLeafState::aircraft_raw_for_test(9, 1);
            let mut sim = sim_with(aircraft);
            let readiness = TestReadyProvider::ready(true);

            mission_queue_exact(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                1,
                requested,
                1,
                10,
                &readiness,
            )
            .unwrap();

            let after = sim.substrate.entities.get(1).unwrap();
            assert_eq!(after.mission.current(), requested);
            assert_eq!(after.mission.queued(), MissionId::NONE);
            assert_eq!(
                after.mission_leaf.as_aircraft().unwrap().action_latch(),
                expected_action
            );
            assert_eq!(readiness.reads.get(), 1);
        }
    }

    #[test]
    fn aircraft_mission_authority_commence_hook_runs_even_with_empty_queue() {
        let mut aircraft = entity(EntityCategory::Aircraft, ATTACK);
        aircraft.mission_leaf = MissionLeafState::aircraft_raw_for_test(9, 1);
        let mut sim = sim_with(aircraft);

        assert!(!sim.substrate.mission_commence_exact(1, 10).unwrap());
        assert_eq!(
            sim.substrate
                .entities
                .get(1)
                .unwrap()
                .mission_leaf
                .as_aircraft()
                .unwrap()
                .action_latch(),
            0
        );
    }

    #[test]
    fn override_target_unavailable_is_fieldwise_noop() {
        let mut building = entity(EntityCategory::Structure, GUARD);
        building
            .attack_target
            .set_for_test(Some(TargetKind::Entity(7)));
        let before = building.clone();
        let mut sim = sim_with(building);

        assert!(matches!(
            sim.mission_override_exact(
                1,
                OverridePacket {
                    mission: ATTACK,
                    combat_target: Some(TargetKind::Entity(8)),
                    destination: None,
                }
            ),
            Err(MissionAuthorityError::AuthorityUnavailable(
                AuthorityUnavailable::TargetSetter(1)
            ))
        ));
        let after = sim.substrate.entities.get(1).unwrap();
        assert_eq!(after.mission, before.mission);
        assert_eq!(after.attack_target.target(), before.attack_target.target());
        assert_eq!(
            after.seldom.suspended_attack_target.target(),
            before.seldom.suspended_attack_target.target()
        );
    }

    #[test]
    fn override_destination_unavailable_is_fieldwise_noop() {
        let mut sim = sim_with(entity(EntityCategory::Unit, GUARD));
        let before = sim.substrate.entities.get(1).unwrap().clone();
        let mut effects = RecordingConcreteMissionEffects::available();
        effects.allow_destination = false;

        assert!(matches!(
            sim.mission_override_exact_with_effects(
                1,
                OverridePacket {
                    mission: ATTACK,
                    combat_target: None,
                    destination: Some(NavTargetRef::cell(8, 9)),
                },
                &mut effects,
            ),
            Err(MissionAuthorityError::AuthorityUnavailable(
                AuthorityUnavailable::DestinationSetter(1)
            ))
        ));
        let after = sim.substrate.entities.get(1).unwrap();
        assert_eq!(after.mission, before.mission);
        assert_eq!(
            after.navigation.suspended_nav_com(),
            before.navigation.suspended_nav_com()
        );
    }

    #[test]
    fn foot_override_provider_order_includes_same_identity_target_dispatch() {
        let mut unit = entity(EntityCategory::Unit, GUARD);
        let active_target = TargetKind::Entity(7);
        unit.seldom
            .rearm_timer
            .set_for_test(crate::sim::timer::CdTimer::started(0, 17));
        unit.seldom.weapon_burst.complete_shot(4);
        unit.attack_target.set_for_test(Some(active_target));
        unit.navigation
            .set_nav_com_for_test(Some(NavTargetRef::cell(1, 2)));
        unit.navigation
            .set_pending_destination_setter_for_test(true);
        let mut sim = sim_with(unit);
        let mut effects = RecordingConcreteMissionEffects::available();

        sim.mission_override_exact_with_effects(
            1,
            OverridePacket {
                mission: ATTACK,
                combat_target: Some(TargetKind::Entity(7)),
                destination: Some(NavTargetRef::cell(8, 9)),
            },
            &mut effects,
        )
        .unwrap();

        assert_eq!(effects.events.len(), 3);
        assert!(matches!(
            effects.events[0],
            ConcreteEffectEvent::Preflight {
                request: ConcreteSetterRequest::TargetAndDestination { .. },
                ..
            }
        ));
        assert!(matches!(
            effects.events[1],
            ConcreteEffectEvent::Target {
                requested: Some(TargetKind::Entity(7)),
                mission_current: ATTACK,
                suspended_mission: GUARD,
                archived_target: Some(TargetKind::Entity(7)),
                archived_destination: Some(NavTargetRef::Cell { rx: 1, ry: 2 }),
                ..
            }
        ));
        assert!(matches!(
            effects.events[2],
            ConcreteEffectEvent::Destination {
                requested: Some(NavTargetRef::Cell { rx: 8, ry: 9 }),
                mission_current: ATTACK,
                installed_target: Some(TargetKind::Entity(7)),
                ..
            }
        ));
        let installed = sim
            .substrate
            .entities
            .get(1)
            .unwrap()
            .attack_target
            .target()
            .unwrap();
        assert_eq!(
            sim.substrate
                .entities
                .get(1)
                .unwrap()
                .seldom
                .rearm_timer
                .timer(),
            crate::sim::timer::CdTimer::started(0, 17)
        );
        assert_eq!(
            sim.substrate
                .entities
                .get(1)
                .unwrap()
                .seldom
                .weapon_burst
                .index(),
            1
        );
        assert_eq!(installed, TargetKind::Entity(7));
        assert!(
            !sim.substrate
                .entities
                .get(1)
                .unwrap()
                .navigation
                .pending_destination_setter()
        );
    }

    #[test]
    fn override_transaction_traces_each_concrete_category_and_building_never_sets_nav() {
        for category in [
            EntityCategory::Structure,
            EntityCategory::Unit,
            EntityCategory::Infantry,
            EntityCategory::Aircraft,
        ] {
            let mut receiver = entity(category, GUARD);
            receiver
                .attack_target
                .set_for_test(Some(TargetKind::Entity(7)));
            receiver
                .navigation
                .set_nav_com_for_test(Some(NavTargetRef::cell(1, 2)));
            let mut sim = sim_with(receiver);
            let mut effects = RecordingConcreteMissionEffects::available();

            sim.mission_override_exact_with_effects(
                1,
                OverridePacket {
                    mission: ATTACK,
                    combat_target: Some(TargetKind::Entity(8)),
                    destination: Some(NavTargetRef::cell(8, 9)),
                },
                &mut effects,
            )
            .unwrap();

            let after = sim.substrate.entities.get(1).unwrap();
            assert_eq!(after.mission.current(), ATTACK);
            assert_eq!(after.mission.suspended(), GUARD);
            assert_eq!(
                after.seldom.suspended_attack_target.target(),
                Some(TargetKind::Entity(7))
            );
            assert!(matches!(
                effects.events[0],
                ConcreteEffectEvent::Preflight { .. }
            ));
            assert!(matches!(
                effects.events[1],
                ConcreteEffectEvent::Target {
                    mission_current: ATTACK,
                    suspended_mission: GUARD,
                    archived_target: Some(TargetKind::Entity(7)),
                    ..
                }
            ));

            if category == EntityCategory::Structure {
                assert_eq!(effects.events.len(), 2);
                assert_eq!(after.navigation.nav_com(), Some(NavTargetRef::cell(1, 2)));
                assert_eq!(after.navigation.suspended_nav_com(), None);
            } else {
                assert_eq!(effects.events.len(), 3);
                assert_eq!(
                    after.navigation.suspended_nav_com(),
                    Some(NavTargetRef::cell(1, 2))
                );
                assert_eq!(after.navigation.nav_com(), Some(NavTargetRef::cell(8, 9)));
                assert!(matches!(
                    effects.events[2],
                    ConcreteEffectEvent::Destination {
                        mission_current: ATTACK,
                        installed_target: Some(TargetKind::Entity(8)),
                        ..
                    }
                ));
            }
        }
    }

    #[test]
    fn guarded_override_base_still_archives_and_runs_concrete_setters() {
        let deliberate = MissionId::from_raw(28);
        let mut unit = entity(EntityCategory::Unit, deliberate);
        unit.attack_target.set_for_test(Some(TargetKind::Entity(7)));
        unit.navigation
            .set_nav_com_for_test(Some(NavTargetRef::cell(1, 2)));
        let before_mission = unit.mission.clone();
        let mut sim = sim_with(unit);
        let mut effects = RecordingConcreteMissionEffects::available();

        sim.mission_override_exact_with_effects(
            1,
            OverridePacket {
                mission: GUARD,
                combat_target: Some(TargetKind::Entity(8)),
                destination: Some(NavTargetRef::cell(8, 9)),
            },
            &mut effects,
        )
        .unwrap();

        let after = sim.substrate.entities.get(1).unwrap();
        assert_eq!(after.mission, before_mission);
        assert_eq!(
            after.seldom.suspended_attack_target.target(),
            Some(TargetKind::Entity(7))
        );
        assert_eq!(
            after.navigation.suspended_nav_com(),
            Some(NavTargetRef::cell(1, 2))
        );
        assert_eq!(after.attack_target.target(), Some(TargetKind::Entity(8)));
        assert_eq!(after.navigation.nav_com(), Some(NavTargetRef::cell(8, 9)));
        assert!(matches!(
            effects.events.as_slice(),
            [
                ConcreteEffectEvent::Preflight { .. },
                ConcreteEffectEvent::Target {
                    mission_current,
                    suspended_mission,
                    ..
                },
                ConcreteEffectEvent::Destination { .. }
            ] if *mission_current == deliberate && *suspended_mission == MissionId::NONE
        ));
    }

    #[test]
    fn blocked_aircraft_override_has_empty_trace_and_byte_identical_state() {
        let mut aircraft = entity(EntityCategory::Aircraft, MissionId::from_raw(4));
        aircraft.mission_leaf = MissionLeafState::aircraft_raw_for_test(9, 1);
        aircraft
            .attack_target
            .set_for_test(Some(TargetKind::Entity(7)));
        aircraft
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::cell(1, 2)));
        let before =
            crate::util::save_codec::serialize(&aircraft).expect("serialize blocked Aircraft");
        let mut sim = sim_with(aircraft);
        let mut effects = RecordingConcreteMissionEffects::available();

        sim.mission_override_exact_with_effects(
            1,
            OverridePacket {
                mission: MissionId::NONE,
                combat_target: Some(TargetKind::Entity(8)),
                destination: Some(NavTargetRef::cell(8, 9)),
            },
            &mut effects,
        )
        .unwrap();

        let after = crate::util::save_codec::serialize(sim.substrate.entities.get(1).unwrap())
            .expect("serialize result");
        assert_eq!(after, before);
        assert!(effects.events.is_empty());
    }

    #[test]
    fn restore_success_unavailable_does_not_pop_mission() {
        let mut unit = entity(EntityCategory::Unit, ATTACK);
        unit.mission.apply_test_fixture(MissionTestFixture {
            current: ATTACK,
            suspended: GUARD,
            queued: MOVE,
            movement_bypass_latch: 9,
            handler_state: 10,
            mission_start_frame: 11,
            ai_counter: 12,
            dispatch_timer: MissionDispatchTimer::from_raw(13, 14),
        });
        let before = unit.mission.clone();
        let mut sim = sim_with(unit);

        assert!(matches!(
            sim.mission_restore_exact(1),
            Err(MissionAuthorityError::AuthorityUnavailable(_))
        ));
        assert_eq!(sim.substrate.entities.get(1).unwrap().mission, before);
    }

    #[test]
    fn restore_provider_order_is_target_then_destination_and_retains_archives() {
        let mut unit = entity(EntityCategory::Unit, ATTACK);
        unit.mission.apply_test_fixture(MissionTestFixture {
            current: ATTACK,
            suspended: GUARD,
            queued: MOVE,
            movement_bypass_latch: 9,
            handler_state: 10,
            mission_start_frame: 11,
            ai_counter: 12,
            dispatch_timer: MissionDispatchTimer::from_raw(13, 14),
        });
        unit.seldom
            .suspended_attack_target
            .set_for_test(Some(TargetKind::Entity(7)));
        unit.navigation
            .set_suspended_nav_com_for_test(Some(NavTargetRef::cell(8, 9)));
        let mut sim = sim_with(unit);
        let mut effects = RecordingConcreteMissionEffects::available();

        assert!(
            sim.mission_restore_exact_with_effects(1, &mut effects)
                .unwrap()
        );
        let entity = sim.substrate.entities.get(1).unwrap();
        assert_eq!(entity.mission.current(), GUARD);
        assert_eq!(entity.mission.queued(), MOVE);
        assert_eq!(
            entity.seldom.suspended_attack_target.target(),
            Some(TargetKind::Entity(7))
        );
        assert_eq!(
            entity.navigation.suspended_nav_com(),
            Some(NavTargetRef::cell(8, 9))
        );
        assert!(matches!(
            effects.events.as_slice(),
            [
                ConcreteEffectEvent::Preflight { .. },
                ConcreteEffectEvent::Target { .. },
                ConcreteEffectEvent::Destination { .. }
            ]
        ));
    }

    #[test]
    fn mission_authority_operations_preserve_all_rng_streams() {
        let mut sim = sim_with(entity(EntityCategory::Unit, GUARD));
        let before = (
            sim.scenario_rng.state(),
            sim.main_rng.state(),
            sim.mapgen_rng.state(),
        );
        let readiness = TestReadyProvider::ready(false);

        sim.substrate.mission_assign_exact(1, ATTACK, 1).unwrap();
        mission_queue_exact(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            1,
            MOVE,
            1,
            2,
            &readiness,
        )
        .unwrap();
        let after = (
            sim.scenario_rng.state(),
            sim.main_rng.state(),
            sim.mapgen_rng.state(),
        );
        assert_eq!(after, before);
    }

    #[test]
    fn mission_b8_owner_sequence_refinery_queues_then_sets_latch() {
        let mut sim = sim_with(entity(EntityCategory::Unit, ATTACK));

        mission_refinery_completion_exact(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            1,
            10,
            crate::rules::ruleset::RuleSet::empty_for_test(),
        )
        .unwrap();

        let mission = &sim.substrate.entities.get(1).unwrap().mission;
        assert_eq!(mission.current(), ATTACK);
        assert_eq!(mission.queued(), GUARD);
        assert_eq!(mission.movement_bypass_latch(), 1);
    }

    #[test]
    fn mission_b8_owner_sequence_jumpjet_second_gate_can_commence_and_clear_latch() {
        let mut sim = sim_with(entity(EntityCategory::Unit, ATTACK));
        let readiness = SequencedReadyProvider::new([false, true]);

        mission_jumpjet_move_to_completion_exact(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            1,
            10,
            &readiness,
        )
        .unwrap();

        let mission = &sim.substrate.entities.get(1).unwrap().mission;
        assert_eq!(readiness.reads.get(), 2);
        let reads = readiness.missions.borrow();

        assert_eq!(reads[0].current(), ATTACK);
        assert_eq!(reads[0].queued(), GUARD);
        assert_eq!(reads[0].movement_bypass_latch(), 0);

        assert_eq!(reads[1].current(), ATTACK);
        assert_eq!(reads[1].queued(), GUARD);
        assert_eq!(reads[1].movement_bypass_latch(), 1);
        assert_eq!(mission.current(), GUARD);
        assert_eq!(mission.queued(), MissionId::NONE);
        assert_eq!(mission.movement_bypass_latch(), 0);
    }

    #[test]
    fn mission_b8_owner_sequence_jumpjet_later_false_leaves_latch_set() {
        let mut sim = sim_with(entity(EntityCategory::Unit, ATTACK));
        let readiness = SequencedReadyProvider::new([false, false]);

        mission_jumpjet_move_to_completion_exact(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            1,
            10,
            &readiness,
        )
        .unwrap();

        let mission = &sim.substrate.entities.get(1).unwrap().mission;
        assert_eq!(readiness.reads.get(), 2);
        assert_eq!(mission.current(), ATTACK);
        assert_eq!(mission.queued(), GUARD);
        assert_eq!(mission.movement_bypass_latch(), 1);
    }

    #[test]
    fn building_ready_consume_empty_queue_preserves_latch() {
        let mut building = entity(EntityCategory::Structure, GUARD);
        building.mission_leaf = MissionLeafState::building_raw_for_test(1);
        let mut sim = sim_with(building);

        assert!(
            !sim.substrate
                .mission_building_ready_commence(1, 10)
                .unwrap()
        );
        assert_eq!(
            sim.substrate
                .entities
                .get(1)
                .unwrap()
                .mission_leaf
                .as_building()
                .unwrap()
                .ready_latch(),
            1
        );
    }

    #[test]
    fn building_ready_consume_success_clears_latch() {
        let mut building = entity(EntityCategory::Structure, GUARD);
        building.mission_leaf = MissionLeafState::building_raw_for_test(1);
        building.mission.apply_test_fixture(MissionTestFixture {
            current: GUARD,
            suspended: MissionId::NONE,
            queued: MOVE,
            movement_bypass_latch: 9,
            handler_state: 10,
            mission_start_frame: 11,
            ai_counter: 12,
            dispatch_timer: MissionDispatchTimer::from_raw(13, 14),
        });
        let mut sim = sim_with(building);

        assert!(
            sim.substrate
                .mission_building_ready_commence(1, 10)
                .unwrap()
        );
        let entity = sim.substrate.entities.get(1).unwrap();
        assert_eq!(entity.mission.current(), MOVE);
        assert_eq!(entity.mission_leaf.as_building().unwrap().ready_latch(), 0);
    }
}
