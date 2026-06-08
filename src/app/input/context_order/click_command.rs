use super::{
    AttackAction, InfantryAttackAction, OrderModifier, ares_ivan_grinds, attack_action_with,
    ctrl_forces_attack_rung, healer_guards_itself, healer_supports_over_terrain,
    infantry_attack_action_with, ivan_cannot_bomb, shrouded_object_action,
};
use crate::app::input::entity_pick::{HoverObject, HoverTargetKindWithId};
use crate::app::types::{HoverTargetKind, OrderMode};
use crate::map::entities::EntityCategory;
use crate::sim::combat::TargetKind;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::intern::InternedId;
use crate::sim::world::ControlProjection;

pub(super) fn entity_can_attack_move(
    sim: &crate::sim::world::Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    stable_id: u64,
) -> bool {
    rules.is_some_and(|rules| sim.techno_can_attack_move(stable_id, rules))
}

pub(in crate::app::input) fn selection_can_attack_move(
    sim: &crate::sim::world::Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    selected_ids: &[u64],
) -> bool {
    if selected_ids.is_empty() {
        return false;
    }
    selected_ids
        .iter()
        .all(|&sid| entity_can_attack_move(sim, rules, sid))
}

pub(super) fn object_guard_command(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    receiver: u64,
    target_id: u64,
) -> Option<Command> {
    (!sim
        .entities()
        .get(receiver)
        .is_some_and(|entity| entity.berserk.is_active())
        && sim.local_techno_is_active_with(control, receiver, rules)
        && sim.local_techno_controllable_with(control, receiver, rules))
    .then_some(Command::Guard {
        entity_id: receiver,
        target: Some(TargetKind::Entity(target_id)),
    })
}

pub(super) fn attack_support_command(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    receiver: u64,
) -> Option<Command> {
    let entity = sim.entities().get(receiver)?;
    let object = sim.interner().object_type(entity.type_ref(), rules)?;
    let heals = crate::sim::combat::combat_weapon::get_weapon(
        entity,
        object,
        0,
        sim.entities(),
        rules,
        sim.interner(),
    )
    .is_some_and(|weapon| weapon.damage < 0);
    let target = Some(TargetKind::Entity(receiver));
    Some(if heals {
        Command::Guard {
            entity_id: receiver,
            target,
        }
    } else {
        Command::MegaMission {
            entity_id: receiver,
            mission: crate::sim::mission::MissionType::Guard,
            target,
            destination: None,
        }
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn healer_terrain_key_order(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    receiver: u64,
    terrain: u64,
    modifier: OrderModifier,
    force_move_key: bool,
) -> Option<Command> {
    let key_action = object_key_action_with(
        sim,
        control,
        rules,
        receiver,
        terrain,
        None,
        modifier,
        force_move_key,
    )?;
    (key_action != ObjectKeyAction::ToggleSelect
        && healer_supports_over_terrain(sim, control, rules, receiver, terrain))
    .then(|| attack_support_command(sim, rules, receiver))
    .flatten()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app::input) enum ObjectKeyAction {

    ToggleSelect,

    GuardArea,

    Move,

    NoMove,
}

pub(in crate::app::input) fn object_key_action(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    object: u64,
    target: Option<u64>,
    modifier: OrderModifier,
    force_move_key: bool,
) -> Option<ObjectKeyAction> {
    object_key_action_with(
        sim,
        &sim.control_projection(),
        rules,
        actor_id,
        object,
        target,
        modifier,
        force_move_key,
    )
}

pub(super) fn object_key_action_with(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    object: u64,
    target: Option<u64>,
    modifier: OrderModifier,
    force_move_key: bool,
) -> Option<ObjectKeyAction> {
    let actor = sim.entities().get(actor_id)?;
    if actor.berserk.is_active() || actor.is_warped_out() {
        return None;
    }
    let human = control.can_order(actor.owner());
    let alt = matches!(
        modifier,
        OrderModifier::ForceMove | OrderModifier::GuardArea
    ) || (modifier == OrderModifier::AttackMove && force_move_key);
    let action = if modifier == OrderModifier::Shift {
        (human && !actor.is_mission_only()).then_some(ObjectKeyAction::ToggleSelect)
    } else if modifier == OrderModifier::GuardArea
        && target.is_some()
        && guard_area_admitted(sim, control, rules, actor_id, target)
    {
        Some(ObjectKeyAction::GuardArea)
    } else {
        (alt && human && sim.local_techno_controllable_with(control, actor_id, rules))
            .then_some(ObjectKeyAction::Move)
    }?;
    Some(
        match shrouded_object_action(sim, control, rules, actor_id, object) {
            Some(crate::sim::world::MoveAction::Move) => ObjectKeyAction::Move,
            Some(_) => ObjectKeyAction::NoMove,
            None => action,
        },
    )
}

pub(in crate::app::input) fn terrain_forced(modifier: OrderModifier) -> bool {
    matches!(
        modifier,
        OrderModifier::ForceFire | OrderModifier::GuardArea
    )
}

pub(super) fn object_key_target(
    object: HoverObject,
    hover: Option<&HoverTargetKindWithId>,
) -> Option<(u64, Option<u64>)> {
    match object {
        HoverObject::Terrain(id) => Some((id, None)),
        HoverObject::Techno(_) => hover
            .filter(|target| target.kind != HoverTargetKind::HiddenEnemy)
            .map(|target| (target.stable_id, Some(target.stable_id))),
    }
}

pub(super) fn guard_area_admitted(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    target_id: Option<u64>,
) -> bool {
    let Some(actor) = sim.entities().get(actor_id) else {
        return false;
    };
    if actor.berserk.is_active()
        || !control.can_order(actor.owner())
        || !sim.local_techno_controllable_with(control, actor_id, rules)
    {
        return false;
    }
    match target_id {

        Some(target_id) => {
            actor.category() != EntityCategory::Aircraft
                && sim.entities().get(target_id).is_some_and(|target| {
                    crate::map::houses::is_allied_with(
                        sim.house_alliances().as_map(),
                        sim.interner().resolve(actor.owner()),
                        sim.interner().resolve(target.owner()),
                    )
                })
        }
        None => sim.local_techno_is_active_with(control, actor_id, rules),
    }
}

pub(in crate::app::input) fn cell_guard_area_action(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    viewer: Option<InternedId>,
    cell: (u16, u16),
) -> bool {
    cell_guard_area_action_with(
        sim,
        &sim.control_projection(),
        rules,
        actor_id,
        viewer,
        cell,
    )
}

pub(super) fn cell_guard_area_action_with(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    viewer: Option<InternedId>,
    cell: (u16, u16),
) -> bool {
    let Some(actor) = sim.entities().get(actor_id) else {
        return false;
    };
    let rewritten = if actor.category() == EntityCategory::Structure {
        sim.interner()
            .object_type(actor.type_ref(), rules)
            .is_some_and(|object| object.has_rally_line())
    } else {
        viewer.is_some_and(|viewer| {
            sim.foot_cell_shroud_action(viewer, actor_id, cell, rules)
                .is_some()
        })
    };
    !rewritten && guard_area_admitted(sim, control, rules, actor_id, None)
}

pub(super) fn move_click_command(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    order_mode: OrderMode,
    entity_id: u64,
    destination: TargetKind,
) -> Command {
    let attack_move =
        order_mode == OrderMode::AttackMove && entity_can_attack_move(sim, Some(rules), entity_id);
    match destination {
        _ if attack_move => Command::AttackMove {
            entity_id,
            target: None,
            destination: Some(destination),
        },
        TargetKind::Cell(target_rx, target_ry) => Command::Move {
            entity_id,
            target_rx,
            target_ry,
        },
        TargetKind::Entity(target_id) => Command::MoveToObject {
            entity_id,
            target_id,
        },
    }
}

pub(super) fn object_click_payload(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    order_mode: OrderMode,
    attacker_id: u64,
    target_id: u64,
) -> Option<Command> {
    let actor = sim.entities().get(attacker_id)?;

    if attacker_id == target_id
        && matches!(
            actor.category(),
            EntityCategory::Infantry | EntityCategory::Unit
        )
    {
        return None;
    }

    if actor.category() != EntityCategory::Structure
        && !sim.local_techno_is_active(attacker_id, rules)
    {
        return None;
    }
    Some(match order_mode {
        OrderMode::AttackMove if entity_can_attack_move(sim, Some(rules), attacker_id) => {
            Command::AttackMove {
                entity_id: attacker_id,
                target: Some(TargetKind::Entity(target_id)),
                destination: None,
            }
        }
        _ => Command::Attack {
            attacker_id,
            target_id,
        },
    })
}

#[cfg(test)]
pub(super) fn object_attack_click_command(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    overlay_registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    issuing_house: InternedId,
    order_mode: OrderMode,
    modifier: OrderModifier,
    force_move_key: bool,
    attacker_id: u64,
    target_id: u64,
) -> Option<Command> {
    object_attack_click_command_with(
        sim,
        &sim.control_projection(),
        rules,
        overlay_registry,
        issuing_house,
        order_mode,
        modifier,
        force_move_key,
        matches!(
            modifier,
            OrderModifier::ForceFire | OrderModifier::AttackMove | OrderModifier::GuardArea
        ),
        attacker_id,
        target_id,
    )
}

pub(super) fn object_attack_click_command_with(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    overlay_registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    issuing_house: InternedId,
    order_mode: OrderMode,
    modifier: OrderModifier,
    force_move_key: bool,
    force_fire_key: bool,
    attacker_id: u64,
    target_id: u64,
) -> Option<Command> {
    let move_near = |action| {
        let destination = crate::app::input::commands::object_move_destination_with(
            sim,
            control,
            rules,
            issuing_house,
            attacker_id,
            target_id,
            action,
            force_move_key,
        )?;
        Some(move_click_command(
            sim,
            rules,
            order_mode,
            attacker_id,
            destination,
        ))
    };

    let key_action = object_key_action_with(
        sim,
        control,
        rules,
        attacker_id,
        target_id,
        Some(target_id),
        modifier,
        force_move_key,
    );
    if key_action == Some(ObjectKeyAction::ToggleSelect) {
        return None;
    }

    if target_id == attacker_id
        && healer_guards_itself(
            sim,
            control,
            rules,
            attacker_id,
            ctrl_forces_attack_rung(modifier, key_action),
        )
    {
        return object_guard_command(sim, control, rules, attacker_id, target_id);
    }
    match key_action {
        Some(ObjectKeyAction::GuardArea) => {
            return object_guard_command(sim, control, rules, attacker_id, target_id);
        }
        Some(ObjectKeyAction::NoMove) => {
            return move_near(crate::sim::world::MoveAction::NoMove);
        }
        Some(_) => return move_near(crate::sim::world::MoveAction::Move),
        None => {}
    }

    let forced = matches!(
        modifier,
        OrderModifier::ForceFire | OrderModifier::GuardArea
    );

    match attack_action_with(
        sim,
        control,
        rules,
        attacker_id,
        &TargetKind::Entity(target_id),
        forced,
        Some(overlay_registry),
    ) {

        AttackAction::Attack
            if ares_ivan_grinds(sim, rules, attacker_id, target_id, force_fire_key) =>
        {
            return sim
                .local_techno_controllable_with(control, attacker_id, rules)
                .then_some(Command::MegaMission {
                    entity_id: attacker_id,
                    mission: crate::sim::mission::MissionType::Eaten,
                    target: None,
                    destination: Some(TargetKind::Entity(target_id)),
                });
        }

        AttackAction::Attack if ivan_cannot_bomb(sim, rules, attacker_id, target_id) => {
            return None;
        }
        AttackAction::Attack => {}
        AttackAction::NoMove => {
            return move_near(crate::sim::world::MoveAction::NoMove);
        }
        AttackAction::Move => return move_near(crate::sim::world::MoveAction::Move),
        AttackAction::AttackSupport => return attack_support_command(sim, rules, attacker_id),
        AttackAction::Select
        | AttackAction::None
        | AttackAction::Rally
        | AttackAction::GuardArea => {
            return None;
        }
    }
    match infantry_attack_action_with(sim, control, rules, attacker_id, target_id) {
        Some(InfantryAttackAction::NoMove) => {
            return move_near(crate::sim::world::MoveAction::NoMove);
        }
        Some(InfantryAttackAction::Select) => return None,

        Some(InfantryAttackAction::Infiltrate) => {
            return Some(Command::CaptureBuilding {
                engineer_id: attacker_id,
                target_building_id: target_id,
            });
        }
        Some(InfantryAttackAction::Sabotage) => {
            return Some(Command::PlantC4 {
                attacker_id,
                target_building_id: target_id,
            });
        }
        _ => {}
    }
    object_click_payload(sim, rules, order_mode, attacker_id, target_id)
}

pub(super) fn cell_harvest_order(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    viewer: InternedId,
    receiver: u64,
    cell: (u16, u16),
    shift: bool,
) -> Option<Command> {
    let query = crate::sim::world::CellActionQuery {
        mouse_over: false,
        shift,
    };
    (sim.cell_move_action_with(control, viewer, receiver, cell, query, rules)
        == Ok(crate::sim::world::MoveAction::Harvest))
    .then(|| {
        Command::clicked_mission(
            receiver,
            crate::sim::mission::MissionType::Harvest,
            TargetKind::Cell(cell.0, cell.1),
        )
    })
}

pub(super) fn push_move_flash(
    queued: &mut Vec<CommandEnvelope>,
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    owner_id: InternedId,
    execute_tick: u64,
    current_objects: &[u64],
    receiver: u64,
    cell: (u16, u16),
    shift: bool,
) {
    if current_objects.first() != Some(&receiver) {
        return;
    }
    let flashes = sim
        .cell_click_flashes_move_with(control, owner_id, receiver, cell, shift, rules)
        .unwrap_or_else(|cause| {
            log::warn!("MoveFlash click input: {cause}");
            false
        });
    if flashes {
        queued.push(CommandEnvelope::new(
            owner_id,
            execute_tick,
            Command::MoveFlash {
                rx: cell.0,
                ry: cell.1,
            },
        ));
    }
}
