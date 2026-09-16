mod buildings;
mod targeting;

use std::collections::{BTreeMap, HashSet};

use buildings::{
    FactoryGuard, SupportGuard, SupportMode, factory_guard_for, find_nearest_compatible_factory,
    find_support_strike_cell, guard_factory_alive, guard_support_building_alive,
    support_guards_for,
};
use targeting::{
    ActorRef, EnemySearch, TargetScanCtx, enemy_valid_in_radius, expected_salvo_and_effectiveness,
    find_friendly_dock, find_guard_enemy, guard_kind_for, guard_unit_alive,
    guard_unit_orderable_now, has_any_in_range_enemy, overkill_caps, record_assigned_damage,
    unit_weapon_profile,
};

use crate::app::input::commands::{
    ordinary_cell_move_goal_with, preferred_local_owner_name, try_schedule_command,
};
use crate::app::input::dispatch::selected_stable_ids_in_order;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::state::MatchState;
use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::components::DriveCoord;
use crate::sim::intern::InternedId;
use crate::sim::mission::MissionType;
use crate::sim::movement::{air_movement, motion_query};
use crate::sim::world::{ControlProjection, Simulation};
use crate::util::lepton::LEPTONS_PER_CELL_I32;

type Cell = (u16, u16);

const CHECK_INTERVAL: u64 = 4;

const GUARD_RADIUS_CELLS: i64 = 8;

const GROUND_HOLD_RADIUS_CELLS: i64 = 4;

const GROUND_LEASH_RADIUS_CELLS: i64 = GUARD_RADIUS_CELLS + 2;

const RANGED_STANDOFF_THRESHOLD_CELLS: i64 = 6;

const AIR_ORBIT_RADIUS_CELLS: i32 = 5;

const AIR_WAYPOINT_ADVANCE_CELLS: i64 = 3;

const AIR_LEASH_RADIUS_CELLS: i64 = GUARD_RADIUS_CELLS + 4;

const FACTORY_EXIT_RADIUS_CELLS: i64 = 10;

const ORDER_GRACE_TICKS: u64 = 20;

const TARGET_LOCK_TICKS: u64 = 45;

const RESEND_TICKS: u64 = 45;

const SUPPORT_LAUNCH_COOLDOWN_TICKS: u64 = 60;

const SUPPORT_DROP_ENROLL_TICKS: u64 = 450;

const SUPPORT_FRIENDLY_SAFE_RADIUS_CELLS: i64 = 4;

const OVERKILL_SOFT_CAP_PCT: i64 = 180;

const AIR_OVERKILL_SOFT_CAP_PCT: i64 = 150;

const AIR_OVERKILL_HARD_CAP_PCT: i64 = 200;

const MAX_ASSIGNMENTS: usize = 256;
const MAX_FACTORIES: usize = 64;
const MAX_SUPPORTS: usize = 64;
const MAX_ORDERS_PER_CHECK: usize = 64;

const AIR_ORBIT_OFFSETS: [(i32, i32); 6] = [
    (AIR_ORBIT_RADIUS_CELLS, 0),
    (3, 4),
    (-3, 4),
    (-AIR_ORBIT_RADIUS_CELLS, 0),
    (-3, -4),
    (3, -4),
];

fn cell_dist_sq(a: Cell, b: Cell) -> i64 {
    let dx = i64::from(a.0) - i64::from(b.0);
    let dy = i64::from(a.1) - i64::from(b.1);
    dx * dx + dy * dy
}

fn within(a: Cell, b: Cell, cells: i64) -> bool {
    cell_dist_sq(a, b) <= cells * cells
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GuardKind {
    Ground,
    Air,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GroundPhase {
    MovingToZone,
    Guarding,
    Engaging { target: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AirPhase {
    Patrolling,
    Engaging { target: u64 },
    Rearming,
}

#[derive(Debug, Clone, Copy)]
struct GroundFacts {
    cell: Cell,
    mission: Option<MissionType>,
    has_nav_com: bool,
    current_target: Option<u64>,
    is_moving: bool,
    can_attack_move: bool,

    hold_radius: i64,

    far_from_zone: bool,

    target_in_leash: Option<u64>,

    nearest_enemy: Option<u64>,
}

#[derive(Debug, Clone, Copy)]
struct AirFacts {
    cell: Cell,
    mission: Option<MissionType>,
    height: i32,
    is_moving: bool,

    finite_ammo: bool,
    ammo_current: i32,
    ammo_max: i32,
    in_radio_contact: bool,

    target_in_leash: Option<u64>,

    nearest_enemy: Option<u64>,

    preferred_dock: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GuardAction {
    None,
    Move(Cell),
    AttackMove(Cell),
    AreaGuard(Cell),
    Attack(u64),
    EnterDock(u64),
    IdleGuard,
}

#[derive(Debug, Clone)]
struct GroundGuard {
    entity_id: u64,
    center: Cell,
    post: Cell,
    phase: GroundPhase,
    ordered_at: u64,
    initial_dispatched: bool,
}

impl GroundGuard {
    fn new(entity_id: u64, center: Cell, post: Cell, now: u64) -> Self {
        Self {
            entity_id,
            center,
            post,
            phase: GroundPhase::MovingToZone,
            ordered_at: now,
            initial_dispatched: false,
        }
    }

    fn step(&mut self, facts: &GroundFacts, now: u64) -> GuardAction {
        let waited = now.saturating_sub(self.ordered_at);
        let in_grace = self.initial_dispatched && waited < ORDER_GRACE_TICKS;

        if facts.far_from_zone && facts.can_attack_move {
            let active_attack_move =
                matches!(
                    facts.mission,
                    Some(MissionType::AttackMove | MissionType::Attack | MissionType::Move)
                ) && (facts.is_moving || facts.has_nav_com || facts.current_target.is_some());
            let needs_order = !self.initial_dispatched
                || self.phase != GroundPhase::MovingToZone
                || (!in_grace && !active_attack_move)
                || (waited >= RESEND_TICKS && !facts.is_moving && facts.current_target.is_none());
            if needs_order {
                self.phase = GroundPhase::MovingToZone;
                self.ordered_at = now;
                self.initial_dispatched = true;
                return GuardAction::AttackMove(self.post);
            }
            return GuardAction::None;
        }

        if let GroundPhase::Engaging { target } = self.phase
            && facts.target_in_leash == Some(target)
        {
            let still_engaging = facts.mission == Some(MissionType::Attack)
                || facts.current_target == Some(target)
                || in_grace;
            if still_engaging {
                return GuardAction::None;
            }
            self.ordered_at = now;
            self.initial_dispatched = true;
            return GuardAction::Attack(target);
        }

        if let Some(enemy) = facts.nearest_enemy {
            if self.phase == (GroundPhase::Engaging { target: enemy })
                && (facts.mission == Some(MissionType::Attack)
                    || facts.current_target == Some(enemy)
                    || in_grace)
            {
                return GuardAction::None;
            }
            self.phase = GroundPhase::Engaging { target: enemy };
            self.ordered_at = now;
            self.initial_dispatched = true;
            return GuardAction::Attack(enemy);
        }

        let hold_radius = facts.hold_radius.max(GROUND_HOLD_RADIUS_CELLS);
        if !within(facts.cell, self.post, hold_radius) {
            let needs_move = !self.initial_dispatched
                || self.phase != GroundPhase::MovingToZone
                || (!in_grace && !facts.is_moving && !facts.has_nav_com)
                || (waited >= RESEND_TICKS
                    && !facts.is_moving
                    && !matches!(
                        facts.mission,
                        Some(MissionType::Move | MissionType::AttackMove)
                    ));
            if needs_move {
                self.phase = GroundPhase::MovingToZone;
                self.ordered_at = now;
                self.initial_dispatched = true;
                return if facts.can_attack_move {
                    GuardAction::AttackMove(self.post)
                } else {
                    GuardAction::Move(self.post)
                };
            }
            return GuardAction::None;
        }

        let needs_area_guard = !self.initial_dispatched
            || self.phase != GroundPhase::Guarding
            || (!in_grace
                && facts.mission != Some(MissionType::AreaGuard)
                && !facts.is_moving
                && !facts.has_nav_com);
        if needs_area_guard {
            self.phase = GroundPhase::Guarding;
            self.ordered_at = now;
            self.initial_dispatched = true;
            return GuardAction::AreaGuard(self.post);
        }

        GuardAction::None
    }
}

#[derive(Debug, Clone)]
struct AirGuard {
    entity_id: u64,
    center: Cell,
    orbit: [Cell; 6],
    waypoint_idx: usize,
    phase: AirPhase,
    ordered_at: u64,
    ordered_waypoint: Option<Cell>,
}

impl AirGuard {
    fn new(
        entity_id: u64,
        center: Cell,
        orbit: [Cell; 6],
        start_phase: AirPhase,
        now: u64,
    ) -> Self {
        Self {
            entity_id,
            center,
            orbit,
            waypoint_idx: (entity_id as usize) % orbit.len(),
            phase: start_phase,
            ordered_at: now,
            ordered_waypoint: None,
        }
    }

    fn step(&mut self, facts: &AirFacts, now: u64) -> GuardAction {
        let waited = now.saturating_sub(self.ordered_at);
        let in_grace = self.ordered_waypoint.is_some() && waited < ORDER_GRACE_TICKS;

        if facts.finite_ammo && facts.ammo_current <= 0 {
            let entering_rearm = self.phase != AirPhase::Rearming;
            self.phase = AirPhase::Rearming;
            self.ordered_waypoint = None;

            if facts.mission == Some(MissionType::Enter)
                || (facts.height == 0 && facts.in_radio_contact)
                || facts.mission == Some(MissionType::Attack)
            {
                return GuardAction::None;
            }

            if entering_rearm || waited >= RESEND_TICKS || (!in_grace && !facts.is_moving) {
                self.ordered_at = now;
                return match facts.preferred_dock {
                    Some(dock) => GuardAction::EnterDock(dock),
                    None => GuardAction::IdleGuard,
                };
            }
            return GuardAction::None;
        }

        if self.phase == AirPhase::Rearming {
            if facts.finite_ammo && facts.ammo_current < facts.ammo_max {
                if facts.mission == Some(MissionType::Enter)
                    || (facts.height == 0 && facts.in_radio_contact)
                {
                    return GuardAction::None;
                }
                if waited >= RESEND_TICKS {
                    self.ordered_at = now;
                    return match facts.preferred_dock {
                        Some(dock) => GuardAction::EnterDock(dock),
                        None => GuardAction::IdleGuard,
                    };
                }
                return GuardAction::None;
            }

            self.phase = AirPhase::Patrolling;
            self.ordered_waypoint = None;
        }

        if let AirPhase::Engaging { target } = self.phase
            && facts.target_in_leash == Some(target)
        {
            let still_attacking =
                facts.mission == Some(MissionType::Attack) || waited < ORDER_GRACE_TICKS;
            if still_attacking {
                return GuardAction::None;
            }

            self.ordered_at = now;
            self.ordered_waypoint = None;
            return GuardAction::Attack(target);
        }

        if let Some(enemy) = facts.nearest_enemy {
            if self.phase == (AirPhase::Engaging { target: enemy })
                && (facts.mission == Some(MissionType::Attack) || waited < ORDER_GRACE_TICKS)
            {
                return GuardAction::None;
            }
            self.phase = AirPhase::Engaging { target: enemy };
            self.ordered_at = now;
            self.ordered_waypoint = None;
            return GuardAction::Attack(enemy);
        }

        self.phase = AirPhase::Patrolling;
        let current_wp = self.orbit[self.waypoint_idx];

        if within(facts.cell, current_wp, AIR_WAYPOINT_ADVANCE_CELLS) {
            self.waypoint_idx = (self.waypoint_idx + 1) % self.orbit.len();
            let next_wp = self.orbit[self.waypoint_idx];
            self.ordered_waypoint = Some(next_wp);
            self.ordered_at = now;
            return GuardAction::Move(next_wp);
        }

        let needs_move = self.ordered_waypoint != Some(current_wp)
            || (waited >= ORDER_GRACE_TICKS
                && (facts.mission != Some(MissionType::Move) || !facts.is_moving))
            || (waited >= RESEND_TICKS && !facts.is_moving);
        if needs_move {
            self.ordered_waypoint = Some(current_wp);
            self.ordered_at = now;
            return GuardAction::Move(current_wp);
        }

        GuardAction::None
    }
}

#[derive(Debug, Clone)]
enum GuardAssignment {
    Ground(GroundGuard),
    Air(AirGuard),
}

impl GuardAssignment {
    fn entity_id(&self) -> u64 {
        match self {
            Self::Ground(g) => g.entity_id,
            Self::Air(a) => a.entity_id,
        }
    }

    fn center(&self) -> Cell {
        match self {
            Self::Ground(g) => g.center,
            Self::Air(a) => a.center,
        }
    }

    fn kind(&self) -> GuardKind {
        match self {
            Self::Ground(_) => GuardKind::Ground,
            Self::Air(_) => GuardKind::Air,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArmedMode {

    Guard,

    Support,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GuardRingKind {
    Ground,
    Air,
    Support,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GuardCandidate {
    entity_id: u64,
    unit_kind: Option<GuardKind>,
    factory_kind: Option<GuardKind>,
    is_support: bool,
}

impl GuardCandidate {
    fn matches(self, mode: ArmedMode) -> bool {
        match mode {
            ArmedMode::Guard => self.unit_kind.is_some() || self.factory_kind.is_some(),
            ArmedMode::Support => self.is_support,
        }
    }

    fn ring_kind(self, mode: ArmedMode) -> GuardRingKind {
        match mode {
            ArmedMode::Support => GuardRingKind::Support,
            ArmedMode::Guard => match self.unit_kind.or(self.factory_kind) {
                Some(GuardKind::Air) => GuardRingKind::Air,
                _ => GuardRingKind::Ground,
            },
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct GuardZoneState {

    armed: Option<ArmedMode>,
    assignments: Vec<GuardAssignment>,
    factories: Vec<FactoryGuard>,
    supports: Vec<SupportGuard>,

    seen_owned_units: HashSet<u64>,
    seen_initialized: bool,

    candidates_seen: std::cell::RefCell<Vec<GuardCandidate>>,
    preview_seen: std::cell::RefCell<Option<(Cell, GuardRingKind, bool)>>,
}

impl GuardZoneState {
    pub(crate) fn armed(&self) -> bool {
        self.armed.is_some()
    }

    pub(crate) fn disarm(&mut self) -> bool {
        self.armed.take().is_some()
    }

    pub(crate) fn end_for(&mut self, entities: &[u64]) {
        if entities.is_empty() {
            return;
        }
        self.assignments
            .retain(|assignment| !entities.contains(&assignment.entity_id()));
        self.factories
            .retain(|factory| !entities.contains(&factory.building_id));
        self.supports
            .retain(|support| !entities.contains(&support.building_id));
        self.reset_seen_if_unused();
    }

    fn end_factories_for(&mut self, buildings: &[u64]) {
        if buildings.is_empty() {
            return;
        }
        self.factories
            .retain(|factory| !buildings.contains(&factory.building_id));
        self.reset_seen_if_unused();
    }

    fn reset_seen_if_unused(&mut self) {
        if self.factories.is_empty() && self.supports.is_empty() {
            self.seen_owned_units.clear();
            self.seen_initialized = false;
        }
    }

    fn add(&mut self, assignment: GuardAssignment) {
        self.end_for(&[assignment.entity_id()]);
        if self.assignments.len() < MAX_ASSIGNMENTS {
            self.assignments.push(assignment);
        }
    }

    fn add_factory(
        &mut self,
        factory: FactoryGuard,
        sim: &Simulation,
        control: &ControlProjection<'_>,
        rules: &RuleSet,
        owner: InternedId,
    ) {
        self.factories
            .retain(|existing| existing.building_id != factory.building_id);
        if self.factories.len() < MAX_FACTORIES {
            if !self.seen_initialized {
                self.snapshot_owned_units(sim, control, rules, owner);
            }
            self.factories.push(factory);
        }
    }

    fn add_support(
        &mut self,
        support: SupportGuard,
        sim: &Simulation,
        control: &ControlProjection<'_>,
        rules: &RuleSet,
        owner: InternedId,
    ) {
        self.supports.retain(|existing| {
            let same_sw = existing.sw_name.eq_ignore_ascii_case(&support.sw_name);
            if !same_sw {
                return true;
            }
            if support.per_building && existing.per_building {
                existing.building_id != support.building_id
            } else {
                false
            }
        });
        if self.supports.len() < MAX_SUPPORTS {
            if !self.seen_initialized {
                self.snapshot_owned_units(sim, control, rules, owner);
            }
            self.supports.push(support);
        }
    }

    fn snapshot_owned_units(
        &mut self,
        sim: &Simulation,
        control: &ControlProjection<'_>,
        rules: &RuleSet,
        owner: InternedId,
    ) {
        self.seen_owned_units.clear();
        for category in [
            EntityCategory::Infantry,
            EntityCategory::Unit,
            EntityCategory::Aircraft,
        ] {
            for &id in sim.entities().owned_ids(owner, category) {
                if guard_unit_alive(sim, control, rules, id, owner).is_some() {
                    self.seen_owned_units.insert(id);
                }
            }
        }
        self.seen_initialized = true;
    }

    #[cfg(test)]
    fn assignment_count(&self) -> usize {
        self.assignments.len()
    }

    #[cfg(test)]
    fn factory_count(&self) -> usize {
        self.factories.len()
    }

    #[cfg(test)]
    fn support_count(&self) -> usize {
        self.supports.len()
    }

    #[cfg(test)]
    fn support_centers(&self) -> Vec<(u64, Cell)> {
        self.supports
            .iter()
            .map(|s| (s.building_id, s.center))
            .collect()
    }

    fn enroll_new_units(
        &mut self,
        sim: &Simulation,
        control: &ControlProjection<'_>,
        rules: &RuleSet,
        owner: InternedId,
        now: u64,
    ) {
        self.factories.retain(|factory| {
            guard_factory_alive(sim, control, rules, factory.building_id, owner).is_some()
        });
        self.supports.retain(|support| {
            guard_support_building_alive(sim, control, rules, support.building_id, owner).is_some()
        });
        if self.factories.is_empty() && self.supports.is_empty() {
            self.reset_seen_if_unused();
            return;
        }
        if !self.seen_initialized {
            self.snapshot_owned_units(sim, control, rules, owner);
            return;
        }

        self.seen_owned_units
            .retain(|&id| sim.entities().get(id).is_some_and(|e| e.is_alive()));

        let mut newly_enrolled: Vec<GuardAssignment> = Vec::new();
        for category in [
            EntityCategory::Infantry,
            EntityCategory::Unit,
            EntityCategory::Aircraft,
        ] {
            for &id in sim.entities().owned_ids(owner, category) {
            if self.seen_owned_units.contains(&id) {
                continue;
            }
            let Some((entity, _)) = guard_unit_alive(sim, control, rules, id, owner) else {
                continue;
            };
            self.seen_owned_units.insert(id);
            if self.assignments.iter().any(|a| a.entity_id() == id) {
                continue;
            }

            let target_center = if !self.factories.is_empty()
                && let Some(producer_id) =
                    find_nearest_compatible_factory(sim, control, rules, owner, id, entity)
                && let Some(factory) = self
                    .factories
                    .iter()
                    .find(|factory| factory.building_id == producer_id)
            {
                Some(factory.center)
            } else {

                let unit_cell = (entity.position.rx(), entity.position.ry());
                self.supports
                    .iter()
                    .filter(|s| s.enroll_until.is_some_and(|until| now <= until))
                    .filter(|s| within(unit_cell, s.center, GUARD_RADIUS_CELLS + 4))
                    .min_by_key(|s| (cell_dist_sq(unit_cell, s.center), s.building_id))
                    .map(|s| s.center)
            };

            if let Some(center) = target_center
                && let Some(assignment) =
                    assignment_for(sim, control, rules, owner, id, center, now)
            {
                newly_enrolled.push(assignment);
            }
            }
        }

        for assignment in newly_enrolled {
            if self.assignments.len() < MAX_ASSIGNMENTS {
                self.assignments.push(assignment);
            }
        }
    }

    fn step_supports(&mut self, ctx: TargetScanCtx<'_>, now: u64, orders: &mut Vec<Command>) {
        if self.supports.is_empty() {
            return;
        }
        let Some(house_sws) = ctx.sim.super_weapons().get(&ctx.owner) else {
            return;
        };
        let mut fired_sw_types: Vec<InternedId> = Vec::new();
        for support in &mut self.supports {
            if orders.len() >= MAX_ORDERS_PER_CHECK {
                break;
            }
            if support
                .last_fired_at
                .is_some_and(|last| now.saturating_sub(last) < SUPPORT_LAUNCH_COOLDOWN_TICKS)
            {
                continue;
            }
            if guard_support_building_alive(
                ctx.sim,
                ctx.control,
                ctx.rules,
                support.building_id,
                ctx.owner,
            )
            .is_none()
            {
                continue;
            }
            let Some((&sw_type_id, sw_inst)) = house_sws.iter().find(|(id, _)| {
                ctx.sim
                    .interner()
                    .resolve(**id)
                    .eq_ignore_ascii_case(&support.sw_name)
            }) else {
                continue;
            };
            if fired_sw_types.contains(&sw_type_id)
                || !sw_inst.is_active()
                || !sw_inst.is_ready()
                || sw_inst.is_suspended()
            {
                continue;
            }

            if support.per_building
                && let Some(ready_owner) = sw_inst.charge_owner()
                && ready_owner != support.building_id
            {
                continue;
            }
            let target_cell = match support.mode {
                SupportMode::Reinforcement => {
                    support.enroll_until = Some(now + SUPPORT_DROP_ENROLL_TICKS);
                    Some(support.center)
                }
                SupportMode::Recon => Some(support.center),
                SupportMode::OffensiveStrike => {
                    find_support_strike_cell(ctx, support.center, support.sw_kind)
                }
            };
            if let Some((target_rx, target_ry)) = target_cell {
                support.last_fired_at = Some(now);
                fired_sw_types.push(sw_type_id);
                orders.push(Command::LaunchSuperWeapon {
                    sw_type_id,
                    target_rx,
                    target_ry,
                });
            }
        }
    }

    fn check(
        &mut self,
        sim: &Simulation,
        rules: &RuleSet,
        owner: InternedId,
        now: u64,
    ) -> Vec<Command> {
        let control = sim.control_projection();
        let viewer = sim.session().current_house().unwrap_or(owner);
        let ctx = TargetScanCtx {
            sim,
            control: &control,
            rules,
            owner,
            viewer,
        };

        self.enroll_new_units(sim, &control, rules, owner, now);

        self.assignments.retain(|assignment| {
            guard_unit_alive(sim, &control, rules, assignment.entity_id(), owner).is_some()
        });

        let mut assigned_damage: BTreeMap<u64, i64> = BTreeMap::new();
        let mut kept_targets: Vec<Option<u64>> = vec![None; self.assignments.len()];

        for (index, assignment) in self.assignments.iter().enumerate() {
            let id = assignment.entity_id();
            let Some((entity, object)) = guard_unit_alive(sim, &control, rules, id, owner) else {
                continue;
            };
            let actor = ActorRef { id, entity, object };
            let orderable = guard_unit_orderable_now(sim, &control, rules, id, entity);

            let (current_target, center, leash, is_air_finite_ammo, engaged_for) = match assignment
            {
                GuardAssignment::Ground(guard) => {
                    let GroundPhase::Engaging { target } = guard.phase else {
                        continue;
                    };
                    let profile = unit_weapon_profile(sim, rules, entity, object);
                    let actor_cell = (entity.position.rx(), entity.position.ry());

                    if !within(
                        actor_cell,
                        guard.center,
                        GUARD_RADIUS_CELLS + profile.range_cells,
                    ) && sim.techno_can_attack_move(id, rules)
                    {
                        continue;
                    }
                    (
                        target,
                        guard.center,
                        profile.leash_radius(),
                        false,
                        now.saturating_sub(guard.ordered_at),
                    )
                }
                GuardAssignment::Air(guard) => {
                    let AirPhase::Engaging { target } = guard.phase else {
                        continue;
                    };
                    let finite_ammo = object.ammo > 0;
                    let ammo_current = entity.ammo().map_or(object.ammo, |ammo| ammo.current());
                    if finite_ammo && ammo_current <= 0 {
                        continue;
                    }
                    (
                        target,
                        guard.center,
                        AIR_LEASH_RADIUS_CELLS,
                        finite_ammo,
                        now.saturating_sub(guard.ordered_at),
                    )
                }
            };

            if !enemy_valid_in_radius(ctx, actor, current_target, center, leash) {
                continue;
            }

            let Some(target_entity) = sim.entities().get(current_target) else {
                continue;
            };
            let Some(target_obj) = sim.interner().object_type(target_entity.type_ref(), rules)
            else {
                continue;
            };

            let (salvo, _) =
                expected_salvo_and_effectiveness(sim, rules, actor, target_entity, target_obj);
            let (_, hard_cap) = overkill_caps(target_entity.health.current(), is_air_finite_ammo);
            let already = assigned_damage.get(&current_target).copied().unwrap_or(0);

            if !orderable {
                *assigned_damage.entry(current_target).or_insert(0) += salvo;
                kept_targets[index] = Some(current_target);
                continue;
            }

            let release_for_air_overkill =
                is_air_finite_ammo && engaged_for >= TARGET_LOCK_TICKS && already >= hard_cap;

            let siege_target_out_of_range = match assignment {
                GuardAssignment::Ground(guard) if engaged_for >= TARGET_LOCK_TICKS => {
                    let profile = unit_weapon_profile(sim, rules, entity, object);
                    if profile.is_ranged_standoff() {
                        let actor_cell = (entity.position.rx(), entity.position.ry());
                        let target_cell =
                            (target_entity.position.rx(), target_entity.position.ry());
                        !within(actor_cell, target_cell, profile.range_cells)
                            && has_any_in_range_enemy(
                                ctx,
                                actor,
                                guard.center,
                                GUARD_RADIUS_CELLS,
                                profile,
                            )
                    } else {
                        false
                    }
                }
                _ => false,
            };

            if !release_for_air_overkill && !siege_target_out_of_range {
                *assigned_damage.entry(current_target).or_insert(0) += salvo;
                kept_targets[index] = Some(current_target);
            }
        }

        let mut orders = Vec::new();
        self.step_supports(ctx, now, &mut orders);

        for (index, assignment) in self.assignments.iter_mut().enumerate() {
            if orders.len() >= MAX_ORDERS_PER_CHECK {
                break;
            }
            let id = assignment.entity_id();
            let Some((entity, object)) = guard_unit_alive(sim, &control, rules, id, owner) else {
                continue;
            };
            if !guard_unit_orderable_now(sim, &control, rules, id, entity) {
                continue;
            }
            let actor = ActorRef { id, entity, object };

            let action = match assignment {
                GuardAssignment::Ground(guard) => {
                    let actor_cell = (entity.position.rx(), entity.position.ry());
                    let profile = unit_weapon_profile(sim, rules, entity, object);
                    let can_attack_move = sim.techno_can_attack_move(id, rules);
                    let far_from_zone = !within(
                        actor_cell,
                        guard.center,
                        GUARD_RADIUS_CELLS + profile.range_cells,
                    );
                    let target_in_leash = kept_targets[index];
                    let nearest_enemy =
                        if target_in_leash.is_some() || (far_from_zone && can_attack_move) {
                            None
                        } else if far_from_zone {

                            find_guard_enemy(
                                ctx,
                                actor,
                                EnemySearch {
                                    center: actor_cell,
                                    radius_cells: profile.range_cells + 2,
                                    guard_kind: GuardKind::Ground,
                                    profile,
                                    finite_ammo_air: false,
                                },
                                &assigned_damage,
                            )
                        } else {
                            find_guard_enemy(
                                ctx,
                                actor,
                                EnemySearch {
                                    center: guard.center,
                                    radius_cells: GUARD_RADIUS_CELLS,
                                    guard_kind: GuardKind::Ground,
                                    profile,
                                    finite_ammo_air: false,
                                },
                                &assigned_damage,
                            )
                        };
                    if let Some(chosen) = nearest_enemy {
                        record_assigned_damage(sim, rules, actor, chosen, &mut assigned_damage);
                    }
                    let facts = GroundFacts {
                        cell: actor_cell,
                        mission: entity.mission.current().known(),
                        has_nav_com: entity.navigation.nav_com().is_some(),
                        current_target: entity.attack_target.target().and_then(
                            |target| match target {
                                TargetKind::Entity(id) => Some(id),
                                TargetKind::Cell(_, _) => None,
                            },
                        ),
                        is_moving: motion_query::is_moving(entity) == Some(true),
                        can_attack_move,
                        hold_radius: profile.hold_radius(),
                        far_from_zone,
                        target_in_leash,
                        nearest_enemy,
                    };
                    guard.step(&facts, now)
                }
                GuardAssignment::Air(guard) => {
                    let finite_ammo = object.ammo > 0;
                    let (ammo_current, ammo_max) = entity
                        .ammo()
                        .map_or((-1, object.ammo), |ammo| (ammo.current(), ammo.max()));
                    let has_ammo = !finite_ammo || ammo_current > 0;
                    let target_in_leash = if has_ammo { kept_targets[index] } else { None };
                    let nearest_enemy = if has_ammo && target_in_leash.is_none() {
                        let profile = unit_weapon_profile(sim, rules, entity, object);
                        find_guard_enemy(
                            ctx,
                            actor,
                            EnemySearch {
                                center: guard.center,
                                radius_cells: GUARD_RADIUS_CELLS,
                                guard_kind: GuardKind::Air,
                                profile,
                                finite_ammo_air: finite_ammo,
                            },
                            &assigned_damage,
                        )
                    } else {
                        None
                    };
                    if let Some(chosen) = nearest_enemy {
                        record_assigned_damage(sim, rules, actor, chosen, &mut assigned_damage);
                    }
                    let preferred_dock = if finite_ammo && ammo_current < ammo_max {
                        find_friendly_dock(sim, rules, actor)
                    } else {
                        None
                    };
                    let facts = AirFacts {
                        cell: (entity.position.rx(), entity.position.ry()),
                        mission: entity.mission.current().known(),
                        height: air_movement::current_fly_height(entity, sim.resolved_terrain()),
                        is_moving: motion_query::is_moving(entity) == Some(true),
                        finite_ammo,
                        ammo_current,
                        ammo_max,
                        in_radio_contact: !entity.seldom.radio_contacts.is_empty(),
                        target_in_leash,
                        nearest_enemy,
                        preferred_dock,
                    };
                    guard.step(&facts, now)
                }
            };
            if let Some(cmd) = action_to_command(id, action) {
                orders.push(cmd);
            }
        }
        orders
    }
}

fn action_to_command(entity_id: u64, action: GuardAction) -> Option<Command> {
    match action {
        GuardAction::None => None,
        GuardAction::Move((target_rx, target_ry)) => Some(Command::Move {
            entity_id,
            target_rx,
            target_ry,
        }),
        GuardAction::AttackMove((rx, ry)) => Some(Command::AttackMove {
            entity_id,
            target: None,
            destination: Some(TargetKind::Cell(rx, ry)),
        }),
        GuardAction::AreaGuard((rx, ry)) => Some(Command::Guard {
            entity_id,
            target: Some(TargetKind::Cell(rx, ry)),
        }),
        GuardAction::Attack(target_id) => Some(Command::Attack {
            attacker_id: entity_id,
            target_id,
        }),
        GuardAction::EnterDock(dock_id) => Some(Command::MegaMission {
            entity_id,
            mission: MissionType::Enter,
            target: None,
            destination: Some(TargetKind::Entity(dock_id)),
        }),
        GuardAction::IdleGuard => Some(Command::Guard {
            entity_id,
            target: None,
        }),
    }
}

fn build_air_orbit(sim: &Simulation, center: Cell) -> [Cell; 6] {
    let clamp_point = |dx: i32, dy: i32| -> Cell {
        let rx = (i32::from(center.0) + dx).clamp(0, i32::from(i16::MAX)) as u16;
        let ry = (i32::from(center.1) + dy).clamp(0, i32::from(i16::MAX)) as u16;
        if sim.playfield_bounds().is_some() {
            sim.clamped_click_cell((rx, ry))
        } else {
            (rx, ry)
        }
    };
    std::array::from_fn(|index| {
        let (dx, dy) = AIR_ORBIT_OFFSETS[index];
        clamp_point(dx, dy)
    })
}

fn assignment_for(
    sim: &Simulation,
    control: &ControlProjection<'_>,
    rules: &RuleSet,
    owner: InternedId,
    entity_id: u64,
    clicked: Cell,
    now: u64,
) -> Option<GuardAssignment> {
    let (entity, object) = guard_unit_alive(sim, control, rules, entity_id, owner)?;
    let center = if sim.playfield_bounds().is_some() {
        sim.clamped_click_cell(clicked)
    } else {
        clicked
    };
    match guard_kind_for(entity) {
        GuardKind::Ground => {
            let post =
                ordinary_cell_move_goal_with(sim, control, rules, owner, entity_id, center, false)
                    .unwrap_or(center);
            Some(GuardAssignment::Ground(GroundGuard::new(
                entity_id, center, post, now,
            )))
        }
        GuardKind::Air => {
            let orbit = build_air_orbit(sim, center);
            let start_phase =
                if object.ammo > 0 && entity.ammo().is_some_and(|ammo| ammo.current() <= 0) {
                    AirPhase::Rearming
                } else {
                    AirPhase::Patrolling
                };
            Some(GuardAssignment::Air(AirGuard::new(
                entity_id,
                center,
                orbit,
                start_phase,
                now,
            )))
        }
    }
}

fn selected_guard_candidates(match_state: &MatchState) -> Vec<GuardCandidate> {
    crate::app::match_runtime::sim_host::home_answer(
        &match_state.sim_runtime,
        &match_state.input.guard_zone.candidates_seen,
        || find_selected_guard_candidates(match_state),
    )
}

fn find_selected_guard_candidates(match_state: &MatchState) -> Vec<GuardCandidate> {
    let Some(runtime) = match_state.sim_runtime.runtime() else {
        return Vec::new();
    };
    let sim = &runtime.simulation;
    let rules = &runtime.resources.rules;
    let Some(owner) =
        preferred_local_owner_name(match_state).and_then(|name| sim.interner().get(&name))
    else {
        return Vec::new();
    };
    let control = sim.control_projection();
    selected_stable_ids_in_order(
        Some(sim),
        Some(rules),
        &match_state.input.selection_order,
        match_state.input.selection_order_pending,
    )
    .into_iter()
    .filter_map(|id| {
        if let Some((entity, _)) = guard_unit_alive(sim, &control, rules, id, owner)
            && guard_unit_orderable_now(sim, &control, rules, id, entity)
        {
            return Some(GuardCandidate {
                entity_id: id,
                unit_kind: Some(guard_kind_for(entity)),
                factory_kind: None,
                is_support: false,
            });
        }
        let factory_kind =
            guard_factory_alive(sim, &control, rules, id, owner).map(|(_, _, kind)| kind);
        let is_support = guard_support_building_alive(sim, &control, rules, id, owner).is_some();
        if factory_kind.is_some() || is_support {
            return Some(GuardCandidate {
                entity_id: id,
                unit_kind: None,
                factory_kind,
                is_support,
            });
        }
        None
    })
    .collect()
}

pub(crate) fn hotkey_pressed(match_state: &mut MatchState) {
    if match_state.input.guard_zone.armed == Some(ArmedMode::Guard) {
        match_state.input.guard_zone.disarm();
        return;
    }
    match_state.input.guard_zone.disarm();
    match_state.input.ferry.disarm();
    let eligible = selected_guard_candidates(match_state)
        .into_iter()
        .any(|c| c.matches(ArmedMode::Guard));
    if eligible {
        match_state.input.guard_zone.armed = Some(ArmedMode::Guard);
    }
}

pub(crate) fn try_support_hotkey_pressed(match_state: &mut MatchState) -> bool {
    if match_state.input.guard_zone.armed == Some(ArmedMode::Support) {
        match_state.input.guard_zone.disarm();
        return true;
    }
    let has_retail_guard_unit = {
        let Some(runtime) = match_state.sim_runtime.runtime() else {
            return false;
        };
        let sim = &runtime.simulation;
        let rules = &runtime.resources.rules;
        selected_stable_ids_in_order(
            Some(sim),
            Some(rules),
            &match_state.input.selection_order,
            match_state.input.selection_order_pending,
        )
        .into_iter()
        .any(|id| sim.area_guard_key_command(id, rules).is_some())
    };
    if has_retail_guard_unit {
        return false;
    }
    let eligible = selected_guard_candidates(match_state)
        .into_iter()
        .any(|c| c.matches(ArmedMode::Support));
    if !eligible {
        return false;
    }
    match_state.input.ferry.disarm();
    match_state.input.guard_zone.armed = Some(ArmedMode::Support);
    true
}

pub(crate) fn zone_click(match_state: &mut MatchState) -> bool {
    let Some(mode) = match_state.input.guard_zone.armed.take() else {
        return false;
    };
    let candidates: Vec<GuardCandidate> = selected_guard_candidates(match_state)
        .into_iter()
        .filter(|c| c.matches(mode))
        .collect();
    if candidates.is_empty() {
        return false;
    }
    let clicked = crate::app::match_runtime::sim_tick::screen_point_to_world_cell(
        match_state,
        match_state.input.cursor_x,
        match_state.input.cursor_y,
    );
    let Some(owner_name) = preferred_local_owner_name(match_state) else {
        return true;
    };
    let (assignments, factories, supports, guard_sound) = {
        let Some(runtime) = match_state.sim_runtime.runtime() else {
            return true;
        };
        let sim = &runtime.simulation;
        let rules = &runtime.resources.rules;
        let Some(owner) = sim.interner().get(&owner_name) else {
            return true;
        };
        let now = sim.session().tick();
        let control = sim.control_projection();
        let mut assignments = Vec::with_capacity(candidates.len());
        let mut factories = Vec::with_capacity(candidates.len());
        let mut supports = Vec::with_capacity(candidates.len());
        for candidate in &candidates {
            match mode {
                ArmedMode::Guard => {
                    if candidate.unit_kind.is_some()
                        && let Some(assignment) = assignment_for(
                            sim,
                            &control,
                            rules,
                            owner,
                            candidate.entity_id,
                            clicked,
                            now,
                        )
                    {
                        assignments.push(assignment);
                    }
                    if candidate.factory_kind.is_some()
                        && let Some(fg) = factory_guard_for(
                            sim,
                            &control,
                            rules,
                            owner,
                            candidate.entity_id,
                            clicked,
                        )
                    {
                        factories.push(fg);
                    }
                }
                ArmedMode::Support => {
                    if candidate.is_support {
                        supports.extend(support_guards_for(
                            sim,
                            &control,
                            rules,
                            owner,
                            candidate.entity_id,
                            clicked,
                        ));
                    }
                }
            }
        }
        let sound = rules.general.guard_sound.as_deref().map(|sound_id| {
            crate::audio::events::GameSoundEvent::UiSound {
                sound_id: rules.sound_name(sound_id),
            }
        });
        (assignments, factories, supports, sound)
    };
    if assignments.is_empty() && factories.is_empty() && supports.is_empty() {
        return true;
    }
    let voice_event = assignments.first().and_then(|first| {
        let first_id = first.entity_id();
        match_state
            .sim_runtime
            .write_sim(crate::app::match_runtime::sim_host::SimWrite::Command)
            .and_then(|runtime| {
                crate::app::match_runtime::sound_dispatch::default_order_voice_event(
                    &mut runtime.simulation,
                    &runtime.resources.rules,
                    first_id,
                    match_state.input.selection_voice_enabled,
                )
            })
    });
    let unit_ids: Vec<u64> = assignments.iter().map(GuardAssignment::entity_id).collect();

    match_state.input.ferry.end_for(&unit_ids);
    for assignment in assignments {
        match_state.input.guard_zone.add(assignment);
    }
    if !factories.is_empty() || !supports.is_empty() {
        let mut guard_zone = std::mem::take(&mut match_state.input.guard_zone);
        if let Some(runtime) = match_state.sim_runtime.runtime()
            && let Some(owner) = runtime.simulation.interner().get(&owner_name)
        {
            let sim = &runtime.simulation;
            let control = sim.control_projection();
            for fg in factories {
                guard_zone.add_factory(fg, sim, &control, &runtime.resources.rules, owner);
            }
            for sg in supports {
                guard_zone.add_support(sg, sim, &control, &runtime.resources.rules, owner);
            }
        }
        match_state.input.guard_zone = guard_zone;
    }
    if let Some(voice) = voice_event {
        match_state.match_audio.sound_events.push(voice);
    } else {
        crate::app::input::dispatch::push_local_eva(
            &mut match_state.match_audio,
            crate::app::match_runtime::eva_producers::EVA_NEW_RALLY_POINT_ESTABLISHED,
        );
    }
    if let Some(sound) = guard_sound {
        match_state.match_audio.sound_events.push(sound);
    }

    dispatch_check(match_state, &owner_name, true);
    true
}

pub(crate) fn stop_selected(input: &mut MatchInputState, selected: &[u64]) {
    input.guard_zone.disarm();
    input.guard_zone.end_for(selected);
}

pub(crate) fn cancel_for_commands(input: &mut MatchInputState, commands: &[CommandEnvelope]) {
    let mut full_cancel = Vec::with_capacity(commands.len());
    let mut factory_only = Vec::with_capacity(commands.len());
    for env in commands {
        match &env.payload {
            Command::Move { entity_id, .. }
            | Command::MoveToObject { entity_id, .. }
            | Command::AttackMove { entity_id, .. }
            | Command::Guard { entity_id, .. }
            | Command::Stop { entity_id }
            | Command::Scatter { entity_id }
            | Command::DeployMcv { entity_id }
            | Command::ToggleInfantryDeploy { entity_id }
            | Command::MegaMission { entity_id, .. }
            | Command::SellBuilding { entity_id } => full_cancel.push(*entity_id),
            Command::Attack { attacker_id, .. }
            | Command::ForceAttackCell { attacker_id, .. }
            | Command::PlantC4 { attacker_id, .. } => full_cancel.push(*attacker_id),
            Command::UnloadPassengers { transport_id } => full_cancel.push(*transport_id),
            Command::CaptureBuilding { engineer_id, .. } => full_cancel.push(*engineer_id),
            Command::SetRally { producer_ids, .. } => {
                factory_only.extend(producer_ids.iter().copied())
            }
            _ => {}
        }
    }
    if !full_cancel.is_empty() || !factory_only.is_empty() {
        input.guard_zone.disarm();
    }
    input.guard_zone.end_for(&full_cancel);
    input.guard_zone.end_factories_for(&factory_only);
}

pub(crate) fn frame_pass(match_state: &mut MatchState) {
    if match_state.input.guard_zone.assignments.is_empty()
        && match_state.input.guard_zone.factories.is_empty()
        && match_state.input.guard_zone.supports.is_empty()
    {
        return;
    }
    let Some(owner_name) = preferred_local_owner_name(match_state) else {
        return;
    };
    dispatch_check(match_state, &owner_name, false);
}

fn dispatch_check(match_state: &mut MatchState, owner_name: &str, immediate: bool) {
    let mut guard_zone = std::mem::take(&mut match_state.input.guard_zone);
    let orders = match match_state.sim_runtime.runtime() {
        Some(runtime) => {
            let sim = &runtime.simulation;
            let now = sim.session().tick();
            match sim.interner().get(owner_name) {
                Some(owner) if immediate || now % CHECK_INTERVAL == 0 => {
                    guard_zone.check(sim, &runtime.resources.rules, owner, now)
                }
                _ => Vec::new(),
            }
        }
        None => Vec::new(),
    };
    match_state.input.guard_zone = guard_zone;
    for order in orders {
        let _ = try_schedule_command(match_state, owner_name, order);
    }
}

fn armed_preview(match_state: &MatchState) -> Option<(Cell, GuardRingKind, bool)> {
    if !match_state.input.guard_zone.armed() {
        return None;
    }
    crate::app::match_runtime::sim_host::home_answer(
        &match_state.sim_runtime,
        &match_state.input.guard_zone.preview_seen,
        || find_armed_preview(match_state),
    )
}

fn find_armed_preview(match_state: &MatchState) -> Option<(Cell, GuardRingKind, bool)> {
    let mode = match_state.input.guard_zone.armed?;
    let candidates: Vec<GuardCandidate> = selected_guard_candidates(match_state)
        .into_iter()
        .filter(|c| c.matches(mode))
        .collect();
    if candidates.is_empty() {
        return None;
    }
    let runtime = match_state.sim_runtime.runtime()?;
    let sim = &runtime.simulation;
    let clicked = crate::app::match_runtime::sim_tick::screen_point_to_world_cell(
        match_state,
        match_state.input.cursor_x,
        match_state.input.cursor_y,
    );
    let ring_kind = match mode {
        ArmedMode::Support => GuardRingKind::Support,
        ArmedMode::Guard => {
            if candidates
                .iter()
                .all(|c| c.ring_kind(mode) == GuardRingKind::Air)
            {
                GuardRingKind::Air
            } else {
                GuardRingKind::Ground
            }
        }
    };
    let accepted = sim.playfield_bounds().is_none_or(|bounds| {
        crate::sim::cell_rect::cell_is_in_playfield_height_aware(
            (i32::from(clicked.0), i32::from(clicked.1)),
            Some(bounds),
            sim.resolved_terrain(),
        )
    });
    Some((clicked, ring_kind, accepted))
}

pub(crate) fn armed_click_accepted(match_state: &MatchState) -> Option<bool> {
    armed_preview(match_state).map(|(_, _, accepted)| accepted)
}

#[derive(Debug, Clone)]
pub(crate) struct GuardZoneRing {
    pub points: Vec<DriveCoord>,

    pub kind: GuardRingKind,

    pub refused: bool,
}

pub(crate) fn marks(match_state: &MatchState) -> Vec<GuardZoneRing> {
    use crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;

    let frame = match_state.sim_runtime.frame();
    let mut shown: Vec<(Cell, GuardRingKind)> = Vec::new();
    for assignment in &match_state.input.guard_zone.assignments {
        let selected = frame
            .and_then(|frame| frame.object(assignment.entity_id()))
            .is_some_and(|entity| entity.selection.is_selected());
        if !selected {
            continue;
        }
        let kind = match assignment.kind() {
            GuardKind::Ground => GuardRingKind::Ground,
            GuardKind::Air => GuardRingKind::Air,
        };
        let key = (assignment.center(), kind);
        if !shown.contains(&key) {
            shown.push(key);
        }
    }
    for factory in &match_state.input.guard_zone.factories {
        let selected = frame
            .and_then(|frame| frame.object(factory.building_id))
            .is_some_and(|entity| entity.selection.is_selected());
        if !selected {
            continue;
        }
        let kind = match factory.kind {
            GuardKind::Ground => GuardRingKind::Ground,
            GuardKind::Air => GuardRingKind::Air,
        };
        let key = (factory.center, kind);
        if !shown.contains(&key) {
            shown.push(key);
        }
    }
    for support in &match_state.input.guard_zone.supports {
        let selected = frame
            .and_then(|frame| frame.object(support.building_id))
            .is_some_and(|entity| entity.selection.is_selected());
        if !selected {
            continue;
        }
        let key = (support.center, GuardRingKind::Support);
        if !shown.contains(&key) {
            shown.push(key);
        }
    }
    let preview = armed_preview(match_state);
    if shown.is_empty() && preview.is_none() {
        return Vec::new();
    }
    let cells = match_state
        .sim_view()
        .and_then(|view| crate::app::match_runtime::sim_tick::tactical_cells(view.simulation()));
    let radius = (GUARD_RADIUS_CELLS as f32 + 0.5) * LEPTONS_PER_CELL_I32 as f32;
    let ring = |at: Cell, kind: GuardRingKind, refused: bool| {
        let level = cells
            .and_then(|cells| cells.cell_level(at.0, at.1))
            .unwrap_or(0);
        let x = (i32::from(at.0) * LEPTONS_PER_CELL_I32 + LEPTONS_PER_CELL_I32 / 2) as f32;
        let y = (i32::from(at.1) * LEPTONS_PER_CELL_I32 + LEPTONS_PER_CELL_I32 / 2) as f32;
        let z = i32::from(level) * GROUND_LEVEL_HEIGHT_LEPTONS;
        GuardZoneRing {
            points: (0..64)
                .map(|corner| {
                    let angle = std::f32::consts::TAU * corner as f32 / 64.0;
                    DriveCoord {
                        x: (x + radius * angle.cos()) as i32,
                        y: (y + radius * angle.sin()) as i32,
                        z,
                    }
                })
                .collect(),
            kind,
            refused,
        }
    };

    let mut rings = Vec::with_capacity(shown.len());
    for (center, kind) in shown {
        rings.push(ring(center, kind, false));
    }
    if let Some((clicked, kind, accepted)) = preview {
        rings.push(ring(clicked, kind, !accepted));
    }
    rings
}

#[cfg(all(test, tests_app_input_d_z))]
#[path = "guard_zone_tests.rs"]
mod tests;
