use super::{
    LeftRelease, ReleaseAction, context_actor_viewer, context_owns_actor, left_release,
    move_click_command, object_guard_command,
};
use crate::app::input::entity_pick::HoverTargetKindWithId;
use crate::app::types::OrderMode;
use crate::map::entities::EntityCategory;
use crate::sim::command::Command;
use crate::sim::intern::InternedId;
use crate::sim::world::ControlProjection;

pub(in crate::app::input) fn is_simple_deploy_unit(
    entity: &crate::sim::game_entity::GameEntity,
    object: &crate::rules::object_type::ObjectType,
) -> bool {
    entity.category() == EntityCategory::Unit && object.is_simple_deployer
}

fn self_deploy_is_blocked(
    entity: &crate::sim::game_entity::GameEntity,
    object: &crate::rules::object_type::ObjectType,
) -> bool {
    (entity.category() == EntityCategory::Infantry
        && object.deployer
        && object.undeploy_delay > -1
        && entity
            .infantry_sprite_pose()
            .is_some_and(|(doing, _)| (27..=31).contains(&doing)))
        || (entity.category() == EntityCategory::Unit
            && object.passengers > 0
            && !object.is_simple_deployer
            && entity.bunker.link().installed_in().is_none()
            && !object.no_manual_unload()
            && entity
                .passenger_role()
                .cargo()
                .is_none_or(|cargo| cargo.is_empty()))
}

pub(in crate::app::input) fn self_detonates(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    selected_ids: &[u64],
    target: u64,
) -> bool {

    let exits = |entity: &crate::sim::game_entity::GameEntity| {
        !rules.ares() && (entity.berserk.is_active() || entity.is_warped_out())
    };
    selected_ids == [target]
        && sim.entities().get(target).is_some_and(|entity| {
            matches!(
                entity.category(),
                EntityCategory::Infantry | EntityCategory::Unit
            ) && !exits(entity)
        })
        && sim.bomb_detonate_action(target, rules)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app::input) enum AresDeactivatedAction {
    Detonate,
    Select,
    None,
}

pub(in crate::app::input) fn ares_deactivated_action(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    selected: &[u64],
    actor: u64,
    target: u64,
) -> Option<AresDeactivatedAction> {
    if !rules.ares() {
        return None;
    }
    let actor = sim
        .entities()
        .get(actor)
        .filter(|actor| actor.deactivated.is_offline())?;
    Some(if self_detonates(sim, rules, selected, target) {
        AresDeactivatedAction::Detonate
    } else if sim.entities().get(target).is_some_and(|target| {
        sim.house_alliances()
            .is_allied(sim.interner(), actor.owner(), target.owner())
    }) && sim.object_is_selectable(target, rules)
    {
        AresDeactivatedAction::Select
    } else {
        AresDeactivatedAction::None
    })
}

pub(in crate::app::input) fn ares_emp_deployer_refuses_itself(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    actor: u64,
    target: u64,
) -> bool {
    rules.ares()
        && actor == target
        && sim.entities().get(actor).is_some_and(|entity| {
            entity.category() == EntityCategory::Infantry
                && entity.is_under_emp()
                && sim
                    .interner()
                    .object_type(entity.type_ref(), rules)
                    .is_some_and(|object| object.deployer)
        })
}

pub(super) fn ares_head_hook_selection_click(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    current_objects: &[u64],
    hover: Option<&HoverTargetKindWithId>,
    cell: (u16, u16),
) -> Option<Result<LeftRelease, u64>> {
    use crate::app::input::cursor::ActionDistanceTarget;
    if !rules.ares() {
        return None;
    }
    let target = hover.map_or(ActionDistanceTarget::CellCentre(cell.0, cell.1), |target| {
        ActionDistanceTarget::Object(target.stable_id)
    });
    let best = crate::app::input::cursor::select_best_for_action(
        sim,
        current_objects,
        target,
        Some(rules),
    )?;
    let Some(target) = hover else {
        return sim
            .entities()
            .get(best)
            .is_some_and(|best| best.deactivated.is_offline())
            .then_some(Ok(LeftRelease::Nothing));
    };
    if ares_emp_deployer_refuses_itself(sim, rules, best, target.stable_id) {
        return Some(Ok(LeftRelease::Dispatch));
    }
    Some(
        match ares_deactivated_action(sim, rules, current_objects, best, target.stable_id)? {
            AresDeactivatedAction::Detonate => Err(target.stable_id),
            AresDeactivatedAction::Select => Ok(left_release(
                sim,
                rules,
                ReleaseAction::Select,
                Some(target.stable_id),
            )),
            AresDeactivatedAction::None => Ok(left_release(
                sim,
                rules,
                ReleaseAction::Zero,
                Some(target.stable_id),
            )),
        },
    )
}

pub(in crate::app::input) fn self_click_command(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    local_owner: InternedId,
    selected_ids: &[u64],
    hover: Option<&HoverTargetKindWithId>,
    planning: bool,
) -> Option<Command> {
    let target = hover?;
    if planning_refuses_self(sim, local_owner, selected_ids, target, planning)
        || self_is_warped_out(sim, target)
    {
        return None;
    }

    if rules.ares()
        && sim
            .entities()
            .get(target.stable_id)
            .is_some_and(|entity| entity.deactivated.is_offline())
    {
        return None;
    }
    self_action(sim, rules, local_owner, selected_ids, target)
        .filter(|_| !unit_refuses_deploy(sim, rules, registry, target.stable_id))
}

pub(in crate::app::input) fn self_answers_no_deploy(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    local_owner: InternedId,
    selected_ids: &[u64],
    target: &HoverTargetKindWithId,
    planning: bool,
) -> bool {
    !self_is_warped_out(sim, target)
        && (self_deploy_is_refused(
            sim,
            rules,
            registry,
            local_owner,
            selected_ids,
            target,
            planning,
        ) || (selected_ids == [target.stable_id]
            && sim.entities().get(target.stable_id).is_some_and(|entity| {
                context_owns_actor(sim, entity, local_owner)
                    && sim
                        .interner()
                        .object_type(entity.type_ref(), rules)
                        .is_some_and(|object| {
                            self_deploy_is_blocked(entity, object)
                                || is_simple_deploy_unit(entity, object)
                        })
            })))
}

fn self_is_warped_out(sim: &crate::sim::world::Simulation, target: &HoverTargetKindWithId) -> bool {
    sim.entities()
        .get(target.stable_id)
        .is_some_and(|entity| entity.is_warped_out())
}

pub(super) fn lone_self_foot_release(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    owner: InternedId,
    selected_ids: &[u64],
    target: u64,
    order_mode: OrderMode,
    force_move_key: bool,
) -> Option<(LeftRelease, Option<Command>)> {
    let entity = sim.entities().get(target).filter(|entity| {
        selected_ids == [target]
            && context_owns_actor(sim, entity, owner)
            && matches!(
                entity.category(),
                EntityCategory::Unit | EntityCategory::Infantry
            )
    })?;
    let viewer = context_actor_viewer(sim, entity.owner())?;
    let action = sim.foot_object_class_action(
        viewer,
        target,
        target,
        crate::sim::world::MoveAction::None,
        rules,
    );
    if action == crate::sim::world::MoveAction::None {
        return Some((LeftRelease::Nothing, None));
    }
    Some((
        LeftRelease::Dispatch,
        crate::app::input::commands::object_move_destination(
            sim,
            rules,
            owner,
            target,
            target,
            action,
            force_move_key,
        )
        .map(|destination| move_click_command(sim, rules, order_mode, target, destination)),
    ))
}

pub(super) fn lone_self_healer_guard(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    selected_ids: &[u64],
    target: u64,
) -> Option<Option<Command>> {
    (selected_ids == [target] && sim.infantry_healer_guards_itself(control, target, rules))
        .then(|| object_guard_command(sim, control, rules, target, target))
}

fn self_deploy_is_refused(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    local_owner: InternedId,
    selected_ids: &[u64],
    target: &HoverTargetKindWithId,
    planning: bool,
) -> bool {
    planning_refuses_self(sim, local_owner, selected_ids, target, planning)
        || (unit_refuses_deploy(sim, rules, registry, target.stable_id)
            && self_action(sim, rules, local_owner, selected_ids, target).is_some())
}

fn planning_refuses_self(
    sim: &crate::sim::world::Simulation,
    local_owner: InternedId,
    selected_ids: &[u64],
    target: &HoverTargetKindWithId,
    planning: bool,
) -> bool {
    planning
        && selected_ids == [target.stable_id]
        && sim.entities().get(target.stable_id).is_some_and(|entity| {
            context_owns_actor(sim, entity, local_owner)
                && matches!(
                    entity.category(),
                    EntityCategory::Unit | EntityCategory::Infantry
                )
        })
}

fn unit_refuses_deploy(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    id: u64,
) -> bool {
    sim.entities()
        .get(id)
        .is_some_and(|entity| entity.category() == EntityCategory::Unit)
        && (sim.unit_self_deploy_site_refused(id, rules, registry)
            || !sim.can_deploy_slash_unload(id, rules))
}

fn self_action(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    local_owner: InternedId,
    selected_ids: &[u64],
    target: &HoverTargetKindWithId,
) -> Option<Command> {
    if selected_ids != [target.stable_id] {
        return None;
    }
    let entity = sim
        .entities()
        .get(target.stable_id)
        .filter(|entity| context_owns_actor(sim, entity, local_owner))?;
    let obj = sim.interner().object_type(entity.type_ref(), rules);
    if obj.is_some_and(|object| self_deploy_is_blocked(entity, object)) {
        return None;
    }

    if entity.category() == EntityCategory::Unit && entity.bunker.link().installed_in().is_some() {
        return Some(Command::DeployMcv {
            entity_id: target.stable_id,
        });
    }

    if obj.is_some_and(|object| {
        object.no_manual_unload()
            && match entity.category() {
                EntityCategory::Unit => object.passengers > 0 && !object.is_simple_deployer,
                EntityCategory::Aircraft => true,
                _ => false,
            }
    }) {
        return None;
    }

    if let Some(offered) = sim.gap_generator_self_action(target.stable_id, rules) {
        return offered.then_some(Command::UnloadPassengers {
            transport_id: target.stable_id,
        });
    }

    if sim.ares_tunnel_offers_unload(target.stable_id, rules) {
        return Some(Command::UnloadPassengers {
            transport_id: target.stable_id,
        });
    }
    if let Some(command) =
        super::super::transport_orders::unload_command(sim, entity, obj, Some(local_owner))
    {
        return Some(command);
    }
    if entity.category() == EntityCategory::Structure {

        let command = Command::TogglePrimaryFactory {
            entity_id: target.stable_id,
        };
        return if crate::sim::production::can_select_factory_primary(
            sim.entities(),
            sim.interner(),
            sim.production(),
            rules,
            target.stable_id,
        ) && sim.can_issue_local_command(&command, rules)
        {

            Some(command)
        } else {
            None
        };
    }
    if entity.category() == EntityCategory::Infantry && obj.is_some_and(|o| o.deploy_fire) {
        return Some(Command::ToggleInfantryDeploy {
            entity_id: target.stable_id,
        });
    }

    obj.is_some_and(|o| {
        o.deploys_into.is_some()
            || if entity.category() == EntityCategory::Unit {
                o.is_simple_deployer || o.deploy_fire
            } else {
                o.deployer
            }
    })
    .then_some(Command::DeployMcv {
        entity_id: target.stable_id,
    })
}
