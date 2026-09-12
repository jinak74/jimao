use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::command::Command;
use crate::sim::game_entity::GameEntity;
use crate::sim::mission::MissionType;
use crate::sim::movement::ground_pose::object_center_xy;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::passenger::PassengerCargo;
use crate::sim::world::Simulation;

const SEARCH_RANGE_CELLS: i64 = 30;

const MAX_ORDERS: usize = 512;

const LEPTONS_PER_CELL: i64 = 256;

#[derive(Debug, Clone, Copy)]
pub(crate) struct PassengerFact {
    pub id: u64,
    pub type_key: u32,
    pub size: f64,
    pub infantry: bool,
    pub pos: [i32; 2],
}

#[derive(Debug, Clone)]
pub(crate) struct TransportFact {
    pub id: u64,

    pub capacity: i32,

    pub size_limit: f64,

    pub cargo: PassengerCargo,
    pub pos: [i32; 2],
}

fn dist_sq(a: [i32; 2], b: [i32; 2]) -> i64 {
    let dx = i64::from(a[0]) - i64::from(b[0]);
    let dy = i64::from(a[1]) - i64::from(b[1]);
    dx * dx + dy * dy
}

fn admits(
    passenger: &PassengerFact,
    transport: &TransportFact,
    total: i32,
    eligible: &impl Fn(u64, u64) -> bool,
) -> bool {
    passenger.id != transport.id
        && dist_sq(passenger.pos, transport.pos) <= (SEARCH_RANGE_CELLS * LEPTONS_PER_CELL).pow(2)
        && PassengerCargo::size_fits_transport(
            total,
            passenger.size,
            transport.capacity,
            transport.size_limit,
        )
        && eligible(passenger.id, transport.id)
}

fn nearest_eligible_dist(
    passenger: &PassengerFact,
    transports: &[TransportFact],
    eligible: &impl Fn(u64, u64) -> bool,
) -> i64 {
    transports
        .iter()
        .filter(|transport| admits(passenger, transport, transport.cargo.total_size(), eligible))
        .map(|transport| dist_sq(passenger.pos, transport.pos))
        .min()
        .unwrap_or(i64::MAX)
}

pub(crate) fn assign(
    passengers: &[PassengerFact],
    transports: &[TransportFact],
    eligible: impl Fn(u64, u64) -> bool,
) -> Vec<(u64, u64)> {
    if passengers.is_empty() || transports.is_empty() {
        return Vec::new();
    }

    // First-seen type order is preserved; lookup is O(1) average instead of scanning
    // the growing (type_key → group) table on every passenger.
    let mut group_of: std::collections::HashMap<u32, usize> =
        std::collections::HashMap::with_capacity(passengers.len());
    let mut groups: Vec<Vec<usize>> = Vec::with_capacity(passengers.len());
    for (index, passenger) in passengers.iter().enumerate() {
        match group_of.entry(passenger.type_key) {
            std::collections::hash_map::Entry::Occupied(slot) => {
                groups[*slot.get()].push(index);
            }
            std::collections::hash_map::Entry::Vacant(slot) => {
                let group = groups.len();
                slot.insert(group);
                groups.push(vec![index]);
            }
        }
    }

    let nearest: Vec<i64> = passengers
        .iter()
        .map(|passenger| nearest_eligible_dist(passenger, transports, &eligible))
        .collect();
    for members in &mut groups {
        members.sort_by_key(|&index| (nearest[index], index));
    }

    let group_count = groups.len();
    let mut cursors = vec![0_usize; group_count];
    let mut alive = vec![true; group_count];
    let mut alive_count = group_count;
    let mut cargo: Vec<PassengerCargo> = transports
        .iter()
        .map(|transport| transport.cargo.clone())
        .collect();
    let mut assigned_total = vec![0_usize; transports.len()];
    let mut assigned_by_group = vec![vec![0_usize; transports.len()]; group_count];
    let mut used_as_transport: std::collections::HashSet<u64> =
        std::collections::HashSet::with_capacity(transports.len());
    let mut used_as_passenger: std::collections::HashSet<u64> =
        std::collections::HashSet::with_capacity(passengers.len());
    let mut orders: Vec<(u64, u64)> = Vec::with_capacity(passengers.len().min(MAX_ORDERS));

    while alive_count > 0 && orders.len() < MAX_ORDERS {
        for group in 0..group_count {
            if !alive[group] || orders.len() >= MAX_ORDERS {
                continue;
            }

            let mut member = cursors[group];
            while member < groups[group].len() {
                let passenger = &passengers[groups[group][member]];
                if !passenger.infantry && used_as_transport.contains(&passenger.id) {
                    member += 1;
                    continue;
                }
                break;
            }
            if member >= groups[group].len() {
                alive[group] = false;
                alive_count -= 1;
                continue;
            }
            let passenger_index = groups[group][member];
            let passenger = &passengers[passenger_index];

            let mut best: Option<usize> = None;
            let mut best_distance = 0_i64;
            for (slot, transport) in transports.iter().enumerate() {
                if used_as_passenger.contains(&transport.id)
                    || !admits(passenger, transport, cargo[slot].total_size(), &eligible)
                {
                    continue;
                }
                let distance = dist_sq(passenger.pos, transport.pos);
                let candidate = (
                    assigned_by_group[group][slot],
                    assigned_total[slot],
                    distance,
                );
                let replace = match best {
                    None => true,
                    Some(current) => {
                        candidate
                            < (
                                assigned_by_group[group][current],
                                assigned_total[current],
                                best_distance,
                            )
                    }
                };
                if replace {
                    best = Some(slot);
                    best_distance = distance;
                }
            }
            let Some(slot) = best else {
                cursors[group] = member + 1;
                if cursors[group] >= groups[group].len() {
                    alive[group] = false;
                    alive_count -= 1;
                }
                continue;
            };
            cargo[slot].board_forced_chain(&[(passenger.id, passenger.size)]);
            assigned_total[slot] += 1;
            assigned_by_group[group][slot] += 1;
            used_as_transport.insert(transports[slot].id);
            used_as_passenger.insert(passenger.id);
            orders.push((passenger.id, transports[slot].id));
            cursors[group] = member + 1;
            if cursors[group] >= groups[group].len() {
                alive[group] = false;
                alive_count -= 1;
            }
        }
    }
    orders
}

fn collect_facts(
    sim: &Simulation,
    rules: &RuleSet,
    selected: &[u64],
) -> (Vec<PassengerFact>, Vec<TransportFact>) {
    let control = sim.control_projection();
    let mut passengers = Vec::with_capacity(selected.len());
    let mut transports = Vec::with_capacity(selected.len());
    for &id in selected {
        let Some(entity) = sim.entities().get(id) else {
            continue;
        };
        if !entity.is_alive() || entity.death.is_dying() {
            continue;
        }
        if entity.passenger_role().is_inside_transport() {
            continue;
        }
        let Some(object) = sim.interner().object_type(entity.type_ref(), rules) else {
            continue;
        };
        let category = entity.category();
        let infantry = category == EntityCategory::Infantry;
        if !infantry && category != EntityCategory::Unit {
            continue;
        }
        if entity.movement_layer_or_ground() == MovementLayer::Air {
            continue;
        }
        let pos = object_center_xy(entity);

        if sim.local_techno_controllable_with(&control, id, rules)
            && entity
                .passenger_role()
                .cargo()
                .is_none_or(PassengerCargo::is_empty)
        {
            passengers.push(PassengerFact {
                id,
                type_key: entity.type_ref().index(),
                size: object.size,
                infantry,
                pos,
            });
        }
        if category == EntityCategory::Unit {
            if let Some(transport) = transport_fact(entity, object, pos) {
                transports.push(transport);
            }
        }
    }
    (passengers, transports)
}

fn transport_fact(
    entity: &GameEntity,
    object: &ObjectType,
    pos: [i32; 2],
) -> Option<TransportFact> {
    if object.passengers <= 0 {
        return None;
    }
    let cargo = entity
        .passenger_role()
        .cargo()
        .cloned()
        .unwrap_or_else(|| PassengerCargo::new(object.passengers as u32, object.size_limit));
    Some(TransportFact {
        id: entity.stable_id(),
        capacity: object.passengers,
        size_limit: object.size_limit,
        cargo,
        pos,
    })
}

pub(crate) fn autoload_orders(sim: &Simulation, rules: &RuleSet, selected: &[u64]) -> Vec<Command> {
    let (passengers, transports) = collect_facts(sim, rules, selected);
    assign(&passengers, &transports, |passenger_id, transport_id| {
        sim.can_enter_transport(rules, passenger_id, transport_id)
    })
    .into_iter()
    .map(|(passenger_id, transport_id)| Command::MegaMission {
        entity_id: passenger_id,
        mission: MissionType::Enter,
        target: None,
        destination: Some(TargetKind::Entity(transport_id)),
    })
    .collect()
}

#[cfg(all(test, tests_app_input_a_c))]
#[path = "autoload_tests.rs"]
mod tests;
