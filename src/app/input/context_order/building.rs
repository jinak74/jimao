use super::{
    LeftRelease, OrderModifier, cell_guard_area_action_with, cursor_owner, object_click_release,
    projected_actor_can_order, self_click_command,
};
use crate::app::input::entity_pick::HoverTargetKindWithId;
use crate::app::types::HoverTargetKind;
use crate::map::entities::EntityCategory;
use crate::sim::command::Command;
use crate::sim::intern::InternedId;
use crate::sim::world::ControlProjection;

pub(in crate::app::input) fn building_cell_orders(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    selected: &[u64],
    owner: InternedId,
    cell: (u16, u16),
    shift: bool,
    guard_area: bool,
) -> (Vec<Command>, bool) {
    let cell = sim.clamped_click_cell(cell);
    let query = crate::sim::world::CellActionQuery {
        mouse_over: false,
        shift,
    };
    let mut orders = Vec::new();
    let mut announce = false;
    let control = sim.control_projection();
    for id in selected_rally_producer_ids(sim, &control, rules, selected, owner) {
        let Some(entity) = sim.entities().get(id) else {
            continue;
        };
        let Some(object) = sim.interner().object_type(entity.type_ref(), rules) else {
            continue;
        };
        if guard_area && cell_guard_area_action_with(sim, &control, rules, id, Some(owner), cell) {
            continue;
        }
        let action = sim
            .cell_move_action_with(&control, owner, id, cell, query, rules)
            .unwrap_or(crate::sim::world::MoveAction::Move);
        if action != crate::sim::world::MoveAction::Move {
            continue;
        }

        if object.construction_yard
            && !sim.can_redeploy_construction_yard_from_input(entity, Some(&control))
        {
            continue;
        }
        match sim.factory_rally_cell_input_with(&control, id, cell, rules) {
            Ok(found) => {
                if let Some((rx, ry)) = found {
                    orders.push(Command::SetRally {
                        rx,
                        ry,
                        producer_ids: vec![id],
                    });
                }

                announce |= crate::app::match_runtime::eva_producers::rally_point_announces(object);
            }
            Err(error) => log::warn!("building cell input: {error}"),
        }
        if object.undeploys_into.is_some() {
            let sale = Command::SellBuilding { entity_id: id };
            if sim.can_issue_local_command_with(&control, &sale, rules) {
                orders.push(sale);
            }
        }
    }
    (orders, announce)
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum BuildingClick {

    Select,

    Nothing,

    Orders(Vec<Command>, bool),
}

pub(super) fn building_selection_click(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    overlay_registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    current_objects: &[u64],
    receivers: &[u64],
    owner: InternedId,
    hover: Option<&HoverTargetKindWithId>,
    terrain: Option<u64>,
    cell: (u16, u16),
    modifier: OrderModifier,
    force_move_key: bool,
) -> BuildingClick {
    let context_actions_enabled = matches!(
        modifier,
        OrderModifier::Normal | OrderModifier::Shift | OrderModifier::AttackMove
    );
    if context_actions_enabled

        && let Some(command) = self_click_command(
            sim,
            rules,
            Some(overlay_registry),
            owner,
            current_objects,
            hover,
            false,
        )
    {
        return BuildingClick::Orders(vec![command], false);
    }
    if let Some(target) = hover.filter(|target| target.kind != HoverTargetKind::HiddenEnemy) {
        match building_object_release(
            sim,
            rules,
            overlay_registry,
            current_objects,
            receivers,
            target.stable_id,
            modifier == OrderModifier::ForceFire,
            force_move_key,
        ) {
            LeftRelease::Select => return BuildingClick::Select,
            LeftRelease::Nothing => return BuildingClick::Nothing,
            LeftRelease::Dispatch => {}
        }
    }
    let (orders, announce) = building_click_orders(
        sim,
        rules,
        receivers,
        owner,
        hover,
        terrain,
        cell,
        modifier,
        force_move_key,
    );

    if terrain.is_some() && orders.is_empty() {
        return BuildingClick::Nothing;
    }
    BuildingClick::Orders(orders, announce)
}

pub(super) fn building_click_orders(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    selected: &[u64],
    owner: InternedId,
    hover: Option<&HoverTargetKindWithId>,
    terrain: Option<u64>,
    cell: (u16, u16),
    modifier: OrderModifier,
    force_move_key: bool,
) -> (Vec<Command>, bool) {
    let guard_area = modifier == OrderModifier::GuardArea;
    match hover.filter(|target| target.kind != HoverTargetKind::HiddenEnemy) {
        Some(target)
            if guard_area
                && matches!(
                    target.kind,
                    HoverTargetKind::FriendlyUnit | HoverTargetKind::FriendlyStructure
                ) =>
        {
            (Vec::new(), false)
        }
        Some(target) => {
            building_object_orders(sim, rules, selected, target.stable_id, force_move_key)
        }
        None if let Some(terrain) = terrain => {
            building_object_orders(sim, rules, selected, terrain, force_move_key)
        }
        None => building_cell_orders(
            sim,
            rules,
            selected,
            owner,
            cell,
            modifier == OrderModifier::Shift,
            guard_area,
        ),
    }
}

fn building_moves_over_object(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    id: u64,
    force_move_key: bool,
) -> bool {
    force_move_key
        && projected_actor_can_order(sim, control, id)
        && sim.local_techno_controllable_with(control, id, rules)
}

fn building_object_release(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    overlay_registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    current_objects: &[u64],
    receivers: &[u64],
    target_id: u64,
    forced: bool,
    force_move_key: bool,
) -> LeftRelease {
    let control = sim.control_projection();
    if cursor_owner(sim, rules, current_objects, target_id).is_some_and(|best| {
        receivers.contains(&best)
            && (building_moves_over_object(sim, &control, rules, best, force_move_key)

                || ares_trench_enter_with(sim, &control, rules, best, target_id))
    }) {
        return LeftRelease::Dispatch;
    }
    object_click_release(
        sim,
        rules,
        current_objects,
        receivers,
        target_id,
        overlay_registry,
        forced,
    )
}

fn building_object_orders(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    selected: &[u64],
    target: u64,
    force_move_key: bool,
) -> (Vec<Command>, bool) {
    use crate::rules::object_type::FactoryType;
    let Some(cell) = sim.object_coords_cell(target) else {
        return (Vec::new(), false);
    };
    let mut orders = Vec::with_capacity(selected.len());
    let mut announce = false;
    let control = sim.control_projection();
    for &id in selected {
        let Some(object) = sim
            .entities()
            .get(id)
            .filter(|building| building.category() == EntityCategory::Structure)
            .and_then(|building| sim.interner().object_type(building.type_ref(), rules))
        else {
            continue;
        };

        if ares_trench_enter_with(sim, &control, rules, id, target) {
            if let Some(record) = sim.encode_ares_trench_redirect_record(id, cell) {
                orders.push(Command::SynchronizedRecord { record });
            }
            continue;
        }
        if !building_moves_over_object(sim, &control, rules, id, force_move_key) {
            continue;
        }
        if !matches!(
            object.factory_type(),
            Some(FactoryType::InfantryType | FactoryType::UnitType | FactoryType::AircraftType)
        ) {
            orders.push(Command::ArchiveObject {
                entity_id: id,
                target_id: target,
            });
            continue;
        }
        match sim.building_object_move_action(id, target, rules) {
            Ok(crate::sim::world::MoveAction::Move) => {}
            Ok(_) => continue,
            Err(error) => {
                log::warn!("building object input: {error}");
                continue;
            }
        }
        match sim.factory_rally_cell_input_with(&control, id, cell, rules) {
            Ok(found) => {
                if let Some((rx, ry)) = found {
                    orders.push(Command::SetRally {
                        rx,
                        ry,
                        producer_ids: vec![id],
                    });
                }

                announce |= crate::app::match_runtime::eva_producers::rally_point_announces(object);
            }
            Err(error) => log::warn!("building object input: {error}"),
        }
    }
    (orders, announce)
}

pub(in crate::app::input) fn ares_trench_enter(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    id: u64,
    target: u64,
) -> bool {
    ares_trench_enter_with(sim, &sim.control_projection(), rules, id, target)
}

fn ares_trench_enter_with(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    id: u64,
    target: u64,
) -> bool {
    if !rules.ares() || !sim.ares_can_traverse_to(id, target, rules) {
        return false;
    }
    if !sim.session().has_custom_control_grants() {
        return true;
    }
    sim.object_coords_cell(target)
        .and_then(|cell| sim.encode_ares_trench_redirect_record(id, cell))
        .is_some_and(|record| {
            sim.can_issue_local_command_with(
                control,
                &Command::SynchronizedRecord { record },
                rules,
            )
        })
}

pub(super) fn selected_rally_producer_ids(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    selected_ids: &[u64],
    owner: InternedId,
) -> Vec<u64> {
    let mut seen = std::collections::HashSet::with_capacity(selected_ids.len());
    selected_ids
        .iter()
        .copied()
        .filter(|&stable_id| {
            seen.insert(stable_id)
                && sim.local_takes_rally_point_with(control, stable_id, owner, rules)
        })
        .collect()
}
