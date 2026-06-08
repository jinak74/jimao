use super::{
    AttackAction, LeftRelease, ObjectKeyAction, OrderModifier, attack_action_with, cursor_owner,
    left_release, object_key_action_with,
};
use crate::app::input::entity_pick::HoverTargetKindWithId;
use crate::app::types::HoverTargetKind;
use crate::map::entities::EntityCategory;
use crate::sim::combat::TargetKind;
use crate::sim::command::Command;
use crate::sim::world::ControlProjection;

pub(in crate::app::input) fn infantry_garrisons(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    building_id: u64,
    modifier: OrderModifier,
    force_move_key: bool,
) -> bool {
    infantry_garrisons_with(
        sim,
        &sim.control_projection(),
        rules,
        actor_id,
        building_id,
        modifier,
        force_move_key,
    )
}

pub(super) fn infantry_garrisons_with(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    building_id: u64,
    modifier: OrderModifier,
    force_move_key: bool,
) -> bool {
    !matches!(
        modifier,
        OrderModifier::ForceFire | OrderModifier::GuardArea
    ) && sim
        .entities()
        .get(building_id)
        .filter(|target| target.category() == EntityCategory::Structure)
        .and_then(|target| sim.interner().object_type(target.type_ref(), rules))
        .is_some_and(|object| object.can_be_occupied)
        && object_key_action_with(
            sim,
            control,
            rules,
            actor_id,
            building_id,
            Some(building_id),
            modifier,
            force_move_key,
        ) != Some(ObjectKeyAction::ToggleSelect)
        && sim.can_enter_transport(rules, actor_id, building_id)
}

pub(super) fn garrison_entry_orders(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    selected: &[u64],
    building_id: u64,
    modifier: OrderModifier,
    force_move_key: bool,
) -> Vec<Command> {
    let control = sim.control_projection();
    selected
        .iter()
        .copied()
        .filter(|&id| {
            infantry_garrisons_with(
                sim,
                &control,
                rules,
                id,
                building_id,
                modifier,
                force_move_key,
            )
        })
        .map(|engineer_id| Command::CaptureBuilding {
            engineer_id,
            target_building_id: building_id,
        })
        .collect()
}

#[cfg(test)]
pub(super) fn entry_action(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    target_id: u64,
    modifier: OrderModifier,
    force_move_key: bool,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> Option<crate::sim::world::EntryClickAction> {
    entry_action_with(
        sim,
        &sim.control_projection(),
        rules,
        actor_id,
        target_id,
        modifier,
        force_move_key,
        overlay_registry,
    )
}

pub(in crate::app::input) fn hovered_entry_action(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    hover: &HoverTargetKindWithId,
    modifier: OrderModifier,
    force_move_key: bool,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> Option<crate::sim::world::EntryClickAction> {
    use crate::sim::world::EntryClickAction;

    let grind_only = match hover.kind {
        HoverTargetKind::FriendlyStructure | HoverTargetKind::FriendlyUnit => false,

        HoverTargetKind::EnemyStructure if sim.session().has_custom_control_grants() => {
            let actor = sim.entities().get(actor_id)?;
            let target = sim.entities().get(hover.stable_id)?;
            if actor.owner() != target.owner() {
                return None;
            }
            true
        }
        _ => return None,
    };
    let action = entry_action_with(
        sim,
        control,
        rules,
        actor_id,
        hover.stable_id,
        modifier,
        force_move_key,
        overlay_registry,
    )?;
    (!grind_only || action == EntryClickAction::Grind).then_some(action)
}

fn entry_action_with(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    target_id: u64,
    modifier: OrderModifier,
    force_move_key: bool,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> Option<crate::sim::world::EntryClickAction> {
    use crate::sim::world::EntryBaseAction;
    if modifier == OrderModifier::GuardArea {
        return None;
    }
    let key = object_key_action_with(
        sim,
        control,
        rules,
        actor_id,
        target_id,
        Some(target_id),
        modifier,
        force_move_key,
    );
    let (base, moves) = match key {
        Some(ObjectKeyAction::ToggleSelect | ObjectKeyAction::GuardArea) => return None,
        Some(ObjectKeyAction::Move) => (EntryBaseAction::Other, true),
        Some(ObjectKeyAction::NoMove) => (EntryBaseAction::Other, false),
        None => match attack_action_with(
            sim,
            control,
            rules,
            actor_id,
            &TargetKind::Entity(target_id),
            modifier == OrderModifier::ForceFire,
            overlay_registry,
        ) {
            AttackAction::Select => (EntryBaseAction::Select, false),
            AttackAction::Attack => return None,
            action => (EntryBaseAction::Other, action == AttackAction::Move),
        },
    };
    if moves
        && sim.entities().get(actor_id).is_some_and(|actor| {
            actor.category() == EntityCategory::Infantry
                && control.can_order(actor.owner())
                && actor.infantry_deploy_doing()
                && sim
                    .interner()
                    .object_type(actor.type_ref(), rules)
                    .is_some_and(|object| object.deployer)
        })
    {
        return None;
    }
    sim.entry_click_action_with(control, actor_id, target_id, base, rules)
}

pub(super) fn entry_orders(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    current_objects: &[u64],
    selected: &mut Vec<u64>,
    hover: &HoverTargetKindWithId,
    modifier: OrderModifier,
    force_move_key: bool,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> Option<Vec<Command>> {
    if !matches!(
        hover.kind,
        HoverTargetKind::FriendlyStructure | HoverTargetKind::FriendlyUnit
    ) && !(hover.kind == HoverTargetKind::EnemyStructure
        && sim.session().has_custom_control_grants())
    {
        return None;
    }
    let control = sim.control_projection();
    let action = |id| {
        hovered_entry_action(
            sim,
            &control,
            rules,
            id,
            hover,
            modifier,
            force_move_key,
            overlay_registry,
        )
    };
    let force_move = modifier == OrderModifier::ForceMove
        || (modifier == OrderModifier::AttackMove && force_move_key);
    if !force_move {
        let owner = cursor_owner(sim, rules, current_objects, hover.stable_id)?;
        if action(owner).is_none()
            && left_release(
                sim,
                rules,
                attack_action_with(
                    sim,
                    &control,
                    rules,
                    owner,
                    &TargetKind::Entity(hover.stable_id),
                    modifier == OrderModifier::ForceFire,
                    overlay_registry,
                )
                .into(),
                Some(hover.stable_id),
            ) != LeftRelease::Dispatch
        {
            return None;
        }
    }
    let mut consumed = false;
    let mut orders = Vec::new();
    selected.retain(|&id| {
        let Some(action) = action(id) else {
            return true;
        };
        consumed = true;
        let mission = match action {
            crate::sim::world::EntryClickAction::Enter => crate::sim::mission::MissionType::Enter,
            crate::sim::world::EntryClickAction::Grind => crate::sim::mission::MissionType::Eaten,
            crate::sim::world::EntryClickAction::NoEnter
            | crate::sim::world::EntryClickAction::Nothing => return false,

            crate::sim::world::EntryClickAction::Tote => {
                if sim.local_techno_controllable_with(&control, id, rules) {
                    orders.push(Command::MoveToObject {
                        entity_id: id,
                        target_id: hover.stable_id,
                    });
                }
                return false;
            }
        };
        if sim.local_techno_controllable_with(&control, id, rules) {
            orders.push(Command::MegaMission {
                entity_id: id,
                mission,
                target: None,
                destination: Some(TargetKind::Entity(hover.stable_id)),
            });
        }
        false
    });
    consumed.then_some(orders)
}

pub(in crate::app::input) fn vehicle_capture_action(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    actor: u64,
    target: u64,
    modifier: OrderModifier,
    force_move_key: bool,
) -> bool {

    rules.ares()
        && !matches!(
            object_key_action_with(
                sim,
                control,
                rules,
                actor,
                target,
                Some(target),
                modifier,
                force_move_key
            ),
            Some(ObjectKeyAction::ToggleSelect | ObjectKeyAction::GuardArea)
        )
        && sim.ares_vehicle_capture_action(control, actor, target, rules)
}

pub(super) fn engineer_capture_orders(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    selected: &mut Vec<u64>,
    hover: &HoverTargetKindWithId,
) -> Option<Vec<Command>> {
    if !matches!(
        hover.kind,
        HoverTargetKind::FriendlyStructure | HoverTargetKind::EnemyStructure
    ) {
        return None;
    }
    let mut consumed = false;
    let mut orders = Vec::new();
    let control = sim.control_projection();
    selected.retain(|&id| {
        let Some(actor) = sim.entities().get(id) else {
            return true;
        };
        if actor.category() != EntityCategory::Infantry
            || !sim
                .interner()
                .object_type(actor.type_ref(), rules)
                .is_some_and(|o| o.engineer)
        {
            return true;
        }
        let Some(action) = sim.engineer_building_action_with(&control, id, hover.stable_id, rules)
        else {
            return true;
        };
        use crate::sim::world::EngineerBuildingAction;
        consumed = true;

        if sim.local_techno_controllable_with(&control, id, rules) {
            match action {
                EngineerBuildingAction::Capture
                | EngineerBuildingAction::Damage
                | EngineerBuildingAction::Repair(true) => orders.push(Command::CaptureBuilding {
                    engineer_id: id,
                    target_building_id: hover.stable_id,
                }),

                EngineerBuildingAction::EnterHospital | EngineerBuildingAction::EnterGrinder => {
                    orders.push(Command::MegaMission {
                        entity_id: id,
                        mission: if action == EngineerBuildingAction::EnterHospital {
                            crate::sim::mission::MissionType::Enter
                        } else {
                            crate::sim::mission::MissionType::Eaten
                        },
                        target: None,
                        destination: Some(TargetKind::Entity(hover.stable_id)),
                    });
                }

                EngineerBuildingAction::Repair(false) | EngineerBuildingAction::NoEnter => {}
            }
        }
        false
    });
    consumed.then_some(orders)
}
