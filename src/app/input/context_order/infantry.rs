use super::{
    AttackAction, LeftRelease, OrderModifier, attack_action, attack_action_with,
    infantry_arm_attacks_with, left_release, target_is_immune,
};
use crate::app::input::entity_pick::HoverTargetKindWithId;
use crate::app::types::HoverTargetKind;
use crate::map::entities::EntityCategory;
use crate::sim::combat::TargetKind;
use crate::sim::command::Command;
use crate::sim::intern::InternedId;
use crate::sim::world::ControlProjection;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app::input) enum InfantryAttackAction {
    Attack,
    Sabotage,
    WeaponDemolish,
    AirStrike,
    Select,
    Infiltrate,
    NoMove,
}

pub(in crate::app::input) fn infantry_attack_action(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    target_id: u64,
) -> Option<InfantryAttackAction> {
    infantry_attack_action_with(sim, &sim.control_projection(), rules, actor_id, target_id)
}

pub(super) fn infantry_attack_action_with(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    target_id: u64,
) -> Option<InfantryAttackAction> {
    use crate::sim::combat::combat_weapon;
    let actor = sim.entities().get(actor_id)?;
    if actor.category() != EntityCategory::Infantry {
        return None;
    }
    let object = sim.interner().object_type(actor.type_ref(), rules)?;

    if object.engineer {
        return Some(InfantryAttackAction::NoMove);
    }

    let target = sim.entities().get(target_id);
    if target.is_none() && sim.terrain_objects().get(target_id).is_none() {
        return None;
    }
    if let Some(target) = target {
        let hover = HoverTargetKindWithId {
            stable_id: target_id,
            kind: if target.category() == EntityCategory::Structure {
                HoverTargetKind::EnemyStructure
            } else {
                HoverTargetKind::EnemyUnit
            },
        };
        if let Some(c4) = infantry_c4_action_with(sim, control, rules, actor_id, &hover, true) {
            return Some(match c4 {
                InfantryC4Action::Sabotage => InfantryAttackAction::Sabotage,
                InfantryC4Action::Attack => InfantryAttackAction::Attack,
            });
        }
    }
    let cells = sim
        .resolved_terrain()
        .map(crate::map::resolved_terrain::NativeCellQuery::isolated);
    let (_, weapon) = combat_weapon::select_weapon_against_in_query(
        rules,
        actor,
        object,
        &combat_weapon::attacker_facts(actor, object),
        Some(&TargetKind::Entity(target_id)),
        sim.entities(),
        sim.terrain_objects(),
        sim.overlay_grid(),
        sim.session().binary_frame(),
        sim.interner(),
        cells.as_ref(),
        Some(sim.house_alliances()),
    )?;
    let weapon = weapon?.weapon;
    if weapon.sabotage_cursor {
        return Some(
            if target.is_some_and(|target| {
                target.category() == EntityCategory::Unit
                    && target.bunker.link().installed_in().is_some()
            }) {
                InfantryAttackAction::Select
            } else {
                InfantryAttackAction::WeaponDemolish
            },
        );
    }

    if weapon.mig_attack_cursor {
        #[cfg(feature = "phobos")]
        let air_strike = target.is_some_and(|target| {
            sim.interner()
                .object_type(target.type_ref(), rules)
                .is_some_and(|object| {
                    let building = target.category() == EntityCategory::Structure;
                    object.allows_airstrike(building) && !(building && object.invisible_in_game)
                })
        });
        #[cfg(not(feature = "phobos"))]
        let air_strike = target.is_some_and(|target| {
            target.category() == EntityCategory::Structure
                && sim
                    .interner()
                    .object_type(target.type_ref(), rules)
                    .is_some_and(|building| building.can_c4 && !building.invisible_in_game)
        });
        return Some(if air_strike {
            InfantryAttackAction::AirStrike
        } else {
            InfantryAttackAction::Attack
        });
    }

    if sim.infiltrator_building_action_with(control, actor_id, target_id, rules) {
        return Some(InfantryAttackAction::Infiltrate);
    }

    if !(object.ivan && control.can_order(actor.owner()))
        && target_is_immune(sim, rules, &TargetKind::Entity(target_id))
    {
        return Some(InfantryAttackAction::NoMove);
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app::input) enum InfantryC4Action {
    Attack,
    Sabotage,
}

pub(in crate::app::input) fn infantry_c4_action(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    hover: &HoverTargetKindWithId,
    admitted_attack: bool,
) -> Option<InfantryC4Action> {
    infantry_c4_action_with(
        sim,
        &sim.control_projection(),
        rules,
        actor_id,
        hover,
        admitted_attack,
    )
}

pub(super) fn infantry_c4_action_with(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    hover: &HoverTargetKindWithId,
    admitted_attack: bool,
) -> Option<InfantryC4Action> {
    if !admitted_attack {
        return None;
    }
    let actor = sim.entities().get(actor_id)?;
    let target = sim.entities().get(hover.stable_id)?;
    if actor.category() != EntityCategory::Infantry
        || target.category() != EntityCategory::Structure
        || !control.can_order(actor.owner())
        || !sim.interner().object_type(actor.type_ref(), rules)?.c4
    {
        return None;
    }
    let building = sim.interner().object_type(target.type_ref(), rules)?;

    if building.is_1x1_with_undeploy() {
        return None;
    }
    Some(if building.can_c4 && !building.invisible_in_game {
        InfantryC4Action::Sabotage
    } else {
        InfantryC4Action::Attack
    })
}

pub(super) fn infiltrator_capture_orders(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    selected: &mut Vec<u64>,
    hover: &HoverTargetKindWithId,
    modifier: OrderModifier,
    force_move_key: bool,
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
        let attacks = infantry_arm_attacks_with(
            sim,
            &control,
            rules,
            id,
            hover.stable_id,
            modifier,
            force_move_key,
            overlay_registry,
        );
        if !attacks
            || infantry_c4_action_with(sim, &control, rules, id, hover, attacks).is_some()
            || sim.can_enter_transport(rules, id, hover.stable_id)
            || !sim.infiltrator_building_action_with(&control, id, hover.stable_id, rules)
        {
            return true;
        }
        consumed = true;

        if sim.local_techno_controllable_with(&control, id, rules) {
            orders.push(Command::CaptureBuilding {
                engineer_id: id,
                target_building_id: hover.stable_id,
            });
        }
        false
    });
    consumed.then_some(orders)
}

pub(super) fn disarm_bomb_engineers(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    selected: &[u64],
    target: u64,
    player: InternedId,
) -> Vec<u64> {
    let bombed = sim
        .entities()
        .get(target)
        .is_some_and(|entity| entity.bomb().is_some());

    if !bombed || !sim.bomb_detachable(target, rules) || !sim.bomb_seen_by(target, player) {
        return Vec::new();
    }
    selected
        .iter()
        .copied()
        .filter(|&id| {
            id != target
                && sim.entities().get(id).is_some_and(|e| {
                    e.category() == EntityCategory::Infantry
                        && sim
                            .interner()
                            .object_type(e.type_ref(), rules)
                            .is_some_and(|o| o.engineer)
                })
        })
        .collect()
}

pub(super) fn cursor_owner(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    selected: &[u64],
    target: u64,
) -> Option<u64> {
    crate::app::input::cursor::select_best_for_action(
        sim,
        selected,
        crate::app::input::cursor::ActionDistanceTarget::Object(target),
        Some(rules),
    )
}

pub(super) fn object_click_release(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    current_objects: &[u64],
    receivers: &[u64],
    target_id: u64,
    overlay_registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    forced: bool,
) -> LeftRelease {
    let Some(best) = cursor_owner(sim, rules, current_objects, target_id)
        .filter(|best| receivers.contains(best))
    else {
        return LeftRelease::Dispatch;
    };
    let mut action = attack_action(
        sim,
        rules,
        best,
        &TargetKind::Entity(target_id),
        forced,
        Some(overlay_registry),
    );
    if action == AttackAction::Attack
        && infantry_attack_action(sim, rules, best, target_id) == Some(InfantryAttackAction::Select)
    {
        action = AttackAction::Select;
    }
    left_release(sim, rules, action.into(), Some(target_id))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum FriendlyIvanAction {

    Bomb,

    Grind,
}

pub(super) fn friendly_ivans(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    selected: &[u64],
    selection_count: usize,
    target: u64,
    force_fire_key: bool,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> Vec<(u64, FriendlyIvanAction)> {
    let bombable = sim.entities().get(target).is_some_and(|entity| {
        let obj = sim.interner().object_type(entity.type_ref(), rules);
        !ivan_bomb_refused(entity, obj)
    });
    let control = sim.control_projection();
    selected
        .iter()
        .copied()
        .filter(|&id| {
            (id != target || selection_count > 1)
                && sim.entities().get(id).is_some_and(|e| {
                    sim.interner()
                        .object_type(e.type_ref(), rules)
                        .is_some_and(|o| o.ivan)
                })
                && attack_action_with(
                    sim,
                    &control,
                    rules,
                    id,
                    &TargetKind::Entity(target),
                    false,
                    overlay_registry,
                ) == AttackAction::Attack
        })
        .filter_map(|id| {
            if ares_ivan_grinds(sim, rules, id, target, force_fire_key) {
                Some((id, FriendlyIvanAction::Grind))
            } else {
                bombable.then_some((id, FriendlyIvanAction::Bomb))
            }
        })
        .collect()
}

pub(in crate::app::input) fn ares_ivan_grinds(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    ivan_id: u64,
    target_id: u64,
    force_fire_key: bool,
) -> bool {
    if !rules.ares() || force_fire_key {
        return false;
    }
    let (Some(ivan), Some(target)) = (sim.entities().get(ivan_id), sim.entities().get(target_id))
    else {
        return false;
    };
    sim.interner()
        .object_type(ivan.type_ref(), rules)
        .is_some_and(|object| object.ivan)
        && target.category() == EntityCategory::Structure
        && sim
            .interner()
            .object_type(target.type_ref(), rules)
            .is_some_and(|object| object.grinding)
        && crate::sim::combat::combat_weapon::is_ally_by_object(
            Some(sim.house_alliances()),
            sim.interner(),
            ivan.owner(),
            target.owner(),
        )
}

pub(crate) fn ivan_bomb_refused(
    target: &crate::sim::game_entity::GameEntity,
    target_obj: Option<&crate::rules::object_type::ObjectType>,
) -> bool {
    target.bomb().is_some() || !target_obj.is_some_and(|o| o.bombable)
}

pub(crate) fn ivan_bomb_object_refused(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    target_id: u64,
) -> bool {
    if let Some(target) = sim.entities().get(target_id) {
        return ivan_bomb_refused(target, sim.interner().object_type(target.type_ref(), rules));
    }
    !sim.terrain_objects().get(target_id).is_some_and(|terrain| {
        rules
            .terrain_object_type_case_insensitive(sim.interner().resolve(terrain.type_ref()))
            .is_some_and(|terrain| terrain.bombable)
    })
}

pub(super) fn ivan_cannot_bomb(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    target_id: u64,
) -> bool {
    let is_ivan = sim
        .entities()
        .get(actor_id)
        .and_then(|e| sim.interner().object_type(e.type_ref(), rules))
        .is_some_and(|o| o.ivan);
    is_ivan && ivan_bomb_object_refused(sim, rules, target_id)
}

pub(super) fn shot_is_illegal(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    target: &TargetKind,
) -> bool {
    let TargetKind::Entity(target_id) = *target else {
        return false;
    };
    let infiltrate_arm = sim
        .entities()
        .get(actor_id)
        .filter(|actor| actor.category() == EntityCategory::Infantry)
        .and_then(|actor| sim.interner().object_type(actor.type_ref(), rules))
        .filter(|infantry| infantry.infiltrate)
        .zip(
            sim.entities()
                .get(target_id)
                .filter(|object| object.category() == EntityCategory::Structure)
                .and_then(|object| sim.interner().object_type(object.type_ref(), rules)),
        )
        .is_some_and(|(infantry, building)| {

            if rules.ares() {
                sim.infiltrate_action(actor_id, target_id, rules)
                    != crate::sim::world::InfiltrateAction::None
            } else {
                (if infantry.agent {
                    building.spyable
                } else {
                    building.capturable
                }) || (infantry.c4 && building.can_c4)
            }
        });
    !infiltrate_arm
        && sim
            .effective_shared_cell_dummy()
            .detached(|| sim.selected_weapon_fire_error(rules, actor_id, *target, true))
            == crate::sim::combat::fire_error::FireError::Illegal
}
