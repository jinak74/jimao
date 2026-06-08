use super::{
    AttackAction, AttackDispatch, BuildingClick, FriendlyIvanAction, InfantryC4Action,
    ObjectKeyAction, OrderModifier, ares_head_hook_selection_click, ares_trench_enter,
    armed_action_with, attack_branch_orders, building_click_orders, building_selection_click,
    cell_guard_area_action_with, cell_harvest_order, cursor_owner, disarm_bomb_engineers,
    engineer_capture_orders, entry_orders, finish_order, friendly_ivans, garrison_entry_orders,
    healer_terrain_key_order, infantry_arm_attacks_with, infantry_c4_action_with,
    infiltrator_capture_orders, locked_move_cells, lone_self_foot_release, lone_self_healer_guard,
    move_click_command, object_action_answers_friendly, object_attack_click_command_with,
    object_click_release, object_key_action_with, object_key_target, projected_order_selection,
    push_move_flash, resolve_order_modifiers, selection_can_attack_move, self_answers_no_deploy,
    self_click_command, self_detonates, terrain_forced, unit_repair_branch_orders,
    vehicle_capture_action,
};
use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::input::commands::preferred_local_owner;
use crate::app::input::dispatch::{
    is_alt_held, is_ctrl_held, is_shift_held, selected_stable_ids_in_order,
};
use crate::app::input::entity_pick::{HoverObject, HoverTargetKindWithId, hover_object_at_point};
use crate::app::match_runtime::sim_host::SimWrite;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::types::{HoverTargetKind, OrderMode};
use crate::audio::sfx::SfxPlayer;
use crate::map::entities::EntityCategory;
use crate::sim::combat::TargetKind;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::intern::InternedId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LeftRelease {

    Dispatch,

    Nothing,

    Select,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReleaseAction {
    Select,
    Zero,
    Other,
}

impl From<AttackAction> for ReleaseAction {
    fn from(action: AttackAction) -> Self {
        match action {
            AttackAction::Select => Self::Select,
            AttackAction::None => Self::Zero,
            AttackAction::Attack
            | AttackAction::NoMove
            | AttackAction::Rally
            | AttackAction::Move
            | AttackAction::GuardArea
            | AttackAction::AttackSupport => Self::Other,
        }
    }
}

pub(super) fn left_release(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    action: ReleaseAction,
    target: Option<u64>,
) -> LeftRelease {
    let selects = match action {
        ReleaseAction::Other => return LeftRelease::Dispatch,
        ReleaseAction::Select => target.is_some(),
        ReleaseAction::Zero => target.is_some_and(|id| {
            sim.object_is_selectable(id, rules)
                && sim
                    .entities()
                    .get(id)
                    .is_some_and(|object| !object.seldom.selection.is_selected())
        }),
    };
    if selects {
        LeftRelease::Select
    } else {
        LeftRelease::Nothing
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HeadRelease {

    Hook(Result<LeftRelease, u64>),
    ToggleSelect,
}

pub(super) fn head_release(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    current_objects: &[u64],
    hover: Option<&HoverTargetKindWithId>,
    cell: (u16, u16),
    shift: Option<ObjectKeyAction>,
) -> Option<HeadRelease> {
    if let Some(release) = ares_head_hook_selection_click(sim, rules, current_objects, hover, cell)
    {
        return Some(HeadRelease::Hook(release));
    }
    let trench = || {
        hover.is_some_and(|target| {
            cursor_owner(sim, rules, current_objects, target.stable_id)
                .is_some_and(|best| ares_trench_enter(sim, rules, best, target.stable_id))
        })
    };
    (shift == Some(ObjectKeyAction::ToggleSelect) && !trench()).then_some(HeadRelease::ToggleSelect)
}

pub(super) fn berserk_selection_click(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    current_objects: &[u64],
    hover: Option<&HoverTargetKindWithId>,
    cell: (u16, u16),
    issuing_house: InternedId,
) -> LeftRelease {
    use crate::app::input::cursor::ActionDistanceTarget;
    let target = hover.map_or(ActionDistanceTarget::CellCentre(cell.0, cell.1), |target| {
        ActionDistanceTarget::Object(target.stable_id)
    });
    let Some((best_id, best)) = crate::app::input::cursor::select_best_for_action(
        sim,
        current_objects,
        target,
        Some(rules),
    )
    .and_then(|id| Some((id, sim.entities().get(id)?))) else {
        return LeftRelease::Dispatch;
    };
    let action_zero = match best.category() {
        EntityCategory::Aircraft => true,
        EntityCategory::Unit => hover.is_none(),
        EntityCategory::Infantry => {
            hover.is_none()
                && sim
                    .interner()
                    .object_type(best.type_ref(), rules)
                    .is_some_and(|object| object.jumpjet)
        }
        EntityCategory::Structure => false,
    };
    let action = if action_zero {
        ReleaseAction::Zero
    } else if hover.is_some_and(|target| {
        use super::HealerAction;
        use crate::sim::world::{InfantryHealAction, UnitRepairAction};
        matches!(
            super::healer_object_action(
                sim,
                rules,
                best_id,
                target.stable_id,
                issuing_house,
                OrderModifier::Normal,
                false,
            ),
            Some(
                HealerAction::Unit(UnitRepairAction::Select)
                    | HealerAction::Infantry(InfantryHealAction::Select)
            )
        )
    }) {
        ReleaseAction::Select
    } else {
        ReleaseAction::Other
    };
    left_release(sim, rules, action, hover.map(|target| target.stable_id))
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum ContextOrderTarget {
    ScreenPoint(f32, f32),
    Radar(crate::render::radar::NativeRadarInputTarget),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ContextClick {

    Consumed,

    Pick,

    Select,
}

pub(crate) fn try_queue_context_order(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    target: ContextOrderTarget,
    select_friendly_clicks: bool,
) -> ContextClick {
    let mut selects = false;
    if queue_context_order(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        sfx_player,
        persistence,
        target,
        select_friendly_clicks,
        &mut selects,
    ) {
        ContextClick::Consumed
    } else if selects {
        ContextClick::Select
    } else {
        ContextClick::Pick
    }
}

fn queue_context_order(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    target: ContextOrderTarget,
    select_friendly_clicks: bool,
    selects: &mut bool,
) -> bool {
    if !match_state.sim_runtime.is_installed() {
        return false;
    }
    let (target_rx, target_ry) = match target {
        ContextOrderTarget::ScreenPoint(x, y) => {
            crate::app::match_runtime::sim_tick::screen_point_to_world_cell(match_state, x, y)
        }
        ContextOrderTarget::Radar(target) => target.cell,
    };
    let world_point = match target {
        ContextOrderTarget::ScreenPoint(x, y) => Some(
            crate::app::match_runtime::sim_tick::screen_point_to_world(&match_state.input, x, y),
        ),
        ContextOrderTarget::Radar(_) => None,
    };

    let mut modifier = resolve_order_modifiers(
        is_ctrl_held(&match_state.input),
        is_shift_held(&match_state.input),
        is_alt_held(&match_state.input),
    );

    let force_move_key = is_alt_held(&match_state.input);

    let force_fire_key = is_ctrl_held(&match_state.input);
    let order_mode = match_state.input.queued_order_mode;
    let Some(owner) = preferred_local_owner(match_state) else {
        return false;
    };
    let owner_id: InternedId = match_state
        .sim_runtime
        .runtime()
        .map(|rt| &rt.simulation)
        .and_then(|s| s.interner().get(&owner))
        .unwrap_or_default();
    let translucent_viewer = match_state.sim_runtime.runtime().and_then(|rt| {
        crate::app::presentation::instances::translucent_fog_viewer(
            platform,
            match_state,
            &rt.simulation,
        )
    });

    let mut queued: Vec<CommandEnvelope> = Vec::new();

    let mut speaker_id: Option<u64> = None;
    let selected_ids = selected_stable_ids_in_order(
        match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
        crate::app::state::active_rules(frontend, match_state),
        &match_state.input.selection_order,
        match_state.input.selection_order_pending,
    );

    let mut rally_announce = false;
    let mut consumed_attack_action = false;
    let mut planning_cell = None;
    let planning = match_state.input.planning.active();

    if let Some(rt) = match_state.sim_runtime.write_sim(SimWrite::Command) {
        let resources = &rt.resources;
        let overlay_registry = resources.rules.overlay_registry();
        let sim = &mut rt.simulation;
        let control = sim.control_projection();
        let execute_tick = sim.session().tick();
        let hover_object = match target {
            ContextOrderTarget::ScreenPoint(..) => {
                let (world_x, world_y) = world_point.expect("tactical input has a world point");
                hover_object_at_point(
                    crate::app::input::entity_pick::PresentedWorld {
                        sim,
                        rules: Some(&resources.rules),
                        unit_motion: Some(&match_state.match_presentation.unit_motion),
                        translucent_viewer,
                    },
                    world_x,
                    world_y,
                    &owner,
                    match_state.sandbox_full_visibility,
                )
            }

            ContextOrderTarget::Radar(target) => target
                .tracker_hit
                .and_then(|id| crate::app::input::entity_pick::hover_object_by_id(sim, id, &owner)),
        };
        let hover = hover_object.and_then(HoverObject::techno);
        let current_objects = projected_order_selection(
            sim,
            Some(&resources.rules),
            &selected_ids,
            hover.as_ref().map(|target| target.stable_id),
        );
        if current_objects.is_empty() {
            return false;
        }
        speaker_id = current_objects.first().copied();

        let selected_ids = sim.click_order_receivers(&current_objects, resources.rules.ares());

        let mut selected_units: Vec<u64> = Vec::new();

        for &sid in &selected_ids {
            let Some(entity) = sim.entities().get(sid) else {
                continue;
            };
            if entity.category() != EntityCategory::Structure {
                selected_units.push(sid);
            }
        }

        let shift_key_action = hover_object
            .and_then(|object| object_key_target(object, hover.as_ref()))
            .filter(|_| modifier == OrderModifier::Shift && !selected_ids.is_empty())
            .and_then(|(object, target)| {
                let owner = cursor_owner(sim, &resources.rules, &current_objects, object)?;
                object_key_action_with(
                    sim,
                    &control,
                    &resources.rules,
                    owner,
                    object,
                    target,
                    modifier,
                    force_move_key,
                )
            });

        let (target_rx, target_ry) = sim.clamped_click_cell((target_rx, target_ry));
        let head = head_release(
            sim,
            &resources.rules,
            &current_objects,
            hover.as_ref(),
            (target_rx, target_ry),
            shift_key_action,
        );
        if head == Some(HeadRelease::ToggleSelect) {
            return false;
        }

        let full_visibility = match_state.sandbox_full_visibility;
        let foot_shrouded = |id: u64| {
            !full_visibility
                && sim
                    .foot_cell_shroud_action(owner_id, id, (target_rx, target_ry), &resources.rules)
                    .is_some()
        };

        if modifier == OrderModifier::AttackMove
            && !selection_can_attack_move(sim, Some(&resources.rules), &current_objects)
        {
            modifier = if force_move_key {
                OrderModifier::ForceMove
            } else {
                OrderModifier::Normal
            };
        }

        if modifier != OrderModifier::Shift
            && hover
                .as_ref()
                .is_some_and(|target| current_objects.as_ref() == [target.stable_id])
        {
            modifier = OrderModifier::Normal;
        }

        let key_modifier = modifier;
        if matches!(
            shift_key_action,
            Some(ObjectKeyAction::Move | ObjectKeyAction::NoMove)
        ) {
            modifier = OrderModifier::ForceMove;
        }
        let shift_click: bool = modifier == OrderModifier::Shift;
        let force_fire: bool = modifier == OrderModifier::ForceFire;
        let force_move: bool = modifier == OrderModifier::ForceMove
            || (modifier == OrderModifier::AttackMove && force_move_key);

        let context_actions_enabled: bool = matches!(
            modifier,
            OrderModifier::Normal | OrderModifier::Shift | OrderModifier::AttackMove
        );

        let order_mode = match modifier {
            OrderModifier::AttackMove => OrderMode::AttackMove,
            _ => order_mode,
        };

        if let Some(HeadRelease::Hook(release)) = head {
            return match release {

                Err(bombed) => {
                    if let Some(record) = sim.encode_detonate_record(bombed) {
                        queued.push(CommandEnvelope::new(
                            owner_id,
                            execute_tick,
                            Command::SynchronizedRecord { record },
                        ));
                    }
                    finish_order(
                        platform,
                        renderer,
                        diag,
                        frontend,
                        match_state,
                        process_assets,
                        sfx_player,
                        persistence,
                        queued,
                        None,
                        rally_announce,
                        None,
                    )
                }

                Ok(LeftRelease::Dispatch) => {
                    if let Some(target) = hover.as_ref() {
                        queued.extend(
                            selected_units
                                .iter()
                                .filter(|&&id| id != target.stable_id)
                                .filter_map(|&id| {
                                    object_attack_click_command_with(
                                        sim,
                                        &control,
                                        &resources.rules,
                                        overlay_registry,
                                        owner_id,
                                        order_mode,
                                        modifier,
                                        force_move_key,
                                        force_fire_key,
                                        id,
                                        target.stable_id,
                                    )
                                })
                                .map(|order| CommandEnvelope::new(owner_id, execute_tick, order)),
                        );
                    }
                    finish_order(
                        platform,
                        renderer,
                        diag,
                        frontend,
                        match_state,
                        process_assets,
                        sfx_player,
                        persistence,
                        queued,
                        speaker_id,
                        rally_announce,
                        None,
                    )
                }
                Ok(LeftRelease::Nothing) => true,
                Ok(LeftRelease::Select) => {
                    *selects = true;
                    false
                }
            };
        }
        if selected_ids.is_empty() {
            return match berserk_selection_click(
                sim,
                &resources.rules,
                &current_objects,
                hover.as_ref(),
                (target_rx, target_ry),
                owner_id,
            ) {
                LeftRelease::Dispatch => finish_order(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    process_assets,
                    sfx_player,
                    persistence,
                    queued,
                    speaker_id,
                    rally_announce,
                    None,
                ),
                LeftRelease::Nothing => true,
                LeftRelease::Select => {
                    *selects = true;
                    false
                }
            };
        }

        let mut selected_ids = selected_ids;
        let repair_dispatch = hover.as_ref().map(|target| {
            unit_repair_branch_orders(
                sim,
                &resources.rules,
                &current_objects,
                &selected_ids,
                target,
                owner_id,
                modifier,
                order_mode,
                force_move_key,
            )
        });
        if let Some(repair_dispatch) = repair_dispatch {
            if repair_dispatch.selects {
                *selects = true;
                return false;
            }
            consumed_attack_action |= repair_dispatch.consumed;
            queued.extend(
                repair_dispatch
                    .commands
                    .into_iter()
                    .map(|payload| CommandEnvelope::new(owner_id, execute_tick, payload)),
            );
            selected_units.retain(|id| !repair_dispatch.receivers.contains(id));
            selected_ids.retain(|id| !repair_dispatch.receivers.contains(id));
            if selected_ids.is_empty() {
                let sent = finish_order(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    process_assets,
                    sfx_player,
                    persistence,
                    queued,
                    speaker_id,
                    rally_announce,
                    None,
                );
                return sent || (consumed_attack_action && !repair_dispatch.select_fallback);
            }
        }

        if modifier != OrderModifier::Shift
            && let Some(target) = hover.as_ref()
        {
            let friendly = matches!(
                target.kind,
                HoverTargetKind::FriendlyUnit | HoverTargetKind::FriendlyStructure
            );
            let engineers = disarm_bomb_engineers(
                sim,
                &resources.rules,
                &selected_units,
                target.stable_id,
                owner_id,
            );
            let dispatched = !engineers.is_empty()
                && (!friendly
                    || cursor_owner(sim, &resources.rules, &selected_ids, target.stable_id)
                        .is_some_and(|best| engineers.contains(&best)));
            if dispatched {
                for &attacker_id in &engineers {
                    queued.push(CommandEnvelope::new(
                        owner_id,
                        execute_tick,
                        Command::Attack {
                            attacker_id,
                            target_id: target.stable_id,
                        },
                    ));
                }
                selected_units.retain(|id| !engineers.contains(id));
                selected_ids.retain(|id| !engineers.contains(id));
                if friendly || selected_units.is_empty() {
                    return finish_order(
                        platform,
                        renderer,
                        diag,
                        frontend,
                        match_state,
                        process_assets,
                        sfx_player,
                        persistence,
                        queued,
                        speaker_id,
                        rally_announce,
                        None,
                    );
                }
            }
        }

        if modifier != OrderModifier::Shift
            && let Some(target) = hover.as_ref()
        {
            if let Some(orders) =
                engineer_capture_orders(sim, &resources.rules, &mut selected_units, target)
            {
                consumed_attack_action = true;
                queued.extend(
                    orders
                        .into_iter()
                        .map(|payload| CommandEnvelope::new(owner_id, execute_tick, payload)),
                );
                let remaining: std::collections::BTreeSet<_> =
                    selected_units.iter().copied().collect();
                selected_ids.retain(|id| {
                    remaining.contains(id)
                        || sim
                            .entities()
                            .get(*id)
                            .is_some_and(|actor| actor.category() == EntityCategory::Structure)
                });
                if selected_ids.is_empty() {
                    return finish_order(
                        platform,
                        renderer,
                        diag,
                        frontend,
                        match_state,
                        process_assets,
                        sfx_player,
                        persistence,
                        queued,
                        speaker_id,
                        rally_announce,
                        None,
                    ) || consumed_attack_action;
                }
            }
        }

        if let Some(target) = hover.as_ref() {
            let mut consumed = false;
            selected_units.retain(|&id| {
                if !vehicle_capture_action(
                    sim,
                    &control,
                    &resources.rules,
                    id,
                    target.stable_id,
                    modifier,
                    force_move_key,
                ) {
                    return true;
                }
                consumed = true;

                if sim.local_techno_controllable_with(&control, id, &resources.rules) {
                    queued.push(CommandEnvelope::new(
                        owner_id,
                        execute_tick,
                        Command::MegaMission {
                            entity_id: id,
                            mission: crate::sim::mission::MissionType::Capture,
                            target: None,
                            destination: Some(TargetKind::Entity(target.stable_id)),
                        },
                    ));
                }
                false
            });
            if consumed {
                consumed_attack_action = true;
                let remaining: std::collections::BTreeSet<_> =
                    selected_units.iter().copied().collect();
                selected_ids.retain(|id| {
                    remaining.contains(id)
                        || sim
                            .entities()
                            .get(*id)
                            .is_some_and(|actor| actor.category() == EntityCategory::Structure)
                });
                if selected_ids.is_empty() {
                    return finish_order(
                        platform,
                        renderer,
                        diag,
                        frontend,
                        match_state,
                        process_assets,
                        sfx_player,
                        persistence,
                        queued,
                        speaker_id,
                        rally_announce,
                        None,
                    ) || consumed_attack_action;
                }
            }
        }

        let hover_terrain = match hover_object {
            Some(HoverObject::Terrain(id)) => Some(id),
            _ => None,
        };
        let terrain_target = hover_terrain.filter(|&terrain| {
            cursor_owner(sim, &resources.rules, &current_objects, terrain).is_none_or(|owner| {
                object_key_action_with(
                    sim,
                    &control,
                    &resources.rules,
                    owner,
                    terrain,
                    None,
                    key_modifier,
                    force_move_key,
                )
                .is_none()
            })
        });

        let object_forced = force_fire || (terrain_target.is_some() && terrain_forced(modifier));
        let attack_target = match (hover_object, terrain_target) {
            (Some(HoverObject::Techno(target)), _) => TargetKind::Entity(target.stable_id),
            (_, Some(id)) => TargetKind::Entity(id),
            _ => TargetKind::Cell(target_rx, target_ry),
        };
        let enemy_object = hover.as_ref().is_some_and(|target| {
            matches!(
                target.kind,
                HoverTargetKind::EnemyUnit | HoverTargetKind::EnemyStructure
            )
        });
        let cell_shot = force_fire && matches!(attack_target, TargetKind::Cell(..));
        let attack_dispatch = if force_fire
            || terrain_target.is_some()
            || (enemy_object && context_actions_enabled)
        {

            let receivers: Vec<u64> = selected_ids
                .iter()
                .copied()
                .filter(|&id| !(cell_shot && foot_shrouded(id)))
                .collect();
            attack_branch_orders(
                sim,
                &resources.rules,
                &receivers,
                attack_target,
                object_forced,
                order_mode,
                overlay_registry,
            )
        } else if let TargetKind::Cell(rx, ry) = attack_target
            && !force_fire
            && modifier != OrderModifier::GuardArea
        {

            let rung: Vec<u64> = selected_ids
                .iter()
                .copied()
                .filter(|&id| {
                    !foot_shrouded(id)
                        && sim.cell_attack_rung_admits_with(
                            &control,
                            id,
                            (rx, ry),
                            &resources.rules,
                            Some(overlay_registry),
                        )
                        && matches!(
                            armed_action_with(
                                sim,
                                &control,
                                &resources.rules,
                                id,
                                &attack_target,
                                true,
                                Some(overlay_registry),
                            ),
                            Some(
                                AttackAction::Attack
                                    | AttackAction::AttackSupport
                                    | AttackAction::GuardArea
                            )
                        )
                })
                .collect();
            attack_branch_orders(
                sim,
                &resources.rules,
                &rung,
                attack_target,
                true,
                order_mode,
                overlay_registry,
            )
        } else {
            AttackDispatch {
                receivers: std::collections::BTreeSet::new(),
                commands: Vec::new(),
                consumed: false,
                select_fallback: false,
                selects: false,
            }
        };
        consumed_attack_action |= attack_dispatch.consumed;
        queued.extend(
            attack_dispatch
                .commands
                .into_iter()
                .map(|command| CommandEnvelope::new(owner_id, execute_tick, command)),
        );
        let attack_receivers = attack_dispatch.receivers;
        let select_fallback = attack_dispatch.select_fallback;
        if let TargetKind::Entity(target_id) = attack_target {
            let receivers: Vec<u64> = attack_receivers.iter().copied().collect();
            match object_click_release(
                sim,
                &resources.rules,
                &current_objects,
                &receivers,
                target_id,
                overlay_registry,
                object_forced,
            ) {
                LeftRelease::Select => {
                    *selects = true;
                    return false;
                }
                LeftRelease::Nothing => return true,
                LeftRelease::Dispatch => {}
            }
        }

        let selected_ids: Vec<_> = selected_ids
            .into_iter()
            .filter(|id| !attack_receivers.contains(id))
            .collect();
        if selected_ids.is_empty() {
            let sent = finish_order(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                sfx_player,
                persistence,
                queued,
                speaker_id,
                rally_announce,
                None,
            );
            return sent || (consumed_attack_action && !select_fallback);
        }
        selected_units.retain(|id| !attack_receivers.contains(id));
        let mobile_count = selected_units.len();
        let structure_selected = selected_ids.iter().any(|&id| {
            sim.entities()
                .get(id)
                .is_some_and(|entity| entity.category() == EntityCategory::Structure)
        });

        if structure_selected && mobile_count > 0 {
            let (orders, announce) = building_click_orders(
                sim,
                &resources.rules,
                &selected_ids,
                owner_id,
                hover.as_ref(),
                hover_terrain,
                (target_rx, target_ry),
                modifier,
                force_move_key,
            );
            queued.extend(
                orders
                    .into_iter()
                    .map(|command| CommandEnvelope::new(owner_id, execute_tick, command)),
            );
            rally_announce |= announce;
        }

        if structure_selected && mobile_count == 0 {
            match building_selection_click(
                sim,
                &resources.rules,
                overlay_registry,
                &current_objects,
                &selected_ids,
                owner_id,
                hover.as_ref(),
                hover_terrain,
                (target_rx, target_ry),
                modifier,
                force_move_key,
            ) {
                BuildingClick::Select => {
                    *selects = true;
                    return false;
                }
                BuildingClick::Nothing => return true,
                BuildingClick::Orders(orders, announce) => {
                    queued.extend(
                        orders
                            .into_iter()
                            .map(|command| CommandEnvelope::new(owner_id, execute_tick, command)),
                    );
                    rally_announce |= announce;
                }
            }
        } else {

            let mut consumed_building_action = false;
            if context_actions_enabled && let Some(target) = hover.as_ref() {
                if let Some(orders) = infiltrator_capture_orders(
                    sim,
                    &resources.rules,
                    Some(overlay_registry),
                    &mut selected_units,
                    target,
                    key_modifier,
                    force_move_key,
                ) {
                    consumed_building_action = true;
                    queued.extend(
                        orders
                            .into_iter()
                            .map(|command| CommandEnvelope::new(owner_id, execute_tick, command)),
                    );
                }
                if consumed_building_action && selected_units.is_empty() {
                    return finish_order(
                        platform,
                        renderer,
                        diag,
                        frontend,
                        match_state,
                        process_assets,
                        sfx_player,
                        persistence,
                        queued,
                        speaker_id,
                        rally_announce,
                        None,
                    );
                }
            }

            let mut consumed_entry_action = false;
            if (context_actions_enabled || force_move || force_fire)
                && let Some(target) = hover.as_ref()
                && let Some(orders) = entry_orders(
                    sim,
                    &resources.rules,
                    &current_objects,
                    &mut selected_units,
                    target,
                    key_modifier,
                    force_move_key,
                    Some(overlay_registry),
                )
            {
                consumed_building_action = true;
                consumed_entry_action = true;
                queued.extend(
                    orders
                        .into_iter()
                        .map(|command| CommandEnvelope::new(owner_id, execute_tick, command)),
                );
                if selected_units.is_empty() {
                    return finish_order(
                        platform,
                        renderer,
                        diag,
                        frontend,
                        match_state,
                        process_assets,
                        sfx_player,
                        persistence,
                        queued,
                        speaker_id,
                        rally_announce,
                        None,
                    );
                }
            }

            if let Some(target) = hover.as_ref() {
                let orders = garrison_entry_orders(
                    sim,
                    &resources.rules,
                    &selected_units,
                    target.stable_id,
                    key_modifier,
                    force_move_key,
                );
                if !orders.is_empty() {
                    selected_units.retain(|&id| {
                        !orders.iter().any(|order| {
                            matches!(order, Command::CaptureBuilding { engineer_id, .. } if *engineer_id == id)
                        })
                    });
                    queued.extend(
                        orders
                            .into_iter()
                            .map(|command| CommandEnvelope::new(owner_id, execute_tick, command)),
                    );
                    if !force_move || selected_units.is_empty() {
                        return finish_order(
                            platform,
                            renderer,
                            diag,
                            frontend,
                            match_state,
                            process_assets,
                            sfx_player,
                            persistence,
                            queued,
                            speaker_id,
                            rally_announce,
                            None,
                        );
                    }
                }
            }

            if context_actions_enabled && let Some(target) = hover.as_ref() {
                let c4_attackers: Vec<_> = selected_units
                    .iter()
                    .copied()
                    .filter(|&id| {
                        let attacks = infantry_arm_attacks_with(
                            sim,
                            &control,
                            &resources.rules,
                            id,
                            target.stable_id,
                            key_modifier,
                            force_move_key,
                            Some(overlay_registry),
                        );
                        infantry_c4_action_with(
                            sim,
                            &control,
                            &resources.rules,
                            id,
                            target,
                            attacks,
                        ) == Some(InfantryC4Action::Sabotage)
                    })
                    .collect();
                if !c4_attackers.is_empty() {
                    for attacker_id in c4_attackers {
                        queued.push(CommandEnvelope::new(
                            owner_id,
                            execute_tick,
                            Command::PlantC4 {
                                attacker_id,
                                target_building_id: target.stable_id,
                            },
                        ));
                    }
                    return finish_order(
                        platform,
                        renderer,
                        diag,
                        frontend,
                        match_state,
                        process_assets,
                        sfx_player,
                        persistence,
                        queued,
                        speaker_id,
                        rally_announce,
                        None,
                    );
                }
            }

            let clicked_friendly = hover.as_ref().is_some_and(|target| {
                matches!(
                    target.kind,
                    HoverTargetKind::FriendlyUnit | HoverTargetKind::FriendlyStructure
                )
            });

            if context_actions_enabled
                && let Some(target) = hover.as_ref()
                && let Some(order) = lone_self_healer_guard(
                    sim,
                    &control,
                    &resources.rules,
                    &current_objects,
                    target.stable_id,
                )
            {
                queued
                    .extend(order.map(|order| CommandEnvelope::new(owner_id, execute_tick, order)));
                return finish_order(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    process_assets,
                    sfx_player,
                    persistence,
                    queued,
                    speaker_id,
                    rally_announce,
                    None,
                );
            }
            if let Some(target) = hover.as_ref()
                && self_detonates(sim, &resources.rules, &current_objects, target.stable_id)
                && let Some(record) = sim.encode_detonate_record(target.stable_id)
            {
                queued.push(CommandEnvelope::new(
                    owner_id,
                    execute_tick,
                    Command::SynchronizedRecord { record },
                ));
                return finish_order(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    process_assets,
                    sfx_player,
                    persistence,
                    queued,
                    None,
                    rally_announce,
                    None,
                );
            }
            if context_actions_enabled
                && let Some(cmd) = self_click_command(
                    sim,
                    &resources.rules,
                    Some(overlay_registry),
                    owner_id,
                    &current_objects,
                    hover.as_ref(),
                    planning,
                )
            {
                queued.push(CommandEnvelope::new(owner_id, execute_tick, cmd));
                return finish_order(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    process_assets,
                    sfx_player,
                    persistence,
                    queued,
                    speaker_id,
                    rally_announce,
                    None,
                );
            }
            if context_actions_enabled
                && hover.as_ref().is_some_and(|target| {
                    self_answers_no_deploy(
                        sim,
                        &resources.rules,
                        Some(overlay_registry),
                        owner_id,
                        &current_objects,
                        target,
                        planning,
                    )
                })
            {
                return finish_order(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    process_assets,
                    sfx_player,
                    persistence,
                    queued,
                    speaker_id,
                    rally_announce,
                    None,
                );
            }
            if context_actions_enabled
                && let Some(target) = hover.as_ref()
                && let Some(release) = lone_self_foot_release(
                    sim,
                    &resources.rules,
                    owner_id,
                    &current_objects,
                    target.stable_id,
                    order_mode,
                    force_move_key,
                )
            {
                return match release {
                    (LeftRelease::Dispatch, order) => {
                        queued.extend(
                            order.map(|order| CommandEnvelope::new(owner_id, execute_tick, order)),
                        );
                        finish_order(
                            platform,
                            renderer,
                            diag,
                            frontend,
                            match_state,
                            process_assets,
                            sfx_player,
                            persistence,
                            queued,
                            speaker_id,
                            rally_announce,
                            None,
                        )
                    }
                    _ => true,
                };
            }

            if clicked_friendly
                && context_actions_enabled
                && !force_move
                && let Some(target) = hover.as_ref()
            {
                let ivans = friendly_ivans(
                    sim,
                    &resources.rules,
                    &selected_units,
                    current_objects.len(),
                    target.stable_id,
                    force_fire_key,
                    Some(overlay_registry),
                );
                if cursor_owner(sim, &resources.rules, &selected_ids, target.stable_id)
                    .is_some_and(|best| ivans.iter().any(|&(id, _)| id == best))
                {
                    for (id, action) in ivans {
                        let order = match action {
                            FriendlyIvanAction::Bomb => Command::Attack {
                                attacker_id: id,
                                target_id: target.stable_id,
                            },

                            FriendlyIvanAction::Grind => {
                                if !sim.local_techno_controllable_with(
                                    &control,
                                    id,
                                    &resources.rules,
                                ) {
                                    continue;
                                }
                                Command::MegaMission {
                                    entity_id: id,
                                    mission: crate::sim::mission::MissionType::Eaten,
                                    target: None,
                                    destination: Some(TargetKind::Entity(target.stable_id)),
                                }
                            }
                        };
                        queued.push(CommandEnvelope::new(owner_id, execute_tick, order));
                    }
                    return finish_order(
                        platform,
                        renderer,
                        diag,
                        frontend,
                        match_state,
                        process_assets,
                        sfx_player,
                        persistence,
                        queued,
                        speaker_id,
                        rally_announce,
                        None,
                    );
                }
            }

            let friendly_unit_action = clicked_friendly
                && hover.as_ref().is_some_and(|target| {
                    cursor_owner(sim, &resources.rules, &current_objects, target.stable_id)
                        .is_some_and(|id| {
                            object_action_answers_friendly(
                                sim,
                                &current_objects,
                                id,
                                target.stable_id,
                            )
                        })
                });
            if select_friendly_clicks
                && clicked_friendly
                && context_actions_enabled
                && (!friendly_unit_action
                    || modifier == OrderModifier::Shift
                    || consumed_building_action
                    || consumed_attack_action)
            {
                return if consumed_building_action || consumed_attack_action {
                    finish_order(
                        platform,
                        renderer,
                        diag,
                        frontend,
                        match_state,
                        process_assets,
                        sfx_player,
                        persistence,
                        queued,
                        speaker_id,
                        rally_announce,
                        None,
                    )
                } else {
                    *selects = !friendly_unit_action;
                    false
                };
            }

            let force_move_object = hover_object
                .and_then(|object| object_key_target(object, hover.as_ref()))
                .filter(|&(object, target)| {

                    (force_move || target.is_none())
                        && cursor_owner(sim, &resources.rules, &current_objects, object)
                            .is_some_and(|owner| {
                                matches!(
                                    object_key_action_with(
                                        sim,
                                        &control,
                                        &resources.rules,
                                        owner,
                                        object,
                                        target,
                                        key_modifier,
                                        force_move_key,
                                    ),
                                    Some(ObjectKeyAction::Move | ObjectKeyAction::NoMove)
                                )
                            })
                });
            let force_move_target = force_move_object.map(|(object, _)| object);
            consumed_attack_action |= force_move_target.is_some();

            let owner_key_refused = |target_id| {
                cursor_owner(sim, &resources.rules, &current_objects, target_id).is_some_and(
                    |owner| {
                        object_key_action_with(
                            sim,
                            &control,
                            &resources.rules,
                            owner,
                            target_id,
                            Some(target_id),
                            key_modifier,
                            force_move_key,
                        )
                        .is_none()
                    },
                )
            };

            let attack_target = hover
                .as_ref()
                .filter(|target| {
                    !force_move
                        && (force_fire
                            || (select_friendly_clicks
                                && friendly_unit_action
                                && matches!(
                                    modifier,
                                    OrderModifier::Normal | OrderModifier::AttackMove
                                ))
                            || modifier == OrderModifier::GuardArea
                            || matches!(
                                target.kind,
                                HoverTargetKind::EnemyUnit | HoverTargetKind::EnemyStructure
                            ))
                        || (force_move
                            && key_modifier != OrderModifier::Shift
                            && force_move_object.is_none()
                            && target.kind != HoverTargetKind::HiddenEnemy
                            && owner_key_refused(target.stable_id))
                })
                .map(|target| target.stable_id);

            if let Some(target_id) = attack_target {

                let release_forced = match modifier {
                    OrderModifier::Normal | OrderModifier::AttackMove => Some(false),
                    OrderModifier::ForceFire => Some(true),
                    OrderModifier::GuardArea => owner_key_refused(target_id).then_some(true),
                    OrderModifier::ForceMove => Some(false),
                    OrderModifier::Shift => None,
                };

                if !consumed_entry_action && let Some(forced) = release_forced {

                    match object_click_release(
                        sim,
                        &resources.rules,
                        &current_objects,
                        &selected_ids,
                        target_id,
                        overlay_registry,
                        forced,
                    ) {
                        LeftRelease::Select => {
                            *selects = true;
                            return false;
                        }
                        LeftRelease::Nothing => return true,
                        LeftRelease::Dispatch => {}
                    }
                }

                consumed_attack_action = true;
            }
            if attack_target.is_none() && force_move_target.is_none() {
                planning_cell = Some((target_rx, target_ry));
            }

            let locked_cells = (!planning
                && attack_target.is_none()
                && force_move_target.is_none()
                && force_move_object.is_none())
            .then(|| {
                locked_move_cells(
                    sim,
                    &match_state.input.formation_locks,
                    &selected_units,
                    (target_rx, target_ry),
                )
            })
            .flatten();
            for stable_id in selected_units {
                let payload = if let Some(target_id) = attack_target {
                    let Some(payload) = object_attack_click_command_with(
                        sim,
                        &control,
                        &resources.rules,
                        overlay_registry,
                        owner_id,
                        order_mode,
                        modifier,
                        force_move_key,
                        force_fire_key,
                        stable_id,
                        target_id,
                    ) else {
                        continue;
                    };
                    payload
                } else if let Some(order) = hover_terrain.and_then(|terrain| {
                    healer_terrain_key_order(
                        sim,
                        &control,
                        &resources.rules,
                        stable_id,
                        terrain,
                        key_modifier,
                        force_move_key,
                    )
                }) {

                    order
                } else if let Some((_, Some(target_id))) = force_move_object
                    && key_modifier != OrderModifier::Shift
                {

                    let Some(payload) = object_attack_click_command_with(
                        sim,
                        &control,
                        &resources.rules,
                        overlay_registry,
                        owner_id,
                        order_mode,
                        key_modifier,
                        force_move_key,
                        force_fire_key,
                        stable_id,
                        target_id,
                    ) else {
                        continue;
                    };
                    payload
                } else if modifier == OrderModifier::GuardArea
                    && force_move_target.is_none()
                    && cell_guard_area_action_with(
                        sim,
                        &control,
                        &resources.rules,
                        stable_id,
                        Some(owner_id),
                        (target_rx, target_ry),
                    )
                {

                    Command::Guard {
                        entity_id: stable_id,
                        target: Some(TargetKind::Cell(target_rx, target_ry)),
                    }
                } else if force_move_target.is_none()
                    && let Some(order) = cell_harvest_order(
                        sim,
                        &control,
                        &resources.rules,
                        owner_id,
                        stable_id,
                        (target_rx, target_ry),
                        shift_click,
                    )
                {

                    order
                } else if force_fire && !foot_shrouded(stable_id) {

                    push_move_flash(
                        &mut queued,
                        sim,
                        &control,
                        &resources.rules,
                        owner_id,
                        execute_tick,
                        &current_objects,
                        stable_id,
                        (target_rx, target_ry),
                        shift_click,
                    );
                    let Some(goal) = crate::app::input::commands::ordinary_cell_move_goal_with(
                        sim,
                        &control,
                        &resources.rules,
                        owner_id,
                        stable_id,
                        (target_rx, target_ry),
                        shift_click,
                    ) else {
                        continue;
                    };
                    Command::Move {
                        entity_id: stable_id,
                        target_rx: goal.0,
                        target_ry: goal.1,
                    }
                } else {
                    match order_mode {
                        OrderMode::Move | OrderMode::AttackMove => {
                            if force_move_target.is_none() {
                                push_move_flash(
                                    &mut queued,
                                    sim,
                                    &control,
                                    &resources.rules,
                                    owner_id,
                                    execute_tick,
                                    &current_objects,
                                    stable_id,
                                    (target_rx, target_ry),
                                    shift_click,
                                );
                            }
                            let destination = match force_move_object {
                                Some((object, target)) => {

                                    let action = match object_key_action_with(
                                        sim,
                                        &control,
                                        &resources.rules,
                                        stable_id,
                                        object,
                                        target,
                                        key_modifier,
                                        force_move_key,
                                    ) {
                                        Some(ObjectKeyAction::NoMove) => {
                                            crate::sim::world::MoveAction::NoMove
                                        }
                                        _ => crate::sim::world::MoveAction::Move,
                                    };
                                    crate::app::input::commands::object_move_destination_with(
                                        sim,
                                        &control,
                                        &resources.rules,
                                        owner_id,
                                        stable_id,
                                        object,
                                        action,
                                        force_move_key,
                                    )
                                }
                                None => crate::app::input::commands::ordinary_cell_move_goal_with(
                                    sim,
                                    &control,
                                    &resources.rules,
                                    owner_id,
                                    stable_id,
                                    locked_cells
                                        .as_ref()
                                        .and_then(|cells| cells.get(&stable_id))
                                        .copied()
                                        .unwrap_or((target_rx, target_ry)),
                                    shift_click,
                                )
                                .map(|(rx, ry)| TargetKind::Cell(rx, ry)),
                            };
                            let Some(destination) = destination else {
                                continue;
                            };
                            move_click_command(
                                sim,
                                &resources.rules,
                                order_mode,
                                stable_id,
                                destination,
                            )
                        }
                    }
                };
                queued.push(CommandEnvelope::new(owner_id, execute_tick, payload));
            }
        }
    }

    finish_order(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        sfx_player,
        persistence,
        queued,
        speaker_id,
        rally_announce,
        planning_cell,
    ) || consumed_attack_action
}
