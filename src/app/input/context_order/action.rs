use super::{ObjectKeyAction, context_actor_viewer, object_key_action_with, shot_is_illegal};
use crate::map::entities::EntityCategory;
use crate::sim::combat::TargetKind;
use crate::sim::command::Command;
use crate::sim::intern::InternedId;
use crate::sim::world::ControlProjection;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OrderModifier {

    Normal,

    ForceFire,

    ForceMove,

    AttackMove,

    GuardArea,

    Shift,
}

pub(crate) fn resolve_order_modifiers(ctrl: bool, shift: bool, alt: bool) -> OrderModifier {
    if ctrl && shift {
        OrderModifier::AttackMove
    } else if ctrl && alt {
        OrderModifier::GuardArea
    } else if ctrl {
        OrderModifier::ForceFire
    } else if shift {
        OrderModifier::Shift
    } else if alt {
        OrderModifier::ForceMove
    } else {
        OrderModifier::Normal
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AttackAction {
    None,
    Select,
    Attack,
    NoMove,
    Rally,

    Move,

    GuardArea,

    AttackSupport,
}

pub(super) fn object_attack_is_admitted(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    target_id: u64,
) -> bool {
    use crate::sim::combat::combat_weapon;

    let Some(actor) = sim.entities().get(actor_id) else {
        return false;
    };
    let Some(target) = sim.entities().get(target_id) else {

        return crate::sim::movement::ground_pose::target_get_coords(
            TargetKind::Entity(target_id),
            sim.entities(),
            sim.voxel_anims(),
            sim.terrain_objects(),
            None,
        )
        .is_some();
    };
    let allied = combat_weapon::is_ally_by_object(
        Some(sim.house_alliances()),
        sim.interner(),
        actor.owner(),
        target.owner(),
    );

    let disguise_admitted =
        rules.general.attack_cursor_on_disguise
            || sim
                .interner()
                .object_type(target.type_ref(), rules)
                .is_some_and(|target_type| target_type.perma_disguise)
            || target.seldom.disguise.as_ref().is_some_and(|disguise| {
                disguise.blink_remaining(sim.session().binary_frame()) != 0
            })
            || !target.is_disguised_to(
                actor.owner(),
                Some(sim.fog()),
                Some(sim.house_alliances()),
                sim.interner(),
            )
            || (target
                .disguise_house(true, sim.session().current_house(), false)
                .is_none()
                && sim.fires_at_terrain(
                    actor_id,
                    &TargetKind::Entity(target_id),
                    rules,
                    Some(rules.overlay_registry()),
                ));
    if !allied && disguise_admitted {
        return true;
    }
    let Some(kind) = sim.interner().object_type(actor.type_ref(), rules) else {
        return false;
    };
    if kind.attacks_friendlies() {
        return true;
    }
    let cells = sim
        .resolved_terrain()
        .map(crate::map::resolved_terrain::NativeCellQuery::isolated);
    let weapon = combat_weapon::select_weapon_against_in_query(
        rules,
        actor,
        kind,
        &combat_weapon::attacker_facts(actor, kind),
        Some(&TargetKind::Entity(target_id)),
        sim.entities(),
        sim.terrain_objects(),
        sim.overlay_grid(),
        sim.session().binary_frame(),
        sim.interner(),
        cells.as_ref(),
        Some(sim.house_alliances()),
    )
    .and_then(|(_, weapon)| weapon);
    let ivan_transport = weapon
        .as_ref()
        .is_some_and(|weapon| weapon.warhead.ivan_bomb)
        && sim
            .interner()
            .object_type(target.type_ref(), rules)
            .is_some_and(|target| target.passengers > 0);
    (kind.attack_cursor_on_friendlies && !ivan_transport)
        || (weapon.as_ref().is_some_and(|weapon| weapon.warhead.sonic)
            && target.category() != EntityCategory::Structure
            && target.parasite.is_infested())
}

fn object_target_is_legal(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    target_id: u64,
) -> bool {
    let legal_target = match sim.terrain_objects().get(target_id) {
        Some(terrain) => rules
            .terrain_object_type_case_insensitive(sim.interner().resolve(terrain.type_ref()))
            .is_some_and(|terrain| terrain.legal_target),
        None => sim.entities().get(target_id).is_some_and(|target| {
            sim.interner()
                .object_type_in_category(target.type_ref(), target.category().into(), rules)
                .is_some_and(|kind| kind.legal_target)
        }),
    };
    legal_target
        || sim.fires_at_terrain(
            actor_id,
            &TargetKind::Entity(target_id),
            rules,
            Some(rules.overlay_registry()),
        )
}

pub(crate) fn attack_action(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    target: &TargetKind,
    forced: bool,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> AttackAction {
    attack_action_with(
        sim,
        &sim.control_projection(),
        rules,
        actor_id,
        target,
        forced,
        overlay_registry,
    )
}

pub(in crate::app::input) fn attack_action_with(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    target: &TargetKind,
    forced: bool,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> AttackAction {
    let mut action = base_action(
        sim,
        control,
        rules,
        actor_id,
        target,
        forced,
        overlay_registry,
    );
    let Some(actor) = sim.entities().get(actor_id) else {
        return action;
    };
    let Some(kind) = sim.interner().object_type(actor.type_ref(), rules) else {
        return action;
    };

    if !(kind.engineer && action == AttackAction::Attack)
        && let TargetKind::Entity(target_id) = *target
    {
        if target_id == actor_id && sim.infantry_healer_guards_itself(control, actor_id, rules) {
            return AttackAction::GuardArea;
        }
        if healer_supports_over_terrain(sim, control, rules, actor_id, target_id) {
            return AttackAction::AttackSupport;
        }
    }
    let human = control.can_order(actor.owner());
    let armed = crate::sim::combat::combat_weapon::is_armed(
        actor,
        kind,
        sim.entities(),
        rules,
        sim.interner(),
    );
    let infiltrator = actor.category() == EntityCategory::Infantry && kind.infiltrate;
    let healing_weapon = human
        && matches!(
            actor.category(),
            EntityCategory::Unit | EntityCategory::Infantry
        )
        && crate::sim::combat::combat_weapon::weapon_damage_value(
            actor,
            kind,
            sim.entities(),
            rules,
            sim.interner(),
        ) < 0;
    let healing_unit = actor.category() == EntityCategory::Unit && healing_weapon;

    if action == AttackAction::Attack && healing_unit && matches!(target, TargetKind::Cell(..)) {
        action = AttackAction::AttackSupport;
    }

    if action == AttackAction::Attack
        && actor.category() == EntityCategory::Infantry
        && healing_weapon
        && matches!(target, TargetKind::Cell(..))
    {
        action = AttackAction::GuardArea;
    }

    if healing_unit
        && let TargetKind::Entity(target_id) = *target
        && sim.terrain_objects().get(target_id).is_some()
    {
        action = AttackAction::None;
    }

    if action == AttackAction::Attack
        && actor.category() == EntityCategory::Unit
        && let TargetKind::Entity(target_id) = *target
        && !sim.local_techno_is_active_with(control, actor_id, rules)
    {
        action = if crate::sim::combat::veterancy::is_crusher(actor.veterancy.rank_kind(), kind)
            && sim.object_crushable_by_unit(actor_id, target_id, rules)
        {
            AttackAction::Move
        } else {
            AttackAction::Select
        };
    }

    if action == AttackAction::Attack
        && actor.category() == EntityCategory::Unit
        && kind.is_simple_deployer
        && actor.is_fully_deployed()
        && (!kind.deploy_fire
            || !resolved_unit_in_range(
                sim,
                actor_id,
                target,
                Some(rules),
                sim.resolved_terrain(),
                overlay_registry,
                None,
            ))
    {
        action = AttackAction::NoMove;
    }

    if action == AttackAction::Attack
        && actor.category() == EntityCategory::Infantry
        && human
        && kind.deployer
        && actor.infantry_deploy_doing()
        && (!kind.deploy_fire
            || !resolved_unit_in_range(
                sim,
                actor_id,
                target,
                Some(rules),
                sim.resolved_terrain(),
                overlay_registry,
                None,
            ))
    {
        action = AttackAction::NoMove;
    }

    if action == AttackAction::Attack
        && infiltrator
        && human
        && !armed
        && let TargetKind::Entity(target_id) = *target
        && !sim.infiltrator_building_action_with(control, actor_id, target_id, rules)
    {
        action = AttackAction::None;
    }

    if action == AttackAction::None
        && let TargetKind::Entity(target_id) = *target
    {
        action = if aircraft_cell_attack_under_object(
            sim,
            control,
            rules,
            actor_id,
            target_id,
            overlay_registry,
        ) {
            AttackAction::Attack
        } else if let Some(viewer) = context_actor_viewer(sim, actor.owner()) {
            match sim.foot_object_class_action_with(
                control,
                viewer,
                actor_id,
                target_id,
                crate::sim::world::MoveAction::None,
                rules,
            ) {

                crate::sim::world::MoveAction::None
                | crate::sim::world::MoveAction::Harvest
                | crate::sim::world::MoveAction::EnterTunnel => AttackAction::None,
                crate::sim::world::MoveAction::Move => AttackAction::Move,
                crate::sim::world::MoveAction::NoMove => AttackAction::NoMove,
            }
        } else {
            AttackAction::None
        };
    }

    if action == AttackAction::Attack
        && matches!(
            actor.category(),
            EntityCategory::Unit | EntityCategory::Aircraft
        )
        && target_is_immune(sim, rules, target)
    {
        action = AttackAction::NoMove;
    }
    if actor.category() == EntityCategory::Structure {

        if action == AttackAction::Attack
            && let Some(weapon) = crate::sim::combat::combat_weapon::get_weapon(
                actor,
                kind,
                0,
                sim.entities(),
                rules,
                sim.interner(),
            )
            && (rules
                .weapon_projectile(weapon)
                .is_some_and(|projectile| !projectile.ag)
                || kind.emp_pulse_cannon
                || kind.is_limpet_mine
                || actor.mission.current().known()
                    == Some(crate::sim::mission::MissionType::Selling))
        {
            action = AttackAction::None;
        }
        if action == AttackAction::Attack && target_is_immune(sim, rules, target) {

            action = AttackAction::NoMove;
        }
        if action == AttackAction::None
            && matches!(target, TargetKind::Cell(..))
            && kind.has_rally_line()
            && human
        {

            action = AttackAction::Rally;
        }
    }
    action
}

fn base_action(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    target: &TargetKind,
    forced: bool,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> AttackAction {
    let Some(actor) = sim.entities().get(actor_id) else {
        return AttackAction::None;
    };

    if actor.berserk.is_active() {
        return AttackAction::None;
    }
    let Some(kind) = sim.interner().object_type(actor.type_ref(), rules) else {
        return AttackAction::None;
    };
    let human = control.can_order(actor.owner());
    let armed = crate::sim::combat::combat_weapon::is_armed(
        actor,
        kind,
        sim.entities(),
        rules,
        sim.interner(),
    );
    let infiltrator = actor.category() == EntityCategory::Infantry && kind.infiltrate;
    let admitted = match target {
        TargetKind::Entity(target_id) => {
            human
                && (armed || infiltrator)
                && (forced
                    || (object_attack_is_admitted(sim, rules, actor_id, *target_id)
                        && object_target_is_legal(sim, rules, actor_id, *target_id)))
        }
        TargetKind::Cell(..) => human,
    };

    let selects = |target_id: u64, warp_test: bool| {
        sim.entities().get(target_id).is_some_and(|object| {
            !(armed && human && object.owner() != actor.owner())
                && !(actor.is_mission_only() && actor.seldom.discovery.owned_by_current_house())
                && sim.object_is_selectable(target_id, rules)
                && !object.seldom.selection.is_selected()
                && !(warp_test && object.is_warped_out())
        })
    };

    let warping = if rules.npatch_fixes() {
        actor.is_warped_out() || actor.is_warping_in()
    } else {
        actor.is_warped_out() || (actor.is_warping_in() && matches!(target, TargetKind::Cell(..)))
    };
    let mut action = if warping {
        match *target {
            TargetKind::Entity(target_id) if selects(target_id, false) => AttackAction::Select,
            _ => AttackAction::None,
        }
    } else if admitted
        && (sim.local_techno_controllable_with(control, actor_id, rules)
            || resolved_unit_in_range(
                sim,
                actor_id,
                target,
                Some(rules),
                sim.resolved_terrain(),
                overlay_registry,
                Some(target),
            ))
        && (forced || !shot_is_illegal(sim, rules, actor_id, target))

        && !kind.no_manual_fire()
    {
        AttackAction::Attack
    } else if let TargetKind::Entity(target_id) = *target
        && selects(target_id, true)
    {
        AttackAction::Select
    } else {
        AttackAction::None
    };
    if action != AttackAction::None
        && let TargetKind::Entity(target_id) = *target
        && let Some(shrouded) = shrouded_object_action(sim, control, rules, actor_id, target_id)
    {
        action = match shrouded {
            crate::sim::world::MoveAction::Move => AttackAction::Move,
            crate::sim::world::MoveAction::NoMove => AttackAction::NoMove,
            crate::sim::world::MoveAction::None
            | crate::sim::world::MoveAction::Harvest
            | crate::sim::world::MoveAction::EnterTunnel => AttackAction::None,
        };
    }
    action
}

pub(super) fn shrouded_object_action(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    object: u64,
) -> Option<crate::sim::world::MoveAction> {
    let player = sim.session().current_house()?;
    let shrouded = sim.foot_object_shroud_action(player, actor_id, object, rules)?;
    let viewer = context_actor_viewer(sim, sim.entities().get(actor_id)?.owner())?;
    Some(sim.foot_object_class_action_with(control, viewer, actor_id, object, shrouded, rules))
}

pub(in crate::app::input) fn infantry_arm_attacks(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    target_id: u64,
    modifier: OrderModifier,
    force_move_key: bool,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> bool {
    infantry_arm_attacks_with(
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

pub(super) fn infantry_arm_attacks_with(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    target_id: u64,
    modifier: OrderModifier,
    force_move_key: bool,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> bool {
    object_key_action_with(
        sim,
        control,
        rules,
        actor_id,
        target_id,
        Some(target_id),
        modifier,
        force_move_key,
    )
    .is_none()
        && base_action(
            sim,
            control,
            rules,
            actor_id,
            &TargetKind::Entity(target_id),
            false,
            overlay_registry,
        ) == AttackAction::Attack
}

fn aircraft_cell_attack_under_object(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    target_id: u64,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> bool {
    let Some(actor) = sim
        .entities()
        .get(actor_id)
        .filter(|actor| actor.category() == EntityCategory::Aircraft)
    else {
        return false;
    };
    let Some(cell) = sim.object_coords_cell(target_id) else {
        return false;
    };
    let Some(viewer) = context_actor_viewer(sim, actor.owner()) else {
        return false;
    };
    sim.clicked_cell_is_shrouded(viewer, cell) == Ok(false)
        && sim.cell_attack_rung_admits_with(control, actor_id, cell, rules, overlay_registry)
        && attack_action_with(
            sim,
            control,
            rules,
            actor_id,
            &TargetKind::Cell(cell.0, cell.1),
            true,
            overlay_registry,
        ) == AttackAction::Attack
}

pub(in crate::app::input) fn object_action_answers_friendly(
    sim: &crate::sim::world::Simulation,
    selected: &[u64],
    actor_id: u64,
    target_id: u64,
) -> bool {
    sim.entities().get(actor_id).is_some_and(|actor| {
        actor.category() != EntityCategory::Aircraft || selected != [target_id]
    })
}

pub(super) fn target_is_immune(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    target: &TargetKind,
) -> bool {
    let TargetKind::Entity(id) = *target else {
        return false;
    };
    if let Some(target) = sim.entities().get(id) {
        return sim
            .interner()
            .object_type(target.type_ref(), rules)
            .is_some_and(|target| target.immune);
    }
    sim.terrain_objects()
        .get(id)
        .and_then(|terrain| {
            rules.terrain_object_type_case_insensitive(sim.interner().resolve(terrain.type_ref()))
        })
        .is_some_and(|terrain| terrain.immune)
}

pub(crate) fn armed_action(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    target: &TargetKind,
    forced: bool,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> Option<AttackAction> {
    armed_action_with(
        sim,
        &sim.control_projection(),
        rules,
        actor_id,
        target,
        forced,
        overlay_registry,
    )
}

pub(super) fn armed_action_with(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    target: &TargetKind,
    forced: bool,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> Option<AttackAction> {
    let actor = sim.entities().get(actor_id)?;
    let object = sim.interner().object_type(actor.type_ref(), rules)?;
    let armed = match target {
        TargetKind::Cell(..) => crate::sim::combat::combat_weapon::current_weapon(
            actor,
            object,
            sim.entities(),
            rules,
            sim.interner(),
        )
        .is_some(),
        TargetKind::Entity(_) => crate::sim::combat::combat_weapon::is_armed(
            actor,
            object,
            sim.entities(),
            rules,
            sim.interner(),
        ),
    };
    armed.then(|| {
        attack_action_with(
            sim,
            control,
            rules,
            actor_id,
            target,
            forced,
            overlay_registry,
        )
    })
}

pub(crate) fn resolved_unit_in_range(
    sim: &crate::sim::world::Simulation,
    actor_id: u64,
    target: &TargetKind,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    selection_target: Option<&TargetKind>,
) -> bool {
    let Some(rules) = rules else {
        return true;
    };
    if let Some(terrain) = terrain {
        let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
        return crate::sim::combat::can_fire_at_target_in_query(
            sim.entities(),
            sim.terrain_objects(),
            sim.overlay_grid(),
            sim.session().binary_frame(),
            rules,
            sim.interner(),
            actor_id,
            target,
            &cells,
            Some(sim.house_alliances()),
            &crate::sim::combat::line_of_fire::LineOfFireInputs {
                overlay_grid: sim.overlay_grid(),
                overlay_registry,
                alliances: Some(sim.house_alliances()),
                buildings: Some(crate::sim::combat::line_of_fire::CellBuildings::of(
                    sim.occupancy(),
                    sim.entities(),
                )),
            },
            selection_target,
        );
    }

    let Some(actor) = sim.entities().get(actor_id) else {
        return false;
    };
    let Some(object) = sim.interner().object_type(actor.type_ref(), rules) else {
        return false;
    };
    let Some((index, _)) = crate::sim::combat::combat_weapon::select_weapon_against_in_query(
        rules,
        actor,
        object,
        &crate::sim::combat::combat_weapon::attacker_facts(actor, object),
        selection_target,
        sim.entities(),
        sim.terrain_objects(),
        sim.overlay_grid(),
        sim.session().binary_frame(),
        sim.interner(),
        None,
        Some(sim.house_alliances()),
    ) else {
        return false;
    };
    let Some(weapon) = crate::sim::combat::combat_weapon::get_weapon(
        actor,
        object,
        index,
        sim.entities(),
        rules,
        sim.interner(),
    ) else {
        return false;
    };
    let techno = match *target {
        TargetKind::Entity(id) => sim.entities().get(id),
        TargetKind::Cell(..) => None,
    };
    let target = match techno {
        Some(entity) => crate::sim::combat::MaplessTarget::Techno(entity),
        None => match crate::sim::movement::ground_pose::target_get_coords(
            *target,
            sim.entities(),
            sim.voxel_anims(),
            sim.terrain_objects(),
            None,
        ) {
            Some(point) => crate::sim::combat::MaplessTarget::Point(point),
            None => return false,
        },
    };
    crate::sim::combat::mapless_in_range(
        actor,
        target,
        weapon,
        rules,
        sim.interner(),
        Some(sim.entities()),
    )
}

pub(super) struct AttackDispatch {
    pub(super) receivers: std::collections::BTreeSet<u64>,
    pub(super) commands: Vec<Command>,
    pub(super) consumed: bool,
    pub(super) select_fallback: bool,

    pub(super) selects: bool,
}

fn heal_arm_keys(
    key_action: Option<ObjectKeyAction>,
    modifier: OrderModifier,
    force_move_key: bool,
    shroud_moves: bool,
) -> crate::sim::world::HealArmKeys {
    crate::sim::world::HealArmKeys {
        force_move: matches!(
            modifier,
            OrderModifier::ForceMove | OrderModifier::GuardArea
        ) || (modifier == OrderModifier::AttackMove && force_move_key),
        guard_area: key_action == Some(ObjectKeyAction::GuardArea),
        moves: key_action == Some(ObjectKeyAction::Move) || shroud_moves,
    }
}

pub(in crate::app::input) fn ctrl_forces_attack_rung(
    modifier: OrderModifier,
    key_action: Option<ObjectKeyAction>,
) -> bool {
    key_action.is_none()
        && matches!(
            modifier,
            OrderModifier::ForceFire | OrderModifier::GuardArea
        )
}

pub(in crate::app::input) fn healer_guards_itself(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    actor: u64,
    forced: bool,
) -> bool {
    attack_action_with(
        sim,
        control,
        rules,
        actor,
        &TargetKind::Entity(actor),
        forced,
        None,
    ) == AttackAction::GuardArea
}

pub(in crate::app::input) fn healer_supports_over_terrain(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    actor: u64,
    terrain: u64,
) -> bool {
    sim.terrain_objects().get(terrain).is_some()
        && sim.entities().get(actor).is_some_and(|entity| {
            sim.infantry_heal_action_with(
                control,
                actor,
                terrain,
                entity.owner(),
                Default::default(),
                rules,
            ) == Some(crate::sim::world::InfantryHealAction::AttackSupport)
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::app::input) enum HealerAction {

    Unit(crate::sim::world::UnitRepairAction),

    Infantry(crate::sim::world::InfantryHealAction),
}

pub(in crate::app::input) fn healer_object_action(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    actor: u64,
    target: u64,
    issuing_house: InternedId,
    modifier: OrderModifier,
    force_move_key: bool,
) -> Option<HealerAction> {
    healer_object_action_with(
        sim,
        &sim.control_projection(),
        rules,
        actor,
        target,
        issuing_house,
        modifier,
        force_move_key,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn healer_object_action_with(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    actor: u64,
    target: u64,
    issuing_house: InternedId,
    modifier: OrderModifier,
    force_move_key: bool,
) -> Option<HealerAction> {
    let key_action = object_key_action_with(
        sim,
        control,
        rules,
        actor,
        target,
        Some(target),
        modifier,
        force_move_key,
    );

    let shroud_moves = key_action.is_none()
        && base_action(
            sim,
            control,
            rules,
            actor,
            &TargetKind::Entity(target),
            ctrl_forces_attack_rung(modifier, key_action),
            None,
        ) == AttackAction::Move;
    let keys = heal_arm_keys(key_action, modifier, force_move_key, shroud_moves);
    if sim.entities().get(actor)?.category() != EntityCategory::Infantry {
        return sim
            .unit_repair_action_with(control, actor, target, issuing_house, keys, rules)
            .map(HealerAction::Unit);
    }

    let action =
        sim.infantry_heal_action_with(control, actor, target, issuing_house, keys, rules)?;
    (!infantry_rows_precede_heal_arm(
        sim,
        control,
        rules,
        actor,
        target,
        modifier,
        force_move_key,
        ctrl_forces_attack_rung(modifier, key_action),
    ))
    .then_some(HealerAction::Infantry(action))
}

#[allow(clippy::too_many_arguments)]
fn infantry_rows_precede_heal_arm(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    actor: u64,
    target: u64,
    modifier: OrderModifier,
    force_move_key: bool,
    forced: bool,
) -> bool {
    let Some(entity) = sim.entities().get(actor) else {
        return false;
    };
    let engineer = sim
        .interner()
        .object_type(entity.type_ref(), rules)
        .is_some_and(|object| object.engineer);
    (engineer
        && (!super::disarm_bomb_engineers(sim, rules, &[actor], target, entity.owner()).is_empty()
            || sim
                .engineer_building_action_with(control, actor, target, rules)
                .is_some()
            || base_action(
                sim,
                control,
                rules,
                actor,
                &TargetKind::Entity(target),
                forced,
                None,
            ) == AttackAction::Attack))
        || super::infantry_garrisons_with(
            sim,
            control,
            rules,
            actor,
            target,
            modifier,
            force_move_key,
        )
}
