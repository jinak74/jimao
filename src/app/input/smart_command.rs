use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::input::commands::{preferred_local_owner_name, schedule_command};
use crate::app::input::dispatch::selected_stable_ids_in_order;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::audio::sfx::SfxPlayer;
use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::combat::combat_weapon::is_ally_by_object;
use crate::sim::command::Command;
use crate::sim::game_entity::GameEntity;
use crate::sim::mission::MissionType;
use crate::sim::movement::ground_pose::object_center_xy;
use crate::sim::superweapon::invulnerability::is_invulnerable;
use crate::sim::world::Simulation;
use std::collections::BTreeSet;

const NEAR_RANGE_CELLS: i64 = 10;

/// Extra occupancy cells around the 10-cell lepton disk so a center near a
/// cell edge, and a building center inset from its origin, is still visited.
const IVAN_CELL_SLACK: i64 = 2;

const BUNKER_RANGE_CELLS: i64 = 5;

const REACTOR_RANGE_CELLS: i64 = 4;

const LEPTONS_PER_CELL: i64 = 256;

const MAX_ORDERS: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SmartMode {
    C4,
    Transport,
    Engineer,
    Spy,
    Infiltrate,
    Ivan,
    Tesla,
    Garrison,
    Bunker,
    Reactor,
}

#[derive(Debug, Clone, Copy)]
struct Actor {
    id: u64,
    pos: [i32; 2],
}

fn dist_sq(a: [i32; 2], b: [i32; 2]) -> i64 {
    let dx = i64::from(a[0]) - i64::from(b[0]);
    let dy = i64::from(a[1]) - i64::from(b[1]);
    dx * dx + dy * dy
}

fn in_range(a: [i32; 2], b: [i32; 2], cells: i64) -> bool {
    let limit = cells * LEPTONS_PER_CELL;
    dist_sq(a, b) <= limit * limit
}

fn surface_selection(sim: &Simulation, rules: &RuleSet, selected: &[u64]) -> Vec<Actor> {
    let control = sim.control_projection();
    selected
        .iter()
        .filter_map(|&id| {
            let entity = sim.entities().get(id)?;
            if !entity.is_alive()
                || entity.death.is_dying()
                || entity.category() == EntityCategory::Structure
                || entity.movement_layer_or_ground()
                    == crate::sim::movement::locomotor::MovementLayer::Air
                || !sim.local_techno_controllable_with(&control, id, rules)
            {
                return None;
            }
            Some(Actor {
                id,
                pos: object_center_xy(entity),
            })
        })
        .collect()
}

fn object_of<'a>(
    sim: &Simulation,
    entity: &GameEntity,
    rules: &'a RuleSet,
) -> Option<&'a ObjectType> {
    sim.interner().object_type(entity.type_ref(), rules)
}

fn is_tesla_charger(sim: &Simulation, rules: &RuleSet, id: u64) -> bool {
    let Some(entity) = sim.entities().get(id) else {
        return false;
    };
    let Some(object) = object_of(sim, entity, rules) else {
        return false;
    };
    object
        .weapon_at(1)
        .and_then(|name| rules.weapon(name))
        .and_then(|weapon| rules.weapon_warhead(weapon))
        .is_some_and(|warhead| warhead.electric_assault)
}

fn detect_mode(sim: &Simulation, rules: &RuleSet, actors: &[Actor]) -> Option<SmartMode> {
    if actors.is_empty() {
        return None;
    }

    let has_carrier = actors.iter().any(|actor| {
        sim.entities()
            .get(actor.id)
            .and_then(|entity| object_of(sim, entity, rules))
            .is_some_and(|object| object.passengers > 0)
    });
    let has_boarder = actors.iter().any(|actor| {
        let Some(entity) = sim.entities().get(actor.id) else {
            return false;
        };
        let infantry = entity.category() == EntityCategory::Infantry;
        infantry || entity.category() == EntityCategory::Unit
    });
    if has_carrier && has_boarder && actors.len() > 1 {
        return Some(SmartMode::Transport);
    }

    let mut roles = actors.iter().map(|actor| role_of(sim, rules, actor));
    let Some(first) = roles.next().flatten() else {
        return None;
    };
    if roles.any(|role| role != Some(first)) {
        return None;
    }

    if matches!(first, SmartMode::Garrison | SmartMode::Reactor)
        && nearby_infantry_absorb(sim, rules, actors)
    {
        return Some(SmartMode::Reactor);
    }
    Some(first)
}

#[derive(Debug, Clone, Copy)]
struct ReactorTarget {
    target: Target,
    free: u32,
}

fn visit_nearby_reactors(
    sim: &Simulation,
    rules: &RuleSet,
    actors: &[Actor],
    mut visit: impl FnMut(u64, [i32; 2], u32) -> bool,
) -> bool {
    for entity in sim.entities().values_of_category(EntityCategory::Structure) {
        if !entity.is_alive() || entity.death.is_dying() {
            continue;
        }
        let Some(object) = object_of(sim, entity, rules) else {
            continue;
        };
        if !object.infantry_absorb || object.grinding {
            continue;
        }
        let capacity = object.passengers.max(0) as u32;
        let aboard = entity
            .passenger_role()
            .cargo()
            .map_or(0, |cargo| cargo.count());
        let free = capacity.saturating_sub(aboard);
        if free == 0 {
            continue;
        }
        let pos = object_center_xy(entity);
        if actors
            .iter()
            .any(|actor| in_range(actor.pos, pos, REACTOR_RANGE_CELLS))
            && visit(entity.stable_id(), pos, free)
        {
            return true;
        }
    }
    false
}

fn nearby_reactors(sim: &Simulation, rules: &RuleSet, actors: &[Actor]) -> Vec<ReactorTarget> {
    let mut out = Vec::new();
    visit_nearby_reactors(sim, rules, actors, |id, pos, free| {
        out.push(ReactorTarget {
            target: Target { id, pos },
            free,
        });
        false
    });
    out
}

fn nearby_infantry_absorb(sim: &Simulation, rules: &RuleSet, actors: &[Actor]) -> bool {
    visit_nearby_reactors(sim, rules, actors, |_, _, _| true)
}

fn role_of(sim: &Simulation, rules: &RuleSet, actor: &Actor) -> Option<SmartMode> {
    let entity = sim.entities().get(actor.id)?;
    let object = object_of(sim, entity, rules)?;
    if object.engineer {
        return Some(SmartMode::Engineer);
    }
    if object.c4 {
        return Some(SmartMode::C4);
    }
    if object.agent {
        return Some(SmartMode::Spy);
    }
    if object.ivan {
        return Some(SmartMode::Ivan);
    }
    if is_tesla_charger(sim, rules, actor.id) {
        return Some(SmartMode::Tesla);
    }
    if object.infiltrate {
        return Some(SmartMode::Infiltrate);
    }
    if object.occupier {
        return Some(SmartMode::Garrison);
    }
    match entity.category() {
        EntityCategory::Unit if object.bunkerable => Some(SmartMode::Bunker),
        EntityCategory::Infantry => Some(SmartMode::Reactor),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy)]
struct Target {
    id: u64,
    pos: [i32; 2],
}

fn nearby_targets(
    sim: &Simulation,
    rules: &RuleSet,
    actors: &[Actor],
    cells: i64,
    admit: impl Fn(&GameEntity, &ObjectType) -> bool,
) -> Vec<Target> {
    let mut out = Vec::new();
    for entity in sim.entities().values_of_category(EntityCategory::Structure) {
        if !entity.is_alive() || entity.death.is_dying() {
            continue;
        }
        let Some(object) = object_of(sim, entity, rules) else {
            continue;
        };
        if !admit(entity, object) {
            continue;
        }
        let pos = object_center_xy(entity);
        if actors.iter().any(|actor| in_range(actor.pos, pos, cells)) {
            out.push(Target {
                id: entity.stable_id(),
                pos,
            });
        }
    }
    out
}

fn ivan_targets_near(sim: &Simulation, rules: &RuleSet, actors: &[Actor]) -> Vec<Target> {
    let mut ids = BTreeSet::new();
    let occupancy = sim.occupancy();
    let reach = NEAR_RANGE_CELLS + IVAN_CELL_SLACK;
    for actor in actors {
        let Some(origin) = actor_occupancy_cell(sim, actor) else {
            continue;
        };
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                let Some((rx, ry)) = offset_occupancy_cell(origin, dx, dy) else {
                    continue;
                };
                let Some(cell) = occupancy.get(rx, ry) else {
                    continue;
                };
                for occupant in &cell.occupants {
                    ids.insert(occupant.entity_id);
                }
            }
        }
    }
    ids.extend(sim.entities().airborne_ids());

    let mut targets = Vec::new();
    for id in ids {
        let Some(entity) = sim.entities().get(id) else {
            continue;
        };
        if !entity.is_alive() || entity.death.is_dying() {
            continue;
        }
        if actors.iter().any(|actor| actor.id == id) {
            continue;
        }
        if entity.bomb().is_some() {
            continue;
        }
        let Some(object) = object_of(sim, entity, rules) else {
            continue;
        };
        if !object.bombable {
            continue;
        }
        let pos = object_center_xy(entity);
        if actors
            .iter()
            .any(|actor| in_range(actor.pos, pos, NEAR_RANGE_CELLS))
        {
            targets.push(Target { id, pos });
        }
    }
    targets
}

fn actor_occupancy_cell(sim: &Simulation, actor: &Actor) -> Option<(u16, u16)> {
    if let Some(entity) = sim.entities().get(actor.id) {
        return Some((entity.position.rx(), entity.position.ry()));
    }
    Some((lepton_cell(actor.pos[0])?, lepton_cell(actor.pos[1])?))
}

fn lepton_cell(lepton: i32) -> Option<u16> {
    u16::try_from(lepton.div_euclid(256)).ok()
}

fn offset_occupancy_cell(origin: (u16, u16), dx: i64, dy: i64) -> Option<(u16, u16)> {
    let x = i64::from(origin.0).checked_add(dx)?;
    let y = i64::from(origin.1).checked_add(dy)?;
    Some((u16::try_from(x).ok()?, u16::try_from(y).ok()?))
}

fn spread(actors: &[Actor], targets: &[Target], slots: u32) -> Vec<(u64, u64)> {
    if actors.is_empty() || targets.is_empty() {
        return Vec::new();
    }
    let mut assigned = vec![0_u32; targets.len()];
    // At most one order per actor, capped by MAX_ORDERS.
    let mut orders = Vec::with_capacity(actors.len().min(MAX_ORDERS));
    for actor in actors {
        let mut best: Option<(usize, u32, i64)> = None;
        for (index, target) in targets.iter().enumerate() {
            if assigned[index] >= slots {
                continue;
            }
            let candidate = (assigned[index], dist_sq(actor.pos, target.pos));
            let replace = best
                .map(|(_, load, dist)| candidate < (load, dist))
                .unwrap_or(true);
            if replace {
                best = Some((index, candidate.0, candidate.1));
            }
        }
        if let Some((index, _, _)) = best {
            assigned[index] += 1;
            orders.push((actor.id, targets[index].id));
        }
        if orders.len() >= MAX_ORDERS {
            break;
        }
    }
    orders
}

fn spread_all(actors: &[Actor], targets: &[Target]) -> Vec<(u64, u64)> {
    spread(actors, targets, actors.len() as u32)
}

fn spread_by_capacity(actors: &[Actor], targets: &[ReactorTarget]) -> Vec<(u64, u64)> {
    let plain: Vec<Target> = targets.iter().map(|entry| entry.target).collect();
    let caps: Vec<u32> = targets.iter().map(|entry| entry.free).collect();
    if actors.is_empty() || targets.is_empty() {
        return Vec::new();
    }
    let mut assigned = vec![0_u32; targets.len()];
    let mut orders = Vec::with_capacity(actors.len().min(MAX_ORDERS));
    for actor in actors {
        let mut best: Option<(usize, u32, i64)> = None;
        for (index, target) in plain.iter().enumerate() {
            if assigned[index] >= caps[index] {
                continue;
            }
            let candidate = (assigned[index], dist_sq(actor.pos, target.pos));
            let replace = best
                .map(|(_, load, dist)| candidate < (load, dist))
                .unwrap_or(true);
            if replace {
                best = Some((index, candidate.0, candidate.1));
            }
        }
        if let Some((index, _, _)) = best {
            assigned[index] += 1;
            orders.push((actor.id, plain[index].id));
        }
        if orders.len() >= MAX_ORDERS {
            break;
        }
    }
    orders
}

fn ally_of(sim: &Simulation, actor: u64, target: u64) -> bool {
    let (Some(a), Some(b)) = (sim.entities().get(actor), sim.entities().get(target)) else {
        return false;
    };
    is_ally_by_object(
        Some(sim.house_alliances()),
        sim.interner(),
        a.owner(),
        b.owner(),
    )
}

fn plan_mode(sim: &Simulation, rules: &RuleSet, actors: &[Actor], mode: SmartMode) -> Vec<Command> {
    match mode {
        SmartMode::Transport => crate::app::input::autoload::autoload_orders(
            sim,
            rules,
            &actors.iter().map(|a| a.id).collect::<Vec<_>>(),
        ),
        SmartMode::C4 => {
            let targets = nearby_targets(sim, rules, actors, NEAR_RANGE_CELLS, |entity, object| {
                object.can_c4
                    && !object.invisible_in_game
                    && !object.is_1x1_with_undeploy()
                    && !is_invulnerable(
                        entity.invulnerability.as_ref(),
                        sim.session().binary_frame(),
                    )
            });
            spread(actors, &targets, 1)
                .into_iter()

                .filter(|&(actor, target)| !ally_of(sim, actor, target))
                .map(|(actor, target)| Command::PlantC4 {
                    attacker_id: actor,
                    target_building_id: target,
                })
                .collect()
        }
        SmartMode::Engineer => {
            let targets =
                nearby_targets(sim, rules, actors, NEAR_RANGE_CELLS, |_entity, object| {
                    object.capturable || object.can_be_occupied
                });
            spread_all(actors, &targets)
                .into_iter()
                .filter(|&(actor, target)| {
                    matches!(
                        sim.engineer_building_action(actor, target, rules),
                        Some(crate::sim::world::EngineerBuildingAction::Capture)
                            | Some(crate::sim::world::EngineerBuildingAction::Damage)
                            | Some(crate::sim::world::EngineerBuildingAction::Repair(true))
                    )
                })
                .map(|(actor, target)| Command::CaptureBuilding {
                    engineer_id: actor,
                    target_building_id: target,
                })
                .collect()
        }
        SmartMode::Spy | SmartMode::Infiltrate => {
            let targets =
                nearby_targets(sim, rules, actors, NEAR_RANGE_CELLS, |_entity, _object| {
                    true
                });
            spread_all(actors, &targets)
                .into_iter()
                .filter(|&(actor, target)| {
                    !ally_of(sim, actor, target)
                        && sim.infiltrator_building_action(actor, target, rules)
                        && !matches!(
                            sim.infiltrate_action(actor, target, rules),
                            crate::sim::world::InfiltrateAction::None
                        )
                })
                .map(|(actor, target)| Command::CaptureBuilding {
                    engineer_id: actor,
                    target_building_id: target,
                })
                .collect()
        }
        SmartMode::Ivan => {
            let targets = ivan_targets_near(sim, rules, actors);
            spread(actors, &targets, 1)
                .into_iter()

                .filter(|&(actor, target)| !ally_of(sim, actor, target))
                .map(|(actor, target)| Command::Attack {
                    attacker_id: actor,
                    target_id: target,
                })
                .collect()
        }
        SmartMode::Tesla => {
            let targets =
                nearby_targets(sim, rules, actors, NEAR_RANGE_CELLS, |_entity, object| {
                    object.overpowerable
                });
            spread(actors, &targets, 3)
                .into_iter()
                .filter(|&(actor, target)| ally_of(sim, actor, target))
                .map(|(actor, target)| Command::Attack {
                    attacker_id: actor,
                    target_id: target,
                })
                .collect()
        }
        SmartMode::Garrison => {
            let targets =
                nearby_targets(sim, rules, actors, NEAR_RANGE_CELLS, |_entity, object| {
                    object.can_be_occupied && !object.grinding
                });
            spread_all(actors, &targets)
                .into_iter()
                .filter(|&(actor, target)| {
                    let (Some(p), Some(b)) =
                        (sim.entities().get(actor), sim.entities().get(target))
                    else {
                        return false;
                    };
                    let (Some(po), Some(bo)) = (object_of(sim, p, rules), object_of(sim, b, rules))
                    else {
                        return false;
                    };
                    sim.can_dock_occupier_garrison(
                        p,
                        b,
                        po,
                        bo,
                        b.passenger_role().occupants(),
                        rules,
                    )
                })
                .map(|(actor, target)| Command::CaptureBuilding {
                    engineer_id: actor,
                    target_building_id: target,
                })
                .collect()
        }
        SmartMode::Bunker => {
            let targets =
                nearby_targets(sim, rules, actors, BUNKER_RANGE_CELLS, |entity, object| {
                    object.bunker
                        && entity.building.bunker_runtime.is_some()
                        && entity.bunker.occupant().is_none()
                        && entity.seldom.radio_contacts.slot(0).is_none()
                });
            spread(actors, &targets, 1)
                .into_iter()
                .filter(|&(actor, _target)| {
                    crate::sim::docking::bunker_link::can_auto_deploy_here(
                        sim.entities(),
                        sim.interner(),
                        actor,
                        rules,
                    )
                })
                .map(|(actor, target)| Command::MegaMission {
                    entity_id: actor,
                    mission: MissionType::Enter,
                    target: None,
                    destination: Some(TargetKind::Entity(target)),
                })
                .collect()
        }
        SmartMode::Reactor => {

            let reactors = nearby_reactors(sim, rules, actors);
            spread_by_capacity(actors, &reactors)
                .into_iter()
                .map(|(actor, target)| Command::MegaMission {
                    entity_id: actor,
                    mission: MissionType::Enter,
                    target: None,
                    destination: Some(TargetKind::Entity(target)),
                })
                .collect()
        }
    }
}

pub(crate) fn hotkey_pressed(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
) {
    if !match_state.session_mode().is_single_player() {
        return;
    }
    let Some(owner) = preferred_local_owner_name(match_state) else {
        return;
    };
    let orders = {
        let Some(runtime) = match_state.sim_runtime.runtime() else {
            return;
        };
        let sim = &runtime.simulation;
        let rules = &runtime.resources.rules;
        let selected = selected_stable_ids_in_order(
            Some(sim),
            Some(rules),
            &match_state.input.selection_order,
            match_state.input.selection_order_pending,
        );
        let actors = surface_selection(sim, rules, &selected);
        match detect_mode(sim, rules, &actors) {
            Some(mode) => plan_mode(sim, rules, &actors, mode),
            None => Vec::new(),
        }
    };
    if orders.is_empty() {
        return;
    }
    let count = orders.len();
    for order in orders {
        schedule_command(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            sfx_player,
            persistence,
            &owner,
            order,
        );
    }
    crate::app::input::messages::post_eva_auto_loaded(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        sfx_player,
        persistence,
        count,
    );
    log::info!("Smart command: issued {count} orders");
}

#[cfg(all(test, tests_app_input_d_z))]
#[path = "smart_command_tests.rs"]
mod tests;
