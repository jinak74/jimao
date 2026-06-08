use std::collections::VecDeque;

use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::AnimFollowUp;
use crate::sim::components::NavTargetRef;
use crate::sim::intern::InternedId;

use super::{FrameEffects, Simulation};
use crate::sim::anim_class::AnimStore;
use crate::sim::building_art::set_building_stuff_enabled;
use crate::sim::combat::EntityDamageEvent;
use crate::sim::entity_store::EntityStore;
use crate::sim::movement::DestinationTiming;
use crate::sim::movement::assign_null_destination;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::slave_manager::reset_live_slaves;
use crate::sim::team_script_vm::team_remove_member;
use crate::sim::world::lifecycle::logic_objects::register_open_topped_passenger;
use crate::sim::world::sim_combat_commit::receive_own_health_c4;
use crate::sim::world::techno_ai::building_hit_retaliation;
use crate::sim::world::world_commands::techno_select_voice;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DiscoveryFollowUp {

    TagEvent { id: u64, viewer: InternedId },

    GrandOpening {
        id: u64,
        scenario_initialization: bool,
    },
}

impl DiscoveryFollowUp {

    fn still_applies(self, entities: &EntityStore) -> bool {
        match self {
            Self::TagEvent { id, .. } => entities.contains(id),
            Self::GrandOpening { id, .. } => entities
                .get(id)
                .is_some_and(|entity| entity.is_object_alive() && !entity.in_limbo()),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct DiscoveryFollowUps(Vec<DiscoveryFollowUp>);

impl DiscoveryFollowUps {

    pub(crate) fn push(&mut self, follow_up: DiscoveryFollowUp) {
        self.0.push(follow_up);
    }

    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn take(&mut self) -> Vec<DiscoveryFollowUp> {
        std::mem::take(&mut self.0)
    }
}

enum WorldFollowUp {
    Anim(AnimFollowUp),
    Discovery(DiscoveryFollowUp),
}

#[inline]
pub(crate) fn has_world_follow_ups(
    anims: &AnimStore,
    discovery_follow_ups: &crate::sim::world::DiscoveryFollowUps,
) -> bool {
    anims.has_follow_ups() || !discovery_follow_ups.is_empty()
}

fn take_world_follow_ups(
    anim_store: &mut AnimStore,
    discovery_follow_ups: &mut crate::sim::world::DiscoveryFollowUps,
) -> Vec<WorldFollowUp> {
    let anims = anim_store.take_follow_ups();
    let discoveries = discovery_follow_ups.take();
    anims
        .into_iter()
        .map(WorldFollowUp::Anim)
        .chain(discoveries.into_iter().map(WorldFollowUp::Discovery))
        .collect()
}

impl Simulation {

    pub(crate) fn apply_world_follow_ups(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let mut pending = VecDeque::from(take_world_follow_ups(
            &mut self.substrate.anims,
            &mut self.substrate.discovery_follow_ups,
        ));
        while let Some(follow_up) = pending.pop_front() {
            match follow_up {
                WorldFollowUp::Anim(follow_up) => {
                    self.apply_anim_follow_up(follow_up, rules, frame_effects)
                }
                WorldFollowUp::Discovery(follow_up) => {
                    if follow_up.still_applies(&self.substrate.entities) {
                        self.apply_discovery_follow_up(follow_up, rules, frame_effects)
                    }
                }
            }
            for nested in take_world_follow_ups(
                &mut self.substrate.anims,
                &mut self.substrate.discovery_follow_ups,
            )
            .into_iter()
            .rev()
            {
                pending.push_front(nested);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CallFollowUp {

    SelfDestruct { id: u64, then: SelfDestructTail },

    AircraftDestination {
        id: u64,
        target: Option<NavTargetRef>,
    },

    QueueMission {
        id: u64,
        mission: crate::sim::mission::MissionType,
        commence: bool,
    },

    FootNullTail { id: u64 },

    PowerOffTail { id: u64 },


    PickupCrate { id: u64, cell: (i16, i16) },

    Damage(DamageNote),

    Light(crate::sim::combat::CombatLightRequest),

    Tag(crate::sim::trigger_runtime::TagNote),

    SelectTail { id: u64 },

    BuildingHitTail { id: u64, source: u64 },

    HijackerRefund { vehicle: u64, grinder: u64 },

    Scatter {
        id: u64,
        source: Option<crate::sim::components::DriveCoord>,
        flags: crate::sim::movement::ScatterFlags,
    },

    Idle { id: u64 },

    MissionState { id: u64, state: u32 },

    NullDestination { id: u64 },

    Stun { id: u64 },

    ResetSlaves { master: u64 },

    Limbo { id: u64 },

    Deactivate { id: u64 },

    Reactivate { id: u64 },

    TechRecheck { house: InternedId },

    ChangeOwner { id: u64, owner: InternedId },

    RaidOver { building: u64 },

    HospitalExit { building: u64, promote: bool },

    TeamRemove { team: u64, id: u64 },

    TeamAdd { team: u64, id: u64 },

    TeamRemoveTail { team: u64, other_initiated: bool },

    AssignMission {
        id: u64,
        mission: crate::sim::mission::MissionType,
    },

    MissionTimer { id: u64, start: i32, delay: i32 },

    Commence { id: u64 },

    ArchiveTarget {
        id: u64,
        target: Option<crate::sim::combat::TargetKind>,
    },

    TeslaCharge { id: u64 },

    FactoryQueues {
        owner: InternedId,
        category: crate::sim::production::ProductionCategory,
    },

    SettleAbandoned {
        owner: InternedId,
        holder: crate::sim::production::FactoryHolder,
        abandoned: crate::sim::production::AbandonedObject,
    },

    DeleteFactory {
        holder: crate::sim::production::FactoryHolder,
    },

    WaypointStop { id: u64 },

    UnitDestination {
        id: u64,
        target: NavTargetRef,
        clear_queue: bool,
    },

    AdmitBullet {
        weapon: InternedId,
        bullet_id: u64,
        bullet: crate::sim::combat::FiredBullet,
    },

    ParasiteExit { owner: u64 },

    GuardOrders { id: u64 },

    OpenToppedLogic { id: u64 },

    BuildingStuff { id: u64, enabled: bool },

    ReleaseLift { id: u64 },

    Target {
        id: u64,
        target: Option<crate::sim::combat::TargetKind>,
        discard_effects: bool,
    },

    Destination {
        id: u64,
        target: Option<NavTargetRef>,
        keep_queue: bool,
    },

    NavQueuePop { id: u64 },

    FindPathFailureTail { id: u64, left_team: bool },

    Teardown(Teardown),

    CloakFieldEntry { id: u64, registry: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Teardown {

    UnInit { id: u64, effects: bool },

    DestroyBullet { id: u64 },

    RetireParticleSystem { id: u64 },

    DeleteParticleSystem { id: u64 },

    FlyRetreat { id: u64 },
}

impl Teardown {

    fn acted_on(self) -> Option<(u64, Option<u64>)> {
        match self {
            Self::UnInit { id, .. } | Self::FlyRetreat { id } => Some((id, None)),
            Self::DestroyBullet { .. }
            | Self::RetireParticleSystem { .. }
            | Self::DeleteParticleSystem { .. } => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DamageNote {

    Object(EntityDamageEvent),

    Area {
        impact: crate::sim::projectile::ProjectileCoord,
        damage: i32,
        affects_tiberium: bool,
        origin: (u64, Option<InternedId>, InternedId),
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SelfDestructTail {

    FlyDestination,

    JumpjetDestination,

    TunnelDestination,
}

impl SelfDestructTail {
    fn apply(self, locomotor: &mut LocomotorState) {
        match self {
            Self::FlyDestination => {
                if let Some(fly) = locomotor.fly_runtime_mut() {
                    fly.clear_destination();
                }
            }
            Self::JumpjetDestination => {
                if let Some(jumpjet) = locomotor.jumpjet_runtime_mut() {
                    jumpjet.clear_failed_stop_destination();
                }
            }
            Self::TunnelDestination => {
                if let Some(tunnel) = locomotor.tunnel_runtime_mut() {
                    tunnel.set_destination(crate::sim::movement::tunnel_movement::NULL_COORD);
                }
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct CallFollowUps {
    notes: Vec<CallFollowUp>,

    applying: VecDeque<(CallFollowUp, LeftAlive)>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct LeftAlive {
    object: bool,
    target: bool,
}

impl LeftAlive {
    fn of(note: &CallFollowUp, entities: &EntityStore) -> Self {
        let Some((object, target)) = note.acted_on() else {
            return Self::default();
        };
        Self {
            object: lives(entities, object),
            target: target.is_some_and(|target| lives(entities, target)),
        }
    }

    fn died(self, note: &CallFollowUp, entities: &EntityStore) -> bool {
        if self == Self::default() {
            return false;
        }
        let Some((object, target)) = note.acted_on() else {
            return false;
        };
        (self.object && !lives(entities, object))
            || (self.target && target.is_some_and(|target| !lives(entities, target)))
    }
}

fn lives(entities: &EntityStore, id: u64) -> bool {
    entities
        .get(id)
        .is_some_and(crate::sim::game_entity::GameEntity::is_ai_alive)
}

impl CallFollowUp {

    fn acted_on(&self) -> Option<(u64, Option<u64>)> {
        match *self {
            Self::SelfDestruct { id, .. }
            | Self::QueueMission { id, .. }
            | Self::FootNullTail { id }
            | Self::PowerOffTail { id }
            | Self::PickupCrate { id, .. }
            | Self::SelectTail { id }
            | Self::Scatter { id, .. }
            | Self::Idle { id }
            | Self::MissionState { id, .. }
            | Self::NullDestination { id }
            | Self::Stun { id }
            | Self::ResetSlaves { master: id }
            | Self::Deactivate { id }
            | Self::Reactivate { id }
            | Self::HospitalExit { building: id, .. }
            | Self::AssignMission { id, .. }
            | Self::MissionTimer { id, .. }
            | Self::Commence { id }
            | Self::TeslaCharge { id }
            | Self::WaypointStop { id }
            | Self::ParasiteExit { owner: id }
            | Self::GuardOrders { id }
            | Self::OpenToppedLogic { id }
            | Self::BuildingStuff { id, .. }
            | Self::ReleaseLift { id }
            | Self::NavQueuePop { id }
            | Self::FindPathFailureTail { id, .. }
            | Self::Limbo { id }
            | Self::ChangeOwner { id, .. }
            | Self::TeamAdd { id, .. }
            | Self::CloakFieldEntry { id, .. } => Some((id, None)),
            Self::Teardown(note) => note.acted_on(),
            Self::BuildingHitTail { id, source } => Some((id, Some(source))),
            Self::AircraftDestination { id, target } | Self::Destination { id, target, .. } => {
                Some((id, target.and_then(NavTargetRef::object_id)))
            }
            Self::UnitDestination { id, target, .. } => Some((id, target.object_id())),
            Self::ArchiveTarget { id, target } | Self::Target { id, target, .. } => Some((
                id,
                target.and_then(crate::sim::combat::TargetKind::object_id),
            )),
            Self::Damage(_)
            | Self::Light(_)
            | Self::Tag(_)
            | Self::HijackerRefund { .. }
            | Self::TechRecheck { .. }
            | Self::RaidOver { .. }
            | Self::TeamRemove { .. }
            | Self::TeamRemoveTail { .. }
            | Self::FactoryQueues { .. }
            | Self::SettleAbandoned { .. }
            | Self::DeleteFactory { .. }
            | Self::AdmitBullet { .. } => None,
        }
    }
}

impl CallFollowUps {

    pub(crate) fn push(&mut self, follow_up: CallFollowUp) {
        self.notes.push(follow_up);
    }

    pub(crate) fn damage(&mut self, note: DamageNote) {
        self.push(CallFollowUp::Damage(note));
    }

    pub(crate) fn tag(&mut self, note: crate::sim::trigger_runtime::TagNote) {
        self.push(CallFollowUp::Tag(note));
    }

    pub(crate) fn scatter(
        &mut self,
        id: u64,
        source: Option<crate::sim::components::DriveCoord>,
        flags: crate::sim::movement::ScatterFlags,
    ) {
        self.push(CallFollowUp::Scatter { id, source, flags });
    }

    pub(crate) fn idle(&mut self, id: u64) {
        self.push(CallFollowUp::Idle { id });
    }

    pub(crate) fn null_destination(&mut self, id: u64) {
        self.push(CallFollowUp::NullDestination { id });
    }

    pub(crate) fn target(
        &mut self,
        id: u64,
        target: Option<crate::sim::combat::TargetKind>,
        discard_effects: bool,
    ) {
        self.push(CallFollowUp::Target {
            id,
            target,
            discard_effects,
        });
    }

    pub(crate) fn destination(&mut self, id: u64, target: Option<NavTargetRef>, keep_queue: bool) {
        self.push(CallFollowUp::Destination {
            id,
            target,
            keep_queue,
        });
    }

    pub(crate) fn admit_bullet(
        &mut self,
        interner: &mut crate::sim::intern::StringInterner,
        weapon: &crate::rules::weapon_type::WeaponType,
        bullet_id: u64,
        bullet: crate::sim::combat::FiredBullet,
    ) {
        let weapon = interner.intern(&weapon.id);
        self.push(CallFollowUp::AdmitBullet {
            weapon,
            bullet_id,
            bullet,
        });
    }

    #[inline]
    pub(crate) fn len(&self) -> usize {
        self.notes.len()
    }

    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.notes.is_empty()
    }

    fn begin_applying(&mut self, entities: &EntityStore) -> VecDeque<(CallFollowUp, LeftAlive)> {
        let mut pending = std::mem::take(&mut self.applying);
        debug_assert!(pending.is_empty());
        for (index, note) in self.notes.drain(..).enumerate() {
            let alive = if index == 0 {
                LeftAlive::default()
            } else {
                LeftAlive::of(&note, entities)
            };
            pending.push_back((note, alive));
        }
        pending
    }

    fn move_to_front_of(
        &mut self,
        entities: &EntityStore,
        pending: &mut VecDeque<(CallFollowUp, LeftAlive)>,
    ) {
        for (index, nested) in self.notes.drain(..).enumerate().rev() {
            let alive = if index == 0 {
                LeftAlive::default()
            } else {
                LeftAlive::of(&nested, entities)
            };
            pending.push_front((nested, alive));
        }
    }

    fn finish_applying(&mut self, pending: VecDeque<(CallFollowUp, LeftAlive)>) {
        debug_assert!(pending.is_empty());
        if pending.capacity() > self.applying.capacity() {
            self.applying = pending;
        }
    }
}

impl Simulation {

    #[inline]
    pub(crate) fn apply_call_follow_ups(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if !self.substrate.call_follow_ups.is_empty() {
            self.apply_left_call_follow_ups(rules, frame_effects);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn apply_call_follow_ups_for_test(&mut self, rules: &RuleSet) {
        self.apply_call_follow_ups(rules, &mut FrameEffects::default());
    }

    #[cold]
    fn apply_left_call_follow_ups(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let mut pending = self
            .substrate
            .call_follow_ups
            .begin_applying(&self.substrate.entities);
        while let Some((follow_up, left_alive)) = pending.pop_front() {

            if left_alive.died(&follow_up, &self.substrate.entities) {
                continue;
            }
            match follow_up {
                CallFollowUp::SelfDestruct { id, then } => {
                    receive_own_health_c4(
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &mut self.interner,
                        id,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);

                    if let Some(locomotor) = self
                        .substrate
                        .entities
                        .get_mut(id)
                        .and_then(|entity| entity.locomotor.as_mut())
                    {
                        then.apply(locomotor);
                    }
                }
                CallFollowUp::AircraftDestination { id, target } => {
                    if self.substrate.entities.contains(id) {
                        self.assign_aircraft_destination(id, target, rules, frame_effects);
                    }
                }
                CallFollowUp::QueueMission {
                    id,
                    mission,
                    commence,
                } => {
                    if commence {
                        let now = self.session.binary_frame();
                        let _ = self.mission_queue_exact(
                            id,
                            crate::sim::mission::MissionId::from_known(mission),
                            1,
                            now,
                            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
                        );
                    } else {
                        crate::sim::mission::authority::queue_mission(
                            &mut self.substrate.entities,
                            id,
                            mission,
                        );
                    }
                }
                CallFollowUp::FootNullTail { id } => {
                    let timing = DestinationTiming::from_rules(self.session.binary_frame(), rules);
                    if let Some(entity) = self.substrate.entities.get_mut(id) {
                        let note = entity.note_names();
                        entity.navigation.store_nav_com(None, note);
                        timing.accept(entity);
                    }
                }
                CallFollowUp::PowerOffTail { id } => {
                    if let Some(locomotor) = self
                        .substrate
                        .entities
                        .get_mut(id)
                        .and_then(|entity| entity.locomotor.as_mut())
                    {
                        if let Some(fly) = locomotor.fly_runtime_mut() {
                            fly.clear_fall();
                        }
                        locomotor.power_off();
                    }
                }
                CallFollowUp::PickupCrate { id, cell } => {
                    let _ = crate::sim::crates::pickup_crate(
                        self,
                        rules,
                        rules.overlay_registry(),
                        cell,
                        id,
                        frame_effects,
                    );
                }
                CallFollowUp::Damage(note) => self.commit_damage_note(note, rules, frame_effects),
                CallFollowUp::Light(request) => self.combat_light_requests.emit(request),
                CallFollowUp::Tag(note) => self.raise_tag_note(note, rules, frame_effects),
                CallFollowUp::SelectTail { id } => {
                    techno_select_voice(
                        &self.substrate.entities,
                        &self.interner,
                        &self.session,
                        &mut self.main_rng,
                        &mut self.sound_events,
                        &self.houses,
                        id,
                        rules,
                        frame_effects,
                    );
                    self.planning_select_tail_node(
                        id,
                        super::UninitContext::new(rules).with_effects(frame_effects),
                    );
                }
                CallFollowUp::BuildingHitTail { id, source } => {
                    building_hit_retaliation(
                        &self.substrate.occupancy,
                        &mut self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.substrate.voxel_anims,
                        &self.interner,
                        &self.terrain_objects,
                        &self.session,
                        &mut self.scenario_rng,
                        &self.fog,
                        &self.house_alliances,
                        &self.active_wave_links,
                        &self.houses,
                        self.resolved_terrain.as_ref(),
                        self.overlay_grid.as_ref(),
                        &self.power_states,
                        id,
                        source,
                        rules,
                    );
                }
                CallFollowUp::HijackerRefund { vehicle, grinder } => {
                    crate::sim::reverse_engineering::refund_ground_hijacker(
                        &self.substrate.entities,
                        &self.session,
                        &mut self.houses,
                        vehicle,
                        grinder,
                        rules,
                    );
                }
                CallFollowUp::Scatter { id, source, flags } => {
                    match self.scatter(
                        id,
                        source,
                        flags,
                        rules,
                        Some(rules.overlay_registry()),
                        frame_effects,
                    ) {
                        Ok(true) => self.navigation_requests.bridge_changed(),
                        Ok(false) => {}
                        Err(cause) => log::warn!("{id} did not scatter: {cause}"),
                    }
                }
                CallFollowUp::Idle { id } => {
                    super::enter_idle_mode(
                        self,
                        id,
                        rules,
                        Some(rules.overlay_registry()),
                        frame_effects,
                    );
                }
                CallFollowUp::MissionState { id, state } => {
                    if let Some(entity) = self.substrate.entities.get_mut(id) {
                        entity.mission.set_handler_state(state);
                    }
                }
                CallFollowUp::NullDestination { id } => {
                    assign_null_destination(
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
                        &self.ares_tunnels,
                        &self.trigger_runtime,
                        id,
                        rules,
                    );
                }
                CallFollowUp::Stun { id } => {
                    self.stun(
                        id,
                        super::UninitContext::new(rules).with_effects(frame_effects),
                    );
                }
                CallFollowUp::ResetSlaves { master } => {
                    reset_live_slaves(&mut self.substrate, master);
                }
                CallFollowUp::Limbo { id } => {
                    let _ = self.techno_limbo_with_context(
                        id,
                        super::UninitContext::new(rules).with_effects(frame_effects),
                    );
                }
                CallFollowUp::Deactivate { id } => self.techno_deactivate(id, rules, frame_effects),
                CallFollowUp::Reactivate { id } => self.techno_reactivate(id, rules, frame_effects),
                CallFollowUp::TechRecheck { house } => {
                    if let Some(house) = self.houses.get_mut(&house) {
                        house.request_tech_recheck();
                    }
                }
                CallFollowUp::ChangeOwner { id, owner } => {
                    self.change_owner_with_rules(
                        id,
                        owner,
                        rules,
                        Some(rules.overlay_registry()),
                        frame_effects,
                    );
                }
                CallFollowUp::RaidOver { building } => {
                    crate::sim::ares_garrison::end_raid(&mut self.substrate.entities, building);
                }
                CallFollowUp::HospitalExit { building, promote } => {
                    let registry = Some(rules.overlay_registry());
                    let _ = crate::sim::passenger::depart_cargo_head(
                        self,
                        rules,
                        building,
                        crate::sim::passenger::DepartureRoute::Hospital,
                        |sim, patient, effects| {
                            if promote && let Some(entity) = sim.substrate.entities.get_mut(patient)
                            {
                                entity.veterancy.set_elite();
                            }
                            let _ = crate::sim::production::exit_produced_object(
                                sim,
                                rules,
                                building,
                                patient,
                                (0, 0),
                                registry,
                                effects,
                            );
                            Ok(())
                        },
                        frame_effects,
                    );
                }
                CallFollowUp::TeamRemove { team, id } => {
                    team_remove_member(
                        self.object_placement_scope_depth(),
                        &mut self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.session,
                        &mut self.team_script_vm,
                        &self.houses,
                        &mut self.trigger_runtime,
                        team,
                        id,
                        false,
                    );
                }
                CallFollowUp::TeamAdd { team, id } => {
                    let _ = self.team_add_member(team, id, false, rules, frame_effects);
                }
                CallFollowUp::TeamRemoveTail {
                    team,
                    other_initiated,
                } => {
                    self.team_script_vm
                        .finish_member_removal(team, other_initiated);
                }
                CallFollowUp::AssignMission { id, mission } => {
                    let now = self.session.binary_frame();
                    let _ = self.substrate.mission_assign_exact(
                        id,
                        crate::sim::mission::MissionId::from_known(mission),
                        now,
                    );
                }
                CallFollowUp::MissionTimer { id, start, delay } => {
                    if let Some(entity) = self.substrate.entities.get_mut(id) {
                        entity.mission.write_dispatch_epilogue(start, delay);
                    }
                }
                CallFollowUp::Commence { id } => {
                    let now = self.session.binary_frame();
                    let _ = self.substrate.mission_commence_exact(id, now);
                }
                CallFollowUp::ArchiveTarget { id, target } => {
                    if let Some(entity) = self.substrate.entities.get_mut(id) {
                        entity.set_archive_target(target);
                    }
                }
                CallFollowUp::TeslaCharge { id } => {
                    if let Some(entity) = self.substrate.entities.get_mut(id) {
                        entity.seldom.tesla_charger.engage();
                    }
                }
                CallFollowUp::FactoryQueues { owner, category } => {
                    crate::sim::production::update_factory_queue(
                        self,
                        rules,
                        owner,
                        category,
                        frame_effects,
                    );
                }
                CallFollowUp::SettleAbandoned {
                    owner,
                    holder,
                    abandoned,
                } => {
                    crate::sim::production::settle_abandoned(
                        self,
                        rules,
                        owner,
                        holder,
                        abandoned,
                        frame_effects,
                    );
                }
                CallFollowUp::DeleteFactory { holder } => {
                    self.production.delete_factory(holder);
                }
                CallFollowUp::WaypointStop { id } => {
                    let _ = self.stop_or_take_next_waypoint(id, rules, frame_effects);
                }
                CallFollowUp::UnitDestination {
                    id,
                    target,
                    clear_queue,
                } => {
                    let _ =
                        self.set_unit_destination(id, target, rules, clear_queue, frame_effects);
                }
                CallFollowUp::AdmitBullet {
                    weapon,
                    bullet_id,
                    bullet,
                } => {

                    if let Some(weapon) = self.interner.weapon_type(weapon, rules) {
                        crate::sim::combat::admit_fired_bullet(
                            self, rules, weapon, bullet_id, bullet,
                        );
                    }
                }
                CallFollowUp::ParasiteExit { owner } => {
                    self.parasite_exit_unit(owner, rules, frame_effects);
                }
                CallFollowUp::GuardOrders { id } => {
                    self.reset_orders_to_guard(id, rules, frame_effects);
                }
                CallFollowUp::OpenToppedLogic { id } => {
                    register_open_topped_passenger(
                        &mut self.substrate,
                        &mut self.terrain_objects,
                        &mut self.lifecycle_test_events,
                        &mut self.projectiles,
                        &mut self.waves,
                        self.smudge_grid.as_ref(),
                        id,
                    );
                }
                CallFollowUp::BuildingStuff { id, enabled } => {
                    set_building_stuff_enabled(
                        &mut self.substrate,
                        &self.interner,
                        &self.session,
                        &mut self.fog,
                        &self.house_alliances,
                        &mut self.lifecycle_outputs,
                        &mut self.lighting_sources,
                        &self.houses,
                        &self.resolved_terrain,
                        &self.power_states,
                        id,
                        enabled,
                        rules,
                    );
                }
                CallFollowUp::ReleaseLift { id } => {
                    self.release_locomotor(
                        id,
                        true,
                        rules,
                        Some(rules.overlay_registry()),
                        frame_effects,
                    );
                }

                CallFollowUp::Target {
                    id,
                    target,
                    discard_effects,
                } => {
                    let set = if discard_effects {
                        self.assign_target_represented(
                            id,
                            target,
                            rules,
                            &mut FrameEffects::empty(),
                        )
                    } else {
                        self.assign_target_represented(id, target, rules, frame_effects)
                    };
                    if let Err(error) = set {
                        log::warn!("left Target setter for {id}: {error}");
                    }
                }
                CallFollowUp::Destination {
                    id,
                    target,
                    keep_queue,
                } => {
                    let set = if keep_queue {
                        self.assign_destination_keeping_queue(id, target, rules, frame_effects)
                    } else {
                        self.assign_destination_represented(id, target, rules, frame_effects)
                    };
                    if let Err(error) = set {
                        log::warn!("left destination setter for {id}: {error}");
                    }
                }
                CallFollowUp::NavQueuePop { id } => {
                    if let Some(entity) = self.substrate.entities.get_mut(id)
                        && !entity.navigation.nav_queue().is_empty()
                    {
                        entity.navigation.pop_nav_queue_front();
                    }
                }
                CallFollowUp::FindPathFailureTail { id, left_team } => {
                    if let Err(cause) =
                        self.find_path_failure_tail(id, left_team, rules, frame_effects)
                    {
                        log::debug!("{id} Find_Path failure tail: {cause}");
                    }
                }
                CallFollowUp::Teardown(note) => self.apply_teardown(note, rules, frame_effects),
                CallFollowUp::CloakFieldEntry { id, registry } => {
                    let registry = registry.then(|| rules.overlay_registry());
                    let _ = super::techno_ai_cloak::cloak_field_entry(self, id, rules, registry);
                }
            }
            self.substrate
                .call_follow_ups
                .move_to_front_of(&self.substrate.entities, &mut pending);
        }
        self.substrate.call_follow_ups.finish_applying(pending);
    }

    #[inline(never)]
    fn apply_teardown(
        &mut self,
        note: Teardown,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        match note {
            Teardown::UnInit { id, effects } => {
                let context = super::UninitContext::new(rules);
                if effects {
                    self.uninit_with_context(id, context.with_effects(frame_effects));
                } else {
                    self.uninit_with_context(id, context);
                }
            }
            Teardown::DestroyBullet { id } => self.finalize_and_remove_common(
                id,
                super::UninitContext::new(rules).with_effects(frame_effects),
                1,
            ),
            Teardown::RetireParticleSystem { id } => self.retire_particle_system(
                id,
                super::UninitContext::new(rules).with_effects(frame_effects),
            ),
            Teardown::DeleteParticleSystem { id } => self.delete_particle_system_now(
                id,
                super::UninitContext::new(rules).with_effects(frame_effects),
            ),
            Teardown::FlyRetreat { id } => self.fly_retreat_teardown(id, rules, frame_effects),
        }
    }

    fn commit_damage_note(
        &mut self,
        note: DamageNote,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let registry = Some(rules.overlay_registry());
        match note {
            DamageNote::Object(event) => {
                self.commit_direct_damage_receiver(rules, registry, event, frame_effects);
            }
            DamageNote::Area {
                impact,
                damage,
                affects_tiberium,
                origin,
            } => {

                if let Some(warhead) = self.interner.warhead_type(origin.2, rules) {
                    crate::sim::combat::world_receiver::apply_area_damage(
                        self,
                        rules,
                        registry,
                        impact,
                        damage,
                        warhead,
                        affects_tiberium,
                        origin,
                        frame_effects,
                    );
                }
            }
        }
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "follow_ups_tests.rs"]
mod tests;
