use crate::rules::ruleset::RuleSet;
use crate::sim::aircraft::airfield::aircraft_find_docking_bay;
use crate::sim::aircraft::airfield::aircraft_nearest_friendly_airfield_cell;
use crate::sim::components::NavTargetRef;
use crate::sim::mission::authority::mission_ready_to_commence;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::radio::{RadioMessage, RadioPayload, RadioResponse};
use crate::sim::team_script_vm::leave_team;
use crate::sim::team_script_vm::team_has_entered_map;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;
use crate::sim::world::display_layers::DisplayLayer;
use crate::sim::world::entity_display_layer;
use crate::sim::world::entity_object_type;
use crate::sim::world::owner_is_human;

#[cfg(all(test, tests_sim_a_b))]
#[path = "idle_entry_tests.rs"]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct IdleFacts {

    suspended: bool,

    airstrike: bool,

    mission_only: bool,

    passengers: bool,

    human: bool,

    armed: bool,

    weapon: bool,

    ammo: i32,

    type_ammo: i32,

    docks: bool,

    airport_bound: bool,

    in_playfield: bool,

    landed: bool,
}

trait IdleHost {

    fn current(&mut self) -> MissionId;

    fn queued(&mut self) -> MissionId;

    fn restore(&mut self) -> MissionId;

    fn restart_patrol(&mut self);

    fn commence(&mut self);

    fn foot_enter_idle(&mut self) -> bool;

    fn team(&mut self) -> bool;

    fn team_entered_map(&mut self) -> bool;

    fn leave_team(&mut self);

    fn target(&mut self) -> bool;

    fn nav_com(&mut self) -> bool;

    fn in_air(&mut self) -> bool;

    fn clear_target(&mut self);

    fn clear_destination(&mut self);

    fn find_dock(&mut self) -> Option<u64>;

    fn hello(&mut self, dock: u64) -> bool;

    fn assign_dock(&mut self, dock: u64);

    fn assign_airfield(&mut self);

    fn crash(&mut self);

    fn in_radio_contact(&mut self) -> bool;

    fn queue(&mut self, mission: MissionType);

    fn ready(&mut self) -> bool;
}

fn enter_idle_mode(facts: &IdleFacts, host: &mut impl IdleHost) -> bool {
    use MissionType::{
        AreaGuard, Enter, Guard, ParadropApproach, ParadropOverfly, Patrol, Retreat,
        SpyplaneApproach, SpyplaneOverfly, Unload,
    };
    if facts.suspended {
        if host.restore().known() == Some(Patrol) {
            host.restart_patrol();
        }
        return false;
    }
    if matches!(
        host.current().known(),
        Some(Retreat | ParadropApproach | ParadropOverfly | SpyplaneApproach | SpyplaneOverfly)
    ) && !facts.airstrike
    {
        return false;
    }
    if matches!(
        host.queued().known(),
        Some(ParadropApproach | SpyplaneApproach)
    ) {
        host.commence();
        return false;
    }
    let answer = host.foot_enter_idle();

    let pick = if !facts.human && !host.team() && facts.armed {
        AreaGuard
    } else {
        Guard
    };
    let mission = if facts.landed {
        if !facts.mission_only {
            host.clear_destination();
            host.clear_target();
            pick
        } else if facts.passengers {
            if host.team() { Guard } else { Unload }
        } else if host.team() {
            pick
        } else {
            host.clear_target();
            host.clear_destination();
            Retreat
        }
    } else {
        match airborne_arm(facts, pick, host) {
            Some(mission) => mission,
            None => return false,
        }
    };
    let mut mission = mission;
    if facts.ammo == 0 && facts.armed && !host.in_radio_contact() {
        match host.find_dock() {
            Some(dock) => {
                host.assign_dock(dock);
                host.clear_target();
                mission = Enter;
            }
            None if facts.airport_bound => {
                host.crash();
                return false;
            }
            None => {}
        }
    }
    if host.in_radio_contact() {
        mission = Enter;
    }
    host.queue(mission);
    if host.ready() {
        host.commence();
    }
    answer
}

fn airborne_arm(
    facts: &IdleFacts,
    pick: MissionType,
    host: &mut impl IdleHost,
) -> Option<MissionType> {
    use MissionType::{Attack, Enter, Guard, Hunt, Move, Retreat, Unload};
    if facts.passengers {
        if facts.mission_only {
            if host.team() {
                return Some(Guard);
            }
            host.assign_airfield();
            return Some(Unload);
        }
        host.assign_airfield();
        return Some(Move);
    }
    if (facts.mission_only && facts.human || !facts.human && facts.type_ammo == 0)
        && host.team()
        && host.team_entered_map()
    {
        host.leave_team();
    }
    if !facts.weapon {
        if host.team() {
            return None;
        }
        host.assign_airfield();
        return Some(Move);
    }
    if facts.mission_only {
        if facts.ammo == 0 {
            if host.team() {
                host.leave_team();
            }
            host.clear_target();
            host.clear_destination();
            return Some(Retreat);
        }
        return Some(if host.team() { pick } else { Hunt });
    }

    let (current, queued) = (host.current(), host.queued());
    let mission = if current == MissionId::NONE {
        queued
    } else {
        current
    };
    let attack = MissionId::from_known(Attack);
    if facts.ammo != 0 && host.target() && mission == attack || queued == attack {
        return Some(Attack);
    }
    if !host.in_air()
        || host.nav_com() && host.current() == MissionId::from_known(Enter)
        || !facts.docks
        || !facts.in_playfield && host.team()
    {
        return Some(pick);
    }
    let dock = host.find_dock();
    host.clear_destination();
    if let Some(dock) = dock
        && host.hello(dock)
    {
        host.assign_dock(dock);
        return Some(Enter);
    }
    if facts.airport_bound {
        host.crash();
        return None;
    }
    host.assign_airfield();
    Some(Move)
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {

    static RECORDED_CALLS: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn record_idle_calls_for_test<R>(run: impl FnOnce() -> R) -> (R, u32) {
    RECORDED_CALLS.with(|calls| calls.set(Some(0)));
    let result = run();
    let calls = RECORDED_CALLS.with(|calls| calls.take()).unwrap_or(0);
    (result, calls)
}

pub(crate) fn enter_idle_mode_for(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    enter_idle_mode_with(sim, id, rules, frame_effects, true)
}

pub(crate) fn enter_idle_mode_after_attack(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
) {
    enter_idle_mode_with(sim, id, rules, frame_effects, false);
}

fn enter_idle_mode_with(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
    planning_arrival: bool,
) -> bool {
    #[cfg(any(test, feature = "test-support"))]
    if RECORDED_CALLS
        .with(|calls| calls.get().map(|n| calls.set(Some(n + 1))))
        .is_some()
    {
        return false;
    }
    let Some(entity) = sim.substrate.entities.get(id) else {
        return false;
    };
    let Some(object) = entity_object_type(&sim.interner, entity, rules) else {
        return false;
    };
    let landing = super::landing_base::landing_base(
        entity,
        &sim.substrate.entities,
        Some((rules, &sim.interner)),
    );
    let landed = entity_display_layer(
        &sim.substrate.entities,
        &sim.interner,
        sim.resolved_terrain.as_ref(),
        id,
        rules,
    ) == Some(DisplayLayer::GROUND)
        || crate::sim::movement::air_movement::current_fly_height(
            entity,
            sim.resolved_terrain.as_ref(),
        ) <= landing
        || object.missile_spawn;
    let facts = IdleFacts {
        suspended: entity.mission.suspended() != MissionId::NONE,
        airstrike: entity.airstrike_link().is_some(),
        mission_only: entity.is_mission_only(),
        passengers: entity
            .passenger_role()
            .cargo()
            .is_some_and(|cargo| cargo.count() != 0),
        human: owner_is_human(&sim.session, &sim.houses, entity.owner()),
        armed: crate::sim::combat::combat_weapon::is_armed(
            entity,
            object,
            &sim.substrate.entities,
            rules,
            &sim.interner,
        ),
        weapon: crate::sim::combat::combat_weapon::primary_for_tier(
            object,
            entity.veterancy.rank(),
        )
        .is_some(),
        ammo: entity.ammo().map_or(-1, |ammo| ammo.current()),
        type_ammo: object.ammo,
        docks: !object.dock.is_empty(),
        airport_bound: object.airport_bound,
        in_playfield: entity.in_playfield(),
        landed,
    };
    enter_idle_mode(
        &facts,
        &mut WorldIdle {
            sim,
            id,
            rules,
            frame_effects: frame_effects.reborrow(),
            planning_arrival,
        },
    )
}

struct WorldIdle<'a> {
    sim: &'a mut Simulation,
    id: u64,
    rules: &'a RuleSet,
    frame_effects: FrameEffects<'a>,

    planning_arrival: bool,
}

impl WorldIdle<'_> {
    fn entity(&self) -> &crate::sim::game_entity::GameEntity {
        self.sim
            .substrate
            .entities
            .get(self.id)
            .expect("idle-mode aircraft")
    }

    fn assign_destination(&mut self, destination: Option<NavTargetRef>) {
        self.sim.assign_aircraft_destination(
            self.id,
            destination,
            self.rules,
            &mut self.frame_effects,
        );
    }
}

impl IdleHost for WorldIdle<'_> {
    fn current(&mut self) -> MissionId {
        self.entity().mission.current()
    }

    fn queued(&mut self) -> MissionId {
        self.entity().mission.queued()
    }

    fn restore(&mut self) -> MissionId {

        if let Err(error) =
            self.sim
                .mission_restore_represented(self.id, self.rules, &mut self.frame_effects)
        {
            log::error!(
                "idle entry: aircraft {} kept its override: {error}",
                self.id
            );
        }
        self.entity().mission.current()
    }

    fn restart_patrol(&mut self) {
        super::restart_patrol(self.sim.substrate.entities.get_mut(self.id).unwrap());
    }

    fn commence(&mut self) {
        let now = self.sim.session.binary_frame();
        self.sim
            .substrate
            .mission_commence_exact(self.id, now)
            .expect("idle-mode aircraft");
    }

    fn foot_enter_idle(&mut self) -> bool {
        self.sim.foot_enter_idle_base_with(
            self.id,
            self.rules,
            Some(self.rules.overlay_registry()),
            &mut self.frame_effects,
            self.planning_arrival,
        )
    }

    fn team(&mut self) -> bool {
        self.sim.team_script_vm.team_of(self.id).is_some()
    }

    fn team_entered_map(&mut self) -> bool {
        let team = self
            .sim
            .team_script_vm
            .team_of(self.id)
            .expect("asked of a team member");
        team_has_entered_map(&self.sim.substrate.entities, &self.sim.team_script_vm, team)
    }

    fn leave_team(&mut self) {
        leave_team(
            self.sim.object_placement_scope_depth(),
            &mut self.sim.substrate.entities,
            &mut self.sim.substrate.call_follow_ups,
            &self.sim.session,
            &mut self.sim.team_script_vm,
            &self.sim.houses,
            &mut self.sim.trigger_runtime,
            self.id,
            false,
        );
        self.sim
            .apply_call_follow_ups(self.rules, &mut self.frame_effects);
    }

    fn target(&mut self) -> bool {
        crate::sim::combat::target_present(
            self.entity().attack_target.target(),
            &self.sim.substrate.entities,
            &self.sim.terrain_objects,
        )
    }

    fn nav_com(&mut self) -> bool {
        self.entity().navigation.nav_com().is_some()
    }

    fn in_air(&mut self) -> bool {
        crate::sim::movement::air_movement::is_high_flying(
            self.entity(),
            self.sim.resolved_terrain.as_ref(),
            Some((self.rules, &self.sim.interner)),
        )
    }

    fn clear_target(&mut self) {
        self.sim
            .assign_target_represented(self.id, None, self.rules, &mut FrameEffects::default())
            .expect("idle-mode aircraft");
    }

    fn clear_destination(&mut self) {
        self.assign_destination(None);
    }

    fn find_dock(&mut self) -> Option<u64> {
        aircraft_find_docking_bay(
            self.sim.playfield_bounds(),
            self.sim.playfield_size_height(),
            &mut self.sim.substrate,
            &self.sim.interner,
            &self.sim.production,
            &self.sim.terrain_objects,
            &self.sim.session,
            &self.sim.house_alliances,
            &mut self.sim.lifecycle_test_events,
            &self.sim.houses,
            self.sim.zone_grid.as_ref(),
            self.sim.resolved_terrain.as_ref(),
            &self.sim.ares_tunnels,
            self.id,
            self.rules,
        )
    }

    fn hello(&mut self, dock: u64) -> bool {
        crate::sim::radio::transmit_object_message(
            &mut self.sim.substrate,
            &self.sim.interner,
            &self.sim.house_alliances,
            &self.sim.houses,
            &self.sim.ares_tunnels,
            &self.sim.terrain_objects,
            self.sim.resolved_terrain.as_ref(),
            self.sim.session.binary_frame(),
            &mut self.sim.lifecycle_test_events,
            self.id,
            dock,
            RadioMessage::Hello,
            RadioPayload::default(),
            self.rules,
        ) == RadioResponse::Roger
    }

    fn assign_dock(&mut self, dock: u64) {
        self.assign_destination(Some(NavTargetRef::object(dock)));
    }

    fn assign_airfield(&mut self) {
        let airfield = aircraft_nearest_friendly_airfield_cell(
            self.sim.playfield_bounds(),
            self.sim.playfield_size_height(),
            &self.sim.substrate.occupancy,
            &self.sim.substrate.raw_cell_occupation,
            &self.sim.substrate.entities,
            &self.sim.interner,
            &self.sim.terrain_objects,
            &self.sim.houses,
            self.sim.zone_grid.as_ref(),
            self.sim.path_grid.as_deref(),
            self.sim.resolved_terrain.as_ref(),
            self.sim.overlay_grid.as_ref(),
            self.sim.session.binary_frame(),
            self.id,
            self.rules,
        );
        self.assign_destination(Some(airfield));
    }

    fn crash(&mut self) {
        self.sim
            .foot_crash(self.id, None, self.rules, &mut self.frame_effects);
    }

    fn in_radio_contact(&mut self) -> bool {
        !self.entity().seldom.radio_contacts.is_empty()
    }

    fn queue(&mut self, mission: MissionType) {
        crate::sim::mission::authority::queue_mission(
            &mut self.sim.substrate.entities,
            self.id,
            mission,
        );
    }

    fn ready(&mut self) -> bool {
        mission_ready_to_commence(
            &self.sim.substrate.occupancy,
            &self.sim.substrate.entities,
            &self.sim.interner,
            &self.sim.houses,
            self.sim.resolved_terrain.as_ref(),
            self.sim.session.binary_frame(),
            self.id,
            self.rules,
        )
    }
}
