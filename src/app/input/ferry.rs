use crate::app::frontend::state::FrontendState;
use crate::app::input::commands::{
    ordinary_cell_move_goal_with, preferred_local_owner_name, try_schedule_command,
};
use crate::app::input::dispatch::selected_stable_ids_in_order;
use crate::app::input::state::MatchInputState;
use crate::app::input::transport_orders::unload_command_with;
use crate::app::match_runtime::state::MatchState;
use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::command::Command;
use crate::sim::components::DriveCoord;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::mission::MissionType;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::passenger::PassengerCargo;
use crate::sim::world::{ControlProjection, Simulation};

type Cell = (u16, u16);

const CHECK_INTERVAL: u64 = 8;

pub(crate) const PICKUP_RADIUS_CELLS: i64 = 4;

pub(crate) const DROP_RADIUS_CELLS: i64 = 3;

const LEASH_CELLS: i64 = PICKUP_RADIUS_CELLS + 3;

const MIN_ROUTE_CELLS: i64 = PICKUP_RADIUS_CELLS + 3;

const VIA_REACH_CELLS: i64 = 2;

const VIA_AIR_REACH_CELLS: i64 = 4;

const VIA_SPREAD_CELLS: i64 = 8;

const MAX_VIA: usize = 8;

const ARRIVE_CELLS: i64 = 3;

const QUIET_TICKS: u64 = 75;

const RESEND_TICKS: u64 = 60;

const BOARDING_TICKS: u64 = 300;

const ORDER_GRACE_TICKS: u64 = 30;

const DROP_OVERFLOW_CELLS: i64 = 4;

const MAX_ROUTES: usize = 64;
const MAX_BOARD_ORDERS: usize = 32;

fn cell_dist_sq(a: Cell, b: Cell) -> i64 {
    let dx = i64::from(a.0) - i64::from(b.0);
    let dy = i64::from(a.1) - i64::from(b.1);
    dx * dx + dy * dy
}

fn within(a: Cell, b: Cell, cells: i64) -> bool {
    cell_dist_sq(a, b) <= cells * cells
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Leg {
    Loading,
    ToDrop,
    Unloading,
    ToPickup,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct TransportFacts {
    pub cell: Cell,

    pub idle: bool,

    pub passengers: u32,

    pub full: bool,

    pub boarding: bool,

    pub heading: Option<Cell>,

    pub reach: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FerryAction {
    None,

    MoveTo(Cell),

    MoveVia(Cell),
    Unload,

    End,
}

#[derive(Debug, Clone)]
pub(crate) struct FerryRoute {
    transport: u64,
    pickup: Cell,
    drop: Cell,

    target: Cell,
    leg: Leg,

    ordered_at: u64,

    seen_busy: bool,

    last_boarding: u64,
    last_count: u32,

    via: Vec<Cell>,

    via_left: usize,
}

impl FerryRoute {
    pub(crate) fn new(transport: u64, pickup: Cell, drop: Cell, passengers: u32, now: u64) -> Self {
        Self {
            transport,
            pickup,
            drop,
            target: drop,
            leg: Leg::Loading,
            ordered_at: now,
            seen_busy: false,
            last_boarding: now,
            last_count: passengers,
            via: Vec::new(),
            via_left: 0,
        }
    }

    pub(crate) fn with_via(mut self, via: Vec<Cell>) -> Self {
        self.via = via;
        self
    }

    fn via_point(&self) -> Option<Cell> {
        let passed = self.via.len().checked_sub(self.via_left)?;
        match self.leg {
            _ if self.via_left == 0 => None,
            Leg::ToDrop => self.via.get(passed).copied(),
            Leg::ToPickup => self.via.get(self.via_left - 1).copied(),
            Leg::Loading | Leg::Unloading => None,
        }
    }

    fn set_out(&mut self, leg: Leg, end: Cell, now: u64) -> FerryAction {
        self.begin(leg, now);
        self.target = end;
        self.via_left = self.via.len();
        match self.via_point() {
            Some(point) => FerryAction::MoveVia(point),
            None => FerryAction::MoveTo(end),
        }
    }

    fn skip_waypoint(&mut self, now: u64) -> FerryAction {
        self.via_left = self.via_left.saturating_sub(1);
        self.ordered_at = now;
        match self.via_point() {
            Some(next) => FerryAction::MoveVia(next),
            None => FerryAction::MoveTo(self.target),
        }
    }

    fn pass_waypoints(&mut self, transport: &TransportFacts, now: u64) -> Option<FerryAction> {
        let point = self.via_point()?;
        let waited = now.saturating_sub(self.ordered_at);
        let stopped = transport.idle && waited >= ORDER_GRACE_TICKS;
        let own_cell = transport
            .heading
            .filter(|&cell| within(cell, point, VIA_SPREAD_CELLS));
        if within(transport.cell, point, transport.reach)
            || own_cell.is_some_and(|cell| within(transport.cell, cell, transport.reach))
            || (stopped && within(transport.cell, point, VIA_SPREAD_CELLS))
        {

            self.seen_busy = !transport.idle;
            return Some(self.skip_waypoint(now));
        }
        Some(if !stopped {
            FerryAction::None
        } else if self.seen_busy {
            FerryAction::End
        } else if waited < RESEND_TICKS {
            FerryAction::None
        } else {
            self.ordered_at = now;
            FerryAction::MoveVia(point)
        })
    }

    fn begin(&mut self, leg: Leg, now: u64) {
        self.leg = leg;
        self.ordered_at = now;
        self.seen_busy = false;
    }

    pub(crate) fn step(&mut self, transport: &TransportFacts, now: u64) -> FerryAction {
        if !transport.idle {
            self.seen_busy = true;
        }
        match self.leg {
            Leg::Loading => {
                if !within(transport.cell, self.pickup, LEASH_CELLS) {
                    return FerryAction::End;
                }
                if transport.boarding || transport.passengers != self.last_count {
                    self.last_boarding = now;
                    self.last_count = transport.passengers;
                }
                let quiet = now.saturating_sub(self.last_boarding) >= QUIET_TICKS;
                if transport.passengers > 0 && (transport.full || (!transport.boarding && quiet)) {
                    return self.set_out(Leg::ToDrop, self.drop, now);
                }
                FerryAction::None
            }
            Leg::ToDrop | Leg::ToPickup if self.via_left > 0 => self
                .pass_waypoints(transport, now)
                .unwrap_or(FerryAction::None),
            Leg::ToDrop => match self.arrival(transport, self.target, now) {
                Arrival::Travelling => FerryAction::None,
                Arrival::Arrived => {
                    self.begin(Leg::Unloading, now);
                    FerryAction::Unload
                }
                Arrival::Resend => FerryAction::MoveTo(self.drop),
                Arrival::Astray => FerryAction::End,
            },
            Leg::Unloading => {

                if !transport.idle || now.saturating_sub(self.ordered_at) < RESEND_TICKS {
                    return FerryAction::None;
                }
                if transport.passengers == 0 {
                    return self.set_out(Leg::ToPickup, self.pickup, now);
                }

                if !within(transport.cell, self.drop, LEASH_CELLS) {
                    return FerryAction::End;
                }
                self.begin(Leg::ToDrop, now);
                self.target = self.drop;
                self.via_left = 0;
                FerryAction::MoveTo(self.drop)
            }
            Leg::ToPickup => match self.arrival(transport, self.pickup, now) {
                Arrival::Travelling => FerryAction::None,
                Arrival::Arrived => {
                    self.begin(Leg::Loading, now);
                    self.last_boarding = now;
                    self.last_count = transport.passengers;
                    FerryAction::None
                }
                Arrival::Resend => FerryAction::MoveTo(self.pickup),
                Arrival::Astray => FerryAction::End,
            },
        }
    }

    fn arrival(&mut self, transport: &TransportFacts, end: Cell, now: u64) -> Arrival {
        if !transport.idle {
            return Arrival::Travelling;
        }
        let near = within(transport.cell, end, ARRIVE_CELLS);

        if !near && !self.via.is_empty() && now.saturating_sub(self.ordered_at) < ORDER_GRACE_TICKS
        {
            return Arrival::Travelling;
        }
        if self.seen_busy {
            return if near {
                Arrival::Arrived
            } else {
                Arrival::Astray
            };
        }

        if now.saturating_sub(self.ordered_at) < RESEND_TICKS {
            Arrival::Travelling
        } else if near {
            Arrival::Arrived
        } else {
            self.ordered_at = now;
            Arrival::Resend
        }
    }
}

enum Arrival {
    Travelling,
    Arrived,
    Resend,
    Astray,
}

#[derive(Debug, Clone, Copy)]
struct Boarder {
    unit: u64,
    transport: u64,
    at: u64,
}

impl Boarder {

    fn holds(&self, sim: &Simulation, now: u64) -> bool {
        let age = now.saturating_sub(self.at);
        age < ORDER_GRACE_TICKS || (age < BOARDING_TICKS && on_the_way_aboard(sim, self.unit))
    }
}

#[derive(Debug, Default)]
pub(crate) struct FerryState {

    armed: bool,

    via_key: Option<winit::keyboard::KeyCode>,

    pending_via: Vec<Cell>,
    routes: Vec<FerryRoute>,
    boarders: Vec<Boarder>,

    transports_seen: std::cell::RefCell<Vec<u64>>,
    preview_seen: std::cell::RefCell<Option<(Vec<Cell>, Cell, bool)>>,
}

impl FerryState {
    pub(crate) fn armed(&self) -> bool {
        self.armed
    }

    pub(crate) fn disarm(&mut self) -> bool {
        self.via_key = None;
        self.pending_via.clear();
        std::mem::take(&mut self.armed)
    }

    fn press_via_key(&mut self, physical: winit::keyboard::KeyCode) -> bool {
        self.via_key.replace(physical).is_none()
    }

    fn release_via_key(&mut self, physical: winit::keyboard::KeyCode) -> bool {
        let held = self.via_key == Some(physical);
        if held {
            self.via_key = None;
        }
        held
    }

    pub(crate) fn waypoint_click(&self) -> bool {
        self.armed && self.via_key.is_some()
    }

    pub(crate) fn end_for(&mut self, transports: &[u64]) {
        self.routes
            .retain(|route| !transports.contains(&route.transport));
    }

    pub(crate) fn add(&mut self, route: FerryRoute) {
        self.end_for(&[route.transport]);
        if self.routes.len() < MAX_ROUTES {
            self.routes.push(route);
        }
    }

    pub(crate) fn check(
        &mut self,
        sim: &Simulation,
        rules: &RuleSet,
        owner: InternedId,
        now: u64,
    ) -> Vec<Command> {
        let Self {
            routes, boarders, ..
        } = self;

        boarders.retain(|boarder| {
            now.saturating_sub(boarder.at) < BOARDING_TICKS || on_the_way_aboard(sim, boarder.unit)
        });
        let ferrying: Vec<u64> = routes.iter().map(|route| route.transport).collect();

        let mut claimed: Vec<(u64, Cell)> = routes
            .iter()
            .filter(|route| matches!(route.leg, Leg::ToDrop | Leg::Unloading))
            .map(|route| (route.transport, route.target))
            .collect();
        let control = sim.control_projection();
        let mut orders = Vec::new();
        routes.retain_mut(|route| {
            let Some((entity, object)) =
                ferry_transport(sim, &control, rules, route.transport, owner)
            else {
                return false;
            };
            let cargo = entity.passenger_role().cargo();

            for id in entity.seldom.radio_contacts.iter_live() {
                if on_the_way_aboard(sim, id) && !boarders.iter().any(|boarder| boarder.unit == id)
                {
                    boarders.push(Boarder {
                        unit: id,
                        transport: route.transport,
                        at: now,
                    });
                }
            }
            let mut boarding = boarders
                .iter()
                .any(|boarder| boarder.transport == route.transport && boarder.holds(sim, now));
            let mut board = Vec::new();
            if route.leg == Leg::Loading && orders.len() < MAX_BOARD_ORDERS {
                board = board_orders(
                    sim,
                    &control,
                    rules,
                    owner,
                    route,
                    entity,
                    object,
                    &ferrying,
                    boarders.as_slice(),
                    now,
                );
                board.truncate(MAX_BOARD_ORDERS - orders.len());
                boarding |= !board.is_empty();
            }
            let facts = TransportFacts {
                cell: (entity.position.rx(), entity.position.ry()),
                idle: at_rest(entity),
                passengers: cargo.map_or(0, PassengerCargo::count),
                full: cargo.map_or(0, PassengerCargo::total_size) >= object.passengers,
                boarding,
                heading: match entity.navigation.nav_com() {
                    Some(crate::sim::components::NavTargetRef::Cell { rx, ry }) => Some((rx, ry)),
                    _ => None,
                },
                reach: if entity.locomotor.as_ref().is_some_and(|locomotor| {
                    matches!(
                        locomotor.active_kind(),
                        crate::rules::locomotor_type::LocomotorKind::Jumpjet
                            | crate::rules::locomotor_type::LocomotorKind::Fly
                    )
                }) {
                    VIA_AIR_REACH_CELLS
                } else {
                    VIA_REACH_CELLS
                },
            };
            let mut action = route.step(&facts, now);

            while let FerryAction::MoveVia(cell) = action {
                action = match ordinary_cell_move_goal_with(
                    sim,
                    &control,
                    rules,
                    owner,
                    route.transport,
                    cell,
                    false,
                ) {
                    Some(goal) => {
                        orders.push(Command::Move {
                            entity_id: route.transport,
                            target_rx: goal.0,
                            target_ry: goal.1,
                        });
                        FerryAction::None
                    }
                    None => route.skip_waypoint(now),
                };
            }
            match action {
                FerryAction::None | FerryAction::MoveVia(_) => {}
                FerryAction::MoveTo(cell) => {

                    let cell = if route.leg == Leg::ToDrop {

                        let fallback = if within(facts.cell, route.drop, LEASH_CELLS) {
                            facts.cell
                        } else {
                            route.drop
                        };
                        let cell =
                            drop_cell(sim, &control, rules, owner, route, &claimed, fallback);
                        claimed.push((route.transport, cell));
                        cell
                    } else {
                        cell
                    };
                    route.target = cell;
                    let Some(goal) = ordinary_cell_move_goal_with(
                        sim,
                        &control,
                        rules,
                        owner,
                        route.transport,
                        cell,
                        false,
                    ) else {
                        return false;
                    };
                    orders.push(Command::Move {
                        entity_id: route.transport,
                        target_rx: goal.0,
                        target_ry: goal.1,
                    });
                }
                FerryAction::Unload => {
                    orders.extend(unload_command_with(
                        sim,
                        &control,
                        entity,
                        Some(object),
                        Some(owner),
                    ));
                }
                FerryAction::End => return false,
            }
            for unit in board {
                boarders.push(Boarder {
                    unit,
                    transport: route.transport,
                    at: now,
                });
                orders.push(Command::MegaMission {
                    entity_id: unit,
                    mission: MissionType::Enter,
                    target: None,
                    destination: Some(TargetKind::Entity(route.transport)),
                });
            }
            true
        });
        orders
    }
}

fn at_rest(entity: &GameEntity) -> bool {
    entity.mission.current().known() == Some(MissionType::Guard)
        && entity.navigation.nav_com().is_none()
        && crate::sim::movement::motion_query::is_moving(entity) != Some(true)
}

fn on_the_way_aboard(sim: &Simulation, id: u64) -> bool {
    sim.entities().get(id).is_some_and(|entity| {
        entity.is_alive()
            && !entity.passenger_role().is_inside_transport()
            && entity.mission.current().known() == Some(MissionType::Enter)
    })
}

fn ferry_transport<'a>(
    sim: &'a Simulation,
    control: &ControlProjection<'_>,
    rules: &'a RuleSet,
    id: u64,
    owner: InternedId,
) -> Option<(&'a GameEntity, &'a ObjectType)> {
    let entity = sim.entities().get(id)?;
    if !entity.is_alive()
        || entity.death.is_dying()
        || !control.can_order_from(entity.owner(), owner)
        || !matches!(
            entity.category(),
            EntityCategory::Unit | EntityCategory::Aircraft
        )
        || entity.passenger_role().is_inside_transport()
    {
        return None;
    }
    let object = sim.interner().object_type(entity.type_ref(), rules)?;
    (object.passengers > 0 && sim.local_techno_controllable_with(control, id, rules))
        .then_some((entity, object))
}

fn drop_cell(
    sim: &Simulation,
    control: &ControlProjection<'_>,
    rules: &RuleSet,
    owner: InternedId,
    route: &FerryRoute,
    claimed: &[(u64, Cell)],
    fallback: Cell,
) -> Cell {

    let reach = DROP_RADIUS_CELLS + DROP_OVERFLOW_CELLS;
    let mut cells: Vec<(i64, Cell)> = Vec::new();
    for dy in -reach..=reach {
        for dx in -reach..=reach {
            let distance = dx * dx + dy * dy;
            if distance > reach * reach {
                continue;
            }
            if let (Ok(rx), Ok(ry)) = (
                u16::try_from(i64::from(route.drop.0) + dx),
                u16::try_from(i64::from(route.drop.1) + dy),
            ) {
                cells.push((distance, (rx, ry)));
            }
        }
    }
    cells.sort();
    let empty = |cell: Cell| {
        sim.cell_objects(cell, MovementLayer::Ground)
            .all(|member| member == CellObjectMember::Entity(route.transport))
    };

    let room = |cell: Cell| {
        (-1i32..=1)
            .flat_map(|dy| (-1i32..=1).map(move |dx| (dx, dy)))
            .filter(|&step| step != (0, 0))
            .filter(|&(dx, dy)| {
                match (
                    u16::try_from(i32::from(cell.0) + dx),
                    u16::try_from(i32::from(cell.1) + dy),
                ) {
                    (Ok(rx), Ok(ry)) => empty((rx, ry)),
                    _ => false,
                }
            })
            .count()
    };
    let free: Vec<(Cell, usize)> = cells
        .into_iter()
        .map(|(_, cell)| cell)
        .filter(|&cell| {
            !claimed
                .iter()
                .any(|&(other, taken)| other != route.transport && taken == cell)
                && !within(cell, route.pickup, PICKUP_RADIUS_CELLS + 2)
                && empty(cell)
                && ordinary_cell_move_goal_with(
                    sim,
                    control,
                    rules,
                    owner,
                    route.transport,
                    cell,
                    false,
                ) == Some(cell)
        })
        .map(|cell| (cell, room(cell)))
        .filter(|&(_, room)| room > 0)
        .collect();
    free.first().map_or(fallback, |&(cell, _)| cell)
}

fn board_orders(
    sim: &Simulation,
    control: &ControlProjection<'_>,
    rules: &RuleSet,
    owner: InternedId,
    route: &FerryRoute,
    transport: &GameEntity,
    transport_object: &ObjectType,
    ferrying: &[u64],
    boarders: &[Boarder],
    now: u64,
) -> Vec<u64> {
    let size_of = |entity: &GameEntity| {
        sim.interner()
            .object_type(entity.type_ref(), rules)
            .map(|object| object.size)
    };

    let mut planned = transport
        .passenger_role()
        .cargo()
        .cloned()
        .unwrap_or_else(|| {
            PassengerCargo::new(
                transport_object.passengers as u32,
                transport_object.size_limit,
            )
        });
    for boarder in boarders {
        if boarder.transport == route.transport
            && boarder.holds(sim, now)
            && let Some(entity) = sim.entities().get(boarder.unit)
            && !entity.passenger_role().is_inside_transport()
            && let Some(size) = size_of(entity)
        {
            planned.board_forced_chain(&[(boarder.unit, size)]);
        }
    }

    let transport_cell = (transport.position.rx(), transport.position.ry());
    let mut waiting: Vec<(i64, u64, f64)> = Vec::new();
    for dy in -PICKUP_RADIUS_CELLS..=PICKUP_RADIUS_CELLS {
        for dx in -PICKUP_RADIUS_CELLS..=PICKUP_RADIUS_CELLS {
            if dx * dx + dy * dy > PICKUP_RADIUS_CELLS * PICKUP_RADIUS_CELLS {
                continue;
            }
            let (Ok(rx), Ok(ry)) = (
                u16::try_from(i64::from(route.pickup.0) + dx),
                u16::try_from(i64::from(route.pickup.1) + dy),
            ) else {
                continue;
            };
            for member in sim.cell_objects((rx, ry), MovementLayer::Ground) {
                let CellObjectMember::Entity(id) = member else {
                    continue;
                };
                let Some(entity) = sim.entities().get(id) else {
                    continue;
                };
                let category = entity.category();
                if !control.can_order_from(entity.owner(), owner)
                    || !entity.is_alive()
                    || entity.death.is_dying()
                    || !matches!(category, EntityCategory::Infantry | EntityCategory::Unit)
                    || entity.passenger_role().is_inside_transport()
                    || !at_rest(entity)
                    || ferrying.contains(&id)
                    || boarders.iter().any(|boarder| boarder.unit == id)
                    || waiting.iter().any(|&(_, seen, _)| seen == id)

                    || !entity
                        .passenger_role()
                        .cargo()
                        .is_none_or(PassengerCargo::is_empty)
                    || !sim.local_techno_controllable_with(control, id, rules)
                {
                    continue;
                }
                let Some(size) = size_of(entity) else {
                    continue;
                };
                waiting.push((cell_dist_sq((rx, ry), transport_cell), id, size));
            }
        }
    }
    waiting.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));

    let mut board = Vec::with_capacity(waiting.len());
    for (_, id, size) in waiting {
        if PassengerCargo::size_fits_transport(
            planned.total_size(),
            size,
            transport_object.passengers,
            transport_object.size_limit,
        ) && sim.can_enter_transport(rules, id, route.transport)
        {
            planned.board_forced_chain(&[(id, size)]);
            board.push(id);
        }
    }
    board
}

fn selected_transports(match_state: &MatchState) -> Vec<u64> {
    crate::app::match_runtime::sim_host::home_answer(
        &match_state.sim_runtime,
        &match_state.input.ferry.transports_seen,
        || find_selected_transports(match_state),
    )
}

fn find_selected_transports(match_state: &MatchState) -> Vec<u64> {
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
    .filter(|&id| ferry_transport(sim, &control, rules, id, owner).is_some())
    .collect()
}

pub(crate) fn hotkey_pressed(match_state: &mut MatchState) {
    if match_state.input.ferry.disarm() {
        return;
    }
    match_state.input.guard_zone.disarm();
    match_state.input.ferry.armed = !selected_transports(match_state).is_empty();
}

pub(crate) fn via_key_edge(
    frontend: &FrontendState,
    match_state: &mut MatchState,
    physical: winit::keyboard::KeyCode,
    down: bool,
) {
    let ferry = &mut match_state.input.ferry;
    let changed = if down {
        ferry.press_via_key(physical)
    } else {
        ferry.release_via_key(physical)
    };
    if !changed {
        return;
    }
    let sound = crate::app::state::active_rules(frontend, match_state).and_then(|rules| {
        if down {
            rules.general.start_planning_mode_sound.as_deref()
        } else {
            rules.general.end_planning_mode_sound.as_deref()
        }
        .map(|name| rules.sound_name(name))
    });
    if let Some(sound_id) = sound {
        match_state
            .match_audio
            .sound_events
            .push(crate::audio::events::GameSoundEvent::UiSound { sound_id });
    }
}

fn route_for(
    sim: &Simulation,
    control: &ControlProjection<'_>,
    rules: &RuleSet,
    owner: InternedId,
    transport: u64,
    clicked: Cell,
    now: u64,
) -> Option<FerryRoute> {
    let (entity, _) = ferry_transport(sim, control, rules, transport, owner)?;
    let pickup = (entity.position.rx(), entity.position.ry());
    let drop = ordinary_cell_move_goal_with(sim, control, rules, owner, transport, clicked, false)?;
    if within(pickup, drop, MIN_ROUTE_CELLS) {
        return None;
    }
    Some(FerryRoute::new(
        transport,
        pickup,
        drop,
        entity.passenger_role().passenger_count(),
        now,
    ))
}

pub(crate) fn drop_click(match_state: &mut MatchState) -> bool {

    if match_state.input.ferry.waypoint_click() {
        let clicked = crate::app::match_runtime::sim_tick::screen_point_to_world_cell(
            match_state,
            match_state.input.cursor_x,
            match_state.input.cursor_y,
        );

        let accepted = armed_preview(match_state).is_some_and(|(_, _, accepted)| accepted);
        let pending = &mut match_state.input.ferry.pending_via;
        if accepted && pending.len() < MAX_VIA {
            pending.push(clicked);
        }
        return true;
    }
    let via = std::mem::take(&mut match_state.input.ferry.pending_via);
    if !match_state.input.ferry.disarm() {
        return false;
    }
    let transports = selected_transports(match_state);
    if transports.is_empty() {
        return false;
    }
    let clicked = crate::app::match_runtime::sim_tick::screen_point_to_world_cell(
        match_state,
        match_state.input.cursor_x,
        match_state.input.cursor_y,
    );
    let routes: Vec<FerryRoute> = {
        let Some(runtime) = match_state.sim_runtime.runtime() else {
            return true;
        };
        let sim = &runtime.simulation;
        let Some(owner) =
            preferred_local_owner_name(match_state).and_then(|name| sim.interner().get(&name))
        else {
            return true;
        };
        let now = sim.session().tick();
        let control = sim.control_projection();
        transports
            .into_iter()
            .filter_map(|id| {
                route_for(
                    sim,
                    &control,
                    &runtime.resources.rules,
                    owner,
                    id,
                    clicked,
                    now,
                )
                .map(|route| route.with_via(via.clone()))
            })
            .collect()
    };
    for route in routes {
        match_state.input.guard_zone.end_for(&[route.transport]);
        match_state.input.ferry.add(route);
    }
    true
}

pub(crate) fn stop_selected(input: &mut MatchInputState, selected: &[u64]) {
    input.ferry.end_for(selected);
}

pub(crate) fn frame_pass(match_state: &mut MatchState) {
    if match_state.input.ferry.routes.is_empty() {
        return;
    }
    let Some(owner_name) = preferred_local_owner_name(match_state) else {
        return;
    };
    let mut ferry = std::mem::take(&mut match_state.input.ferry);
    let orders = match match_state.sim_runtime.runtime() {
        Some(runtime) => {
            let sim = &runtime.simulation;
            let now = sim.session().tick();
            match sim.interner().get(&owner_name) {
                Some(owner) if now % CHECK_INTERVAL == 0 => {
                    ferry.check(sim, &runtime.resources.rules, owner, now)
                }
                _ => Vec::new(),
            }
        }
        None => Vec::new(),
    };
    match_state.input.ferry = ferry;
    for order in orders {

        let _ = try_schedule_command(match_state, &owner_name, order);
    }
}

fn armed_preview(match_state: &MatchState) -> Option<(Vec<Cell>, Cell, bool)> {
    if !match_state.input.ferry.armed() {
        return None;
    }
    crate::app::match_runtime::sim_host::home_answer(
        &match_state.sim_runtime,
        &match_state.input.ferry.preview_seen,
        || find_armed_preview(match_state),
    )
}

fn find_armed_preview(match_state: &MatchState) -> Option<(Vec<Cell>, Cell, bool)> {
    let transports = selected_transports(match_state);
    let runtime = match_state.sim_runtime.runtime()?;
    let sim = &runtime.simulation;
    let owner =
        preferred_local_owner_name(match_state).and_then(|name| sim.interner().get(&name))?;
    let clicked = crate::app::match_runtime::sim_tick::screen_point_to_world_cell(
        match_state,
        match_state.input.cursor_x,
        match_state.input.cursor_y,
    );
    let pickups: Vec<Cell> = transports
        .iter()
        .filter_map(|&id| sim.entities().get(id))
        .map(|entity| (entity.position.rx(), entity.position.ry()))
        .collect();
    if pickups.is_empty() {
        return None;
    }

    let waypoint_click = match_state.input.ferry.waypoint_click();
    let rules = &runtime.resources.rules;
    let control = sim.control_projection();
    let accepted = transports.iter().any(|&id| {
        if waypoint_click {
            ordinary_cell_move_goal_with(sim, &control, rules, owner, id, clicked, false).is_some()
        } else {
            route_for(
                sim,
                &control,
                rules,
                owner,
                id,
                clicked,
                sim.session().tick(),
            )
            .is_some()
        }
    });
    Some((pickups, clicked, accepted))
}

pub(crate) fn armed_click_accepted(match_state: &MatchState) -> Option<bool> {
    armed_preview(match_state).map(|(_, _, accepted)| accepted)
}

#[derive(Debug, Clone)]
pub(crate) struct FerryRing {
    pub points: Vec<DriveCoord>,

    pub drop: bool,

    pub refused: bool,
}

fn shown_routes(match_state: &MatchState) -> Vec<&FerryRoute> {
    let frame = match_state.sim_runtime.frame();
    match_state
        .input
        .ferry
        .routes
        .iter()
        .filter(|route| {
            frame
                .and_then(|frame| frame.object(route.transport))
                .is_some_and(|entity| entity.selection.is_selected())
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FerryPath {

    pub cells: Vec<Cell>,

    pub pending: bool,
}

pub(crate) fn waypoint_paths(match_state: &MatchState) -> Vec<FerryPath> {
    let mut paths: Vec<FerryPath> = shown_routes(match_state)
        .into_iter()
        .filter(|route| !route.via.is_empty())
        .map(|route| FerryPath {
            cells: std::iter::once(route.pickup)
                .chain(route.via.iter().copied())
                .chain(std::iter::once(route.drop))
                .collect(),
            pending: false,
        })
        .collect();
    let ferry = &match_state.input.ferry;
    if ferry.armed
        && !ferry.pending_via.is_empty()
        && let Some(frame) = match_state.sim_runtime.frame()
    {
        for id in selected_transports(match_state) {
            if let Some(entity) = frame.object(id) {
                let pickup = (entity.position.rx(), entity.position.ry());
                paths.push(FerryPath {
                    cells: std::iter::once(pickup)
                        .chain(ferry.pending_via.iter().copied())
                        .collect(),
                    pending: true,
                });
            }
        }
    }
    paths
}

pub(crate) fn marks(match_state: &MatchState) -> Vec<FerryRing> {
    use crate::util::lepton::{GROUND_LEVEL_HEIGHT_LEPTONS, LEPTONS_PER_CELL_I32};
    let routes = shown_routes(match_state);
    let preview = armed_preview(match_state);
    if routes.is_empty() && preview.is_none() {
        return Vec::new();
    }
    let cells = match_state
        .sim_view()
        .and_then(|view| crate::app::match_runtime::sim_tick::tactical_cells(view.simulation()));
    let cell = LEPTONS_PER_CELL_I32 as f32;
    let pickup_radius = (PICKUP_RADIUS_CELLS as f32 + 0.5) * cell;
    let drop_radius = (DROP_RADIUS_CELLS as f32 + 0.5) * cell;

    let ring = |at: Cell, drop: bool, refused: bool| {
        let radius = if drop { drop_radius } else { pickup_radius };
        let level = cells
            .and_then(|cells| cells.cell_level(at.0, at.1))
            .unwrap_or(0);
        let x = (i32::from(at.0) * LEPTONS_PER_CELL_I32 + LEPTONS_PER_CELL_I32 / 2) as f32;
        let y = (i32::from(at.1) * LEPTONS_PER_CELL_I32 + LEPTONS_PER_CELL_I32 / 2) as f32;
        let z = i32::from(level) * GROUND_LEVEL_HEIGHT_LEPTONS;
        FerryRing {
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
            drop,
            refused,
        }
    };
    let mut rings = Vec::with_capacity(routes.len());
    for route in routes {
        rings.push(ring(route.pickup, false, false));
        rings.push(ring(route.drop, true, false));
    }
    if let Some((pickups, clicked, accepted)) = preview {

        let waypoint_click = match_state.input.ferry.waypoint_click();
        for pickup in pickups {
            rings.push(ring(pickup, false, !accepted && !waypoint_click));
        }
        if !waypoint_click {
            rings.push(ring(clicked, true, !accepted));
        }
    }
    rings
}

#[cfg(all(test, tests_app_input_d_z))]
#[path = "ferry_tests.rs"]
mod tests;
