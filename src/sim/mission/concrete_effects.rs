use std::collections::BTreeMap;

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::combat::TargetKind;
use crate::sim::combat::in_range::assign_target_fire_teardown;
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::assign_null_destination;
use crate::sim::movement::infantry_destination_inputs_available;
use crate::sim::movement::infantry_setter_receiver;
use crate::sim::movement::unit_setter_receiver;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectState;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::building_admits_target;
use crate::sim::world::entity_object_type;
use crate::sim::world::infiltrator_target_building;

#[cfg(all(test, tests_sim_h_o))]
#[path = "infantry_target_tests.rs"]
mod infantry_target_tests;

#[cfg(all(test, tests_sim_h_o))]
#[path = "building_destination_tests.rs"]
mod building_destination_tests;

mod private {
    pub trait Sealed {}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConcreteSetterRequest {
    Target {
        requested: Option<TargetKind>,
    },
    Destination {
        requested: Option<NavTargetRef>,
    },
    TargetAndDestination {
        requested_target: Option<TargetKind>,
        requested_destination: Option<NavTargetRef>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AuthorityUnavailable {
    #[error("exact concrete Target setter is unavailable for Mission receiver {0}")]
    TargetSetter(u64),
    #[error("exact destination setter is unavailable for Mission receiver {0}")]
    DestinationSetter(u64),
}

pub(crate) trait ConcreteMissionEffects: private::Sealed {
    type Prepared;

    fn preflight(
        &mut self,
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
    ) -> Result<Self::Prepared, AuthorityUnavailable>;

    fn apply_target(
        &mut self,
        sim: &mut Simulation,
        prepared: &Self::Prepared,
        requested: Option<TargetKind>,
    );

    fn apply_destination(
        &mut self,
        sim: &mut Simulation,
        prepared: &Self::Prepared,
        requested: Option<NavTargetRef>,
    ) -> bool;
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Default)]
pub(crate) struct UnavailableConcreteMissionEffects;

#[cfg(any(test, feature = "test-support"))]
impl private::Sealed for UnavailableConcreteMissionEffects {}

#[cfg(any(test, feature = "test-support"))]
impl ConcreteMissionEffects for UnavailableConcreteMissionEffects {
    type Prepared = ();

    fn preflight(
        &mut self,
        _entities: &EntityStore,
        _voxel_anims: &VoxelAnimStore,
        _interner: &StringInterner,
        _terrain_objects: &TerrainObjectStore,
        _session: &ScenarioSession,
        _alliances: &HouseAlliances,
        _houses: &Houses,
        _terrain: Option<&ResolvedTerrainGrid>,
        _overlays: Option<&OverlayGrid>,
        receiver: u64,
        request: ConcreteSetterRequest,
    ) -> Result<Self::Prepared, AuthorityUnavailable> {
        match request {
            ConcreteSetterRequest::Target { .. }
            | ConcreteSetterRequest::TargetAndDestination { .. } => {
                Err(AuthorityUnavailable::TargetSetter(receiver))
            }
            ConcreteSetterRequest::Destination { .. } => {
                Err(AuthorityUnavailable::DestinationSetter(receiver))
            }
        }
    }

    fn apply_target(
        &mut self,
        _sim: &mut Simulation,
        _prepared: &Self::Prepared,
        _requested: Option<TargetKind>,
    ) {
        unreachable!("unavailable provider cannot produce a concrete Target token")
    }

    fn apply_destination(
        &mut self,
        _sim: &mut Simulation,
        _prepared: &Self::Prepared,
        _requested: Option<NavTargetRef>,
    ) -> bool {
        unreachable!("unavailable provider cannot produce a destination token")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RepresentedPrepared {
    receiver: u64,
}

pub(crate) struct RepresentedConcreteMissionEffects<'r> {

    rules: &'r crate::rules::ruleset::RuleSet,
    frame_effects: FrameEffects<'r>,

    keep_queue: bool,
}

impl<'r> RepresentedConcreteMissionEffects<'r> {
    pub(crate) fn new(
        rules: &'r crate::rules::ruleset::RuleSet,
        frame_effects: FrameEffects<'r>,
    ) -> Self {
        Self {
            rules,
            frame_effects,
            keep_queue: false,
        }
    }

    pub(crate) fn keeping_queue(self) -> Self {
        Self {
            keep_queue: true,
            ..self
        }
    }

    fn destination_available(
        &self,
        entities: &EntityStore,
        voxel_anims: &VoxelAnimStore,
        interner: &StringInterner,
        terrain_objects: &TerrainObjectStore,
        session: &ScenarioSession,
        houses: &Houses,
        terrain: Option<&ResolvedTerrainGrid>,
        overlays: Option<&OverlayGrid>,
        receiver: u64,
        destination: Option<NavTargetRef>,
    ) -> bool {
        if let Some(NavTargetRef::Object { id }) = destination
            && !entities.contains(id)
            && !terrain_objects.objects().contains_key(&id)

            && entities.get(receiver).is_some_and(|actor| {
                actor.category() != crate::map::entities::EntityCategory::Structure
            })
        {
            return false;
        }
        let rules = self.rules;
        let Some(destination) = destination else {
            return true;
        };
        let actor = entities.get(receiver).expect("present receiver");
        if matches!(
            actor.category(),
            crate::map::entities::EntityCategory::Unit
                | crate::map::entities::EntityCategory::Infantry
        ) && entity_object_type(interner, actor, rules).is_none()
        {
            return false;
        }

        if (actor.category() == crate::map::entities::EntityCategory::Unit
            && unit_setter_receiver(entities, interner, receiver, rules)
            || actor.category() == crate::map::entities::EntityCategory::Aircraft)
            && !matches!(destination, NavTargetRef::Cell { .. })
            && crate::sim::movement::nav_target_coordinate(
                destination,
                Some(receiver),
                entities,
                voxel_anims,
                terrain_objects,
                terrain,
                Some((rules, interner)),
            )
            .is_err()
        {

            return false;
        }
        !infantry_setter_receiver(entities, interner, receiver, rules)
            || infantry_destination_inputs_available(
                entities,
                voxel_anims,
                interner,
                terrain_objects,
                session,
                houses,
                terrain,
                overlays,
                receiver,
                destination,
                rules,
                Some(self.rules.overlay_registry()),
            )
    }

    fn class_setter_represents(
        &self,
        entities: &EntityStore,
        interner: &StringInterner,
        receiver: u64,
    ) -> bool {
        use crate::map::entities::EntityCategory;
        let Some(actor) = entities.get(receiver) else {
            return false;
        };
        match actor.category() {
            EntityCategory::Structure => true,
            EntityCategory::Unit => unit_setter_receiver(entities, interner, receiver, self.rules),
            EntityCategory::Infantry => {
                infantry_setter_receiver(entities, interner, receiver, self.rules)
            }
            EntityCategory::Aircraft => true,
        }
    }
}

impl private::Sealed for RepresentedConcreteMissionEffects<'_> {}

impl ConcreteMissionEffects for RepresentedConcreteMissionEffects<'_> {
    type Prepared = RepresentedPrepared;

    fn preflight(
        &mut self,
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
    ) -> Result<Self::Prepared, AuthorityUnavailable> {
        if !entities.contains(receiver) {
            return Err(match request {
                ConcreteSetterRequest::Destination { .. } => {
                    AuthorityUnavailable::DestinationSetter(receiver)
                }
                ConcreteSetterRequest::Target { .. }
                | ConcreteSetterRequest::TargetAndDestination { .. } => {
                    AuthorityUnavailable::TargetSetter(receiver)
                }
            });
        }
        let (target, destination) = match request {
            ConcreteSetterRequest::Target { requested } => (requested, None),
            ConcreteSetterRequest::Destination { requested } => (None, requested),
            ConcreteSetterRequest::TargetAndDestination {
                requested_target,
                requested_destination,
            } => (requested_target, requested_destination),
        };
        if !self.destination_available(
            entities,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            houses,
            terrain,
            overlays,
            receiver,
            destination,
        ) {
            return Err(AuthorityUnavailable::DestinationSetter(receiver));
        }

        if infiltrator_target_building(entities, interner, alliances, receiver, target, self.rules)
            .is_some_and(|building| {
                !self.destination_available(
                    entities,
                    voxel_anims,
                    interner,
                    terrain_objects,
                    session,
                    houses,
                    terrain,
                    overlays,
                    receiver,
                    Some(NavTargetRef::object(building)),
                )
            })
        {
            return Err(AuthorityUnavailable::TargetSetter(receiver));
        }
        Ok(RepresentedPrepared { receiver })
    }

    fn apply_target(
        &mut self,
        sim: &mut Simulation,
        prepared: &Self::Prepared,
        requested: Option<TargetKind>,
    ) {

        let requested = requested.filter(|_| {
            building_admits_target(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.fog,
                &sim.house_alliances,
                &sim.active_wave_links,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                &sim.power_states,
                prepared.receiver,
                requested,
                self.rules,
            )
        });
        let entity = sim
            .substrate
            .entities
            .get(prepared.receiver)
            .expect("preflight guaranteed receiver");
        let changes = entity.attack_target.target() != requested;

        if changes {
            sim.infantry_target_change_action(prepared.receiver, self.rules);
        }
        let entity = sim
            .substrate
            .entities
            .get(prepared.receiver)
            .expect("target-change action retains its receiver");
        let infantry = entity.category() == crate::map::entities::EntityCategory::Infantry;

        if infantry
            && entity
                .mission_leaf
                .as_infantry()
                .is_some_and(|leaf| matches!(leaf.doing(), 27..=30))
            && entity_object_type(&sim.interner, entity, self.rules)
                .is_some_and(|object| !object.deploy_fire)
        {
            return;
        }

        if changes && entity.airstrike_link() == Some(prepared.receiver) {
            sim.airstrike_clear_target(prepared.receiver, self.rules, &mut self.frame_effects);
        }
        let stored = assign_target_stored(
            &sim.substrate.entities,
            sim.terrain_objects.objects(),
            prepared.receiver,
            requested,
            Some((self.rules, &sim.interner)),
        );
        let entity = sim
            .substrate
            .entities
            .get_mut(prepared.receiver)
            .expect("preflight guaranteed receiver");
        if infantry {

            entity.clear_live_path_head();
        }
        if represented_assign_target_admitted(
            entity,
            requested,
            stored,
            self.rules.ares_form(),
            self.rules.npatch_fixes(),
        ) {

            if sim
                .substrate
                .entities
                .get(prepared.receiver)
                .is_some_and(|entity| entity.attack_target.target().is_none())
            {
                sim.substrate.clear_spawn_manager_target(prepared.receiver);
            }
            assign_target_fire_teardown(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.house_alliances,
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                sim.session.binary_frame(),
                prepared.receiver,
                self.rules,
                Some(self.rules.overlay_registry()),
            );

        }

        if infantry
            && let Some(building) = infiltrator_target_building(
                &sim.substrate.entities,
                &sim.interner,
                &sim.house_alliances,
                prepared.receiver,
                requested,
                self.rules,
            )
        {
            self.apply_destination(sim, prepared, Some(NavTargetRef::object(building)));
        }
        if infantry {

            sim.substrate
                .entities
                .get_mut(prepared.receiver)
                .unwrap()
                .seldom
                .tesla_charger
                .clear();
        }
    }

    fn apply_destination(
        &mut self,
        sim: &mut Simulation,
        prepared: &Self::Prepared,
        requested: Option<NavTargetRef>,
    ) -> bool {

        if sim
            .substrate
            .entities
            .get(prepared.receiver)
            .is_some_and(|actor| {
                actor.category() == crate::map::entities::EntityCategory::Structure
            })
        {
            Simulation::set_building_destination(
                &sim.interner,
                &mut sim.substrate,
                prepared.receiver,
                requested,
                self.rules,
            );
            return true;
        }
        if requested.is_none() {
            assign_null_destination(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &mut sim.scenario_rng,
                &sim.fog,
                &sim.house_alliances,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &sim.team_script_vm,
                &sim.houses,
                sim.zone_grid.as_ref(),
                &sim.path_grid,
                &sim.resolved_terrain,
                &sim.shared_cell_dummy,
                sim.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                &sim.ares_tunnels,
                &sim.trigger_runtime,
                prepared.receiver,
                self.rules,
            );
            sim.apply_call_follow_ups(self.rules, &mut self.frame_effects);
            return true;
        }
        let requested = requested.expect("nonnull destination arm");
        if self.class_setter_represents(&sim.substrate.entities, &sim.interner, prepared.receiver) {
            let rules = self.rules;
            match sim
                .substrate
                .entities
                .get(prepared.receiver)
                .expect("preflight guaranteed receiver")
                .category()
            {

                crate::map::entities::EntityCategory::Unit => {
                    let _ = sim.set_unit_destination(
                        prepared.receiver,
                        requested,
                        rules,
                        !self.keep_queue,
                        &mut self.frame_effects,
                    );
                }

                crate::map::entities::EntityCategory::Infantry => {
                    let _ = sim
                        .assign_infantry_destination(
                            prepared.receiver,
                            requested,
                            rules,
                            Some(self.rules.overlay_registry()),
                            &mut self.frame_effects,
                        )
                        .expect("represented Infantry destination dependencies must be available");
                }

                crate::map::entities::EntityCategory::Aircraft => {
                    sim.assign_aircraft_destination(
                        prepared.receiver,
                        Some(requested),
                        rules,
                        &mut self.frame_effects,
                    );
                }
                crate::map::entities::EntityCategory::Structure => {
                    unreachable!("the Building setter took the destination above")
                }
            }
            return true;
        }
        let entity = sim
            .substrate
            .entities
            .get_mut(prepared.receiver)
            .expect("preflight guaranteed receiver");

        represented_assign_destination(entity, Some(requested));
        false
    }
}

pub(crate) fn destination_setter_available(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    receiver: u64,
    requested: NavTargetRef,
    rules: &crate::rules::ruleset::RuleSet,
) -> bool {
    let effects = RepresentedConcreteMissionEffects::new(rules, FrameEffects::empty());
    effects.class_setter_represents(entities, interner, receiver)
        && effects.destination_available(
            entities,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            houses,
            terrain,
            overlays,
            receiver,
            Some(requested),
        )
}

impl Simulation {

    pub(crate) fn set_building_destination(
        interner: &StringInterner,
        substrate: &mut ObjectSubstrate,
        receiver: u64,
        requested: Option<NavTargetRef>,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        let Some(actor) = substrate.entities.get(receiver) else {
            return;
        };
        debug_assert_eq!(
            actor.category(),
            crate::map::entities::EntityCategory::Structure
        );
        if actor.mission.current().known() == Some(super::MissionType::Selling) {
            return;
        }

        let archives = interner
            .object_type_in_category(actor.type_ref(), actor.category().into(), rules)
            .is_some_and(|kind| kind.has_rally_line() || kind.construction_yard);
        if archives {
            substrate
                .entities
                .get_mut(receiver)
                .expect("same Building destination receiver")
                .set_archive_target(requested.map(TargetKind::from));
        }
    }
}

pub(crate) fn assign_target_commits(
    entities: &EntityStore,
    terrain_objects: &BTreeMap<u64, TerrainObjectState>,
    requested: Option<TargetKind>,
) -> bool {
    match requested {
        Some(TargetKind::Entity(id)) => {
            if let Some(target) = entities.get(id) {
                target.lifecycle.object_alive()
                    && target.health.current() != 0
                    && !target.sinking.is_active()
                    && !(target.category() == crate::map::entities::EntityCategory::Infantry
                        && target.mission_leaf.as_infantry().is_some_and(|leaf| {
                            crate::sim::movement::infantry_action::in_death_sequence(leaf.doing())
                        }))
            } else {

                terrain_objects
                    .get(&id)
                    .is_some_and(|target| target.object_alive() && target.health() != 0)
            }
        }
        Some(TargetKind::Cell(..)) | None => true,
    }
}

pub(crate) fn assign_target_stored(
    entities: &EntityStore,
    terrain_objects: &BTreeMap<u64, TerrainObjectState>,
    receiver: u64,
    requested: Option<TargetKind>,
    types: Option<(
        &crate::rules::ruleset::RuleSet,
        &crate::sim::intern::StringInterner,
    )>,
) -> Option<TargetKind> {
    let mut target = requested;
    if let Some(TargetKind::Entity(id)) = target
        && let Some(object) = entities.get(id)
        && object.category() != crate::map::entities::EntityCategory::Structure
        && let Some(bunker) = object.bunker.link().installed_in()
        && let Some(actor) = entities.get(receiver)
        && (actor.temporal.has_link()
            || types.is_some_and(|(rules, interner)| {
                interner
                    .object_type_in_category(actor.type_ref(), actor.category().into(), rules)
                    .and_then(|kind| {
                        crate::sim::combat::combat_weapon::get_weapon(
                            actor, kind, 0, entities, rules, interner,
                        )
                    })
                    .and_then(|weapon| rules.weapon_warhead(weapon))
                    .is_some_and(|warhead| warhead.is_locomotor)
            })
            || actor.airstrike_link() == Some(receiver))
    {
        target = Some(TargetKind::Entity(bunker));
    }
    if target == Some(TargetKind::Entity(receiver))
        && let Some(actor) = entities.get(receiver)
    {
        target = Some(TargetKind::Cell(actor.position.rx(), actor.position.ry()));
    }
    assign_target_commits(entities, terrain_objects, target)
        .then_some(target)
        .flatten()
}

pub(crate) fn represented_assign_target(
    entity: &mut crate::sim::game_entity::GameEntity,
    requested: Option<TargetKind>,
    ares: bool,
    npatch: bool,
) {
    debug_assert!(
        !matches!(requested, Some(TargetKind::Entity(_))),
        "an object target needs assign_target_stored"
    );
    represented_assign_target_admitted(entity, requested, requested, ares, npatch);
}

pub(crate) fn represented_assign_target_admitted(
    entity: &mut crate::sim::game_entity::GameEntity,
    requested: Option<TargetKind>,
    stored: Option<TargetKind>,
    ares: bool,
    npatch: bool,
) -> bool {

    entity.passive_scan.clear_acquired();

    if entity.attack_target.target() == requested {
        return false;
    }

    let requested = if requested.is_some()
        && entity.seldom.type_facts.spawned_non_missile_aircraft()
        && matches!(crate::sim::aircraft::attack_state(entity), Some(5..=9))
        && let Some(ammo) = entity.ammo_mut()
        && ammo.current() != 0
    {
        ammo.empty();
        None
    } else {
        stored
    };

    let note = entity.note_names();
    if requested.is_none() {

        if !ares && !(npatch && entity.seldom.weapon_burst.index() != 0) {
            entity.seldom.weapon_burst.reset();
        }
    }

    entity.attack_target.set(requested, note);

    if requested.is_none() {
        entity.release_fire_particle_system();
    }
    true
}

pub(crate) fn represented_assign_destination(
    entity: &mut crate::sim::game_entity::GameEntity,
    requested: Option<NavTargetRef>,
) {
    match requested {
        Some(target) => crate::sim::movement::navcom::publish_nav_com(entity, target),
        None => {
            let note = entity.note_names();
            entity.navigation.publish_nav_com(None, note);
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RecordingPrepared {
    receiver: u64,
    request: ConcreteSetterRequest,
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConcreteEffectEvent {
    Preflight {
        receiver: u64,
        request: ConcreteSetterRequest,
    },
    Target {
        receiver: u64,
        requested: Option<TargetKind>,
        mission_current: super::MissionId,
        suspended_mission: super::MissionId,
        archived_target: Option<TargetKind>,
        archived_destination: Option<NavTargetRef>,
    },
    Destination {
        receiver: u64,
        requested: Option<NavTargetRef>,
        mission_current: super::MissionId,
        installed_target: Option<TargetKind>,
    },
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug)]
pub(crate) struct RecordingConcreteMissionEffects {
    pub allow_target: bool,
    pub allow_destination: bool,
    pub events: Vec<ConcreteEffectEvent>,
}

#[cfg(any(test, feature = "test-support"))]
impl RecordingConcreteMissionEffects {
    pub(crate) fn available() -> Self {
        Self {
            allow_target: true,
            allow_destination: true,
            events: Vec::new(),
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl private::Sealed for RecordingConcreteMissionEffects {}

#[cfg(any(test, feature = "test-support"))]
impl ConcreteMissionEffects for RecordingConcreteMissionEffects {
    type Prepared = RecordingPrepared;

    fn preflight(
        &mut self,
        _entities: &EntityStore,
        _voxel_anims: &VoxelAnimStore,
        _interner: &StringInterner,
        _terrain_objects: &TerrainObjectStore,
        _session: &ScenarioSession,
        _alliances: &HouseAlliances,
        _houses: &Houses,
        _terrain: Option<&ResolvedTerrainGrid>,
        _overlays: Option<&OverlayGrid>,
        receiver: u64,
        request: ConcreteSetterRequest,
    ) -> Result<Self::Prepared, AuthorityUnavailable> {
        self.events
            .push(ConcreteEffectEvent::Preflight { receiver, request });
        match request {
            ConcreteSetterRequest::Target { .. } if !self.allow_target => {
                return Err(AuthorityUnavailable::TargetSetter(receiver));
            }
            ConcreteSetterRequest::TargetAndDestination { .. } => {
                if !self.allow_target {
                    return Err(AuthorityUnavailable::TargetSetter(receiver));
                }
                if !self.allow_destination {
                    return Err(AuthorityUnavailable::DestinationSetter(receiver));
                }
            }
            ConcreteSetterRequest::Destination { .. } => {
                if !self.allow_destination {
                    return Err(AuthorityUnavailable::DestinationSetter(receiver));
                }
            }
            ConcreteSetterRequest::Target { .. } => {}
        }
        Ok(RecordingPrepared { receiver, request })
    }

    fn apply_target(
        &mut self,
        sim: &mut Simulation,
        prepared: &Self::Prepared,
        requested: Option<TargetKind>,
    ) {
        debug_assert!(match prepared.request {
            ConcreteSetterRequest::Target {
                requested: prepared_target,
            } => prepared_target == requested,
            ConcreteSetterRequest::TargetAndDestination {
                requested_target, ..
            } => requested_target == requested,
            ConcreteSetterRequest::Destination { .. } => false,
        });
        let entity = sim
            .substrate
            .entities
            .get_mut(prepared.receiver)
            .expect("preflight guaranteed receiver");
        self.events.push(ConcreteEffectEvent::Target {
            receiver: prepared.receiver,
            requested,
            mission_current: entity.mission.current(),
            suspended_mission: entity.mission.suspended(),
            archived_target: entity.seldom.suspended_attack_target.target(),
            archived_destination: entity.navigation.suspended_nav_com(),
        });
        if entity.attack_target.target() != requested {
            entity.attack_target.set_for_test(requested);
        }
    }

    fn apply_destination(
        &mut self,
        sim: &mut Simulation,
        prepared: &Self::Prepared,
        requested: Option<NavTargetRef>,
    ) -> bool {
        debug_assert!(match prepared.request {
            ConcreteSetterRequest::Destination {
                requested: destination,
            }
            | ConcreteSetterRequest::TargetAndDestination {
                requested_destination: destination,
                ..
            } => destination == requested,
            ConcreteSetterRequest::Target { .. } => false,
        });
        let entity = sim
            .substrate
            .entities
            .get_mut(prepared.receiver)
            .expect("preflight guaranteed receiver");
        self.events.push(ConcreteEffectEvent::Destination {
            receiver: prepared.receiver,
            requested,
            mission_current: entity.mission.current(),
            installed_target: entity.attack_target.target(),
        });
        entity.navigation.set_nav_com_aux_for_test(None);
        entity.navigation.set_nav_com_for_test(requested);
        entity
            .navigation
            .set_pending_destination_setter_for_test(false);
        false
    }
}
