use super::{
    AttackAction, AttackDispatch, HealerAction, InfantryAttackAction, OrderModifier,
    armed_action_with, attack_action_with, attack_support_command, context_actor_viewer,
    context_order_receiver, cursor_owner, entity_can_attack_move, guard_area_admitted,
    healer_object_action_with, infantry_attack_action_with, ivan_cannot_bomb, move_click_command,
    object_click_payload, object_guard_command,
};
use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::input::dispatch::selected_stable_ids_in_order;
use crate::app::input::entity_pick::HoverTargetKindWithId;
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
use crate::sim::world::ControlProjection;

pub(super) fn unit_repair_branch_orders(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    current_objects: &[u64],
    receivers: &[u64],
    target: &HoverTargetKindWithId,
    issuing_house: InternedId,
    modifier: OrderModifier,
    order_mode: OrderMode,
    force_move_key: bool,
) -> AttackDispatch {
    use crate::sim::world::{InfantryHealAction, UnitRepairAction};
    let mut output = AttackDispatch {
        receivers: Default::default(),
        commands: Vec::new(),
        consumed: false,
        select_fallback: false,
        selects: false,
    };
    if modifier == OrderModifier::Shift
        || current_objects == [target.stable_id]
        || target.kind == HoverTargetKind::HiddenEnemy
    {
        return output;
    }
    let friendly = matches!(
        target.kind,
        HoverTargetKind::FriendlyUnit | HoverTargetKind::FriendlyStructure
    );
    let control = sim.control_projection();
    let heal_action = |id| {
        healer_object_action_with(
            sim,
            &control,
            rules,
            id,
            target.stable_id,
            issuing_house,
            modifier,
            force_move_key,
        )
    };
    let owner_action =
        cursor_owner(sim, rules, current_objects, target.stable_id).and_then(heal_action);

    if owner_action == Some(HealerAction::Infantry(InfantryHealAction::Select)) {
        output.selects = true;
        return output;
    }

    if friendly
        && matches!(modifier, OrderModifier::Normal | OrderModifier::AttackMove)
        && !matches!(
            owner_action,
            Some(
                HealerAction::Unit(UnitRepairAction::Repair)
                    | HealerAction::Infantry(InfantryHealAction::Heal { .. })
            )
        )
    {
        return output;
    }
    for &id in receivers {
        let Some(action) = heal_action(id) else {
            continue;
        };
        output.receivers.insert(id);
        let payload = match action {
            HealerAction::Unit(UnitRepairAction::Select)
            | HealerAction::Infantry(InfantryHealAction::Select) => {
                output.select_fallback = true;
                continue;
            }
            HealerAction::Infantry(InfantryHealAction::AttackSupport) => {
                output.consumed = true;
                let Some(command) = attack_support_command(sim, rules, id) else {
                    continue;
                };
                command
            }

            HealerAction::Unit(UnitRepairAction::Repair)
            | HealerAction::Infantry(InfantryHealAction::Heal { .. }) => {
                output.consumed = true;

                let Some(command) =
                    object_click_payload(sim, rules, order_mode, id, target.stable_id)
                else {
                    continue;
                };
                command
            }
            HealerAction::Unit(UnitRepairAction::Move) => {
                output.consumed = true;
                let Some(destination) = crate::app::input::commands::object_move_destination_with(
                    sim,
                    &control,
                    rules,
                    issuing_house,
                    id,
                    target.stable_id,
                    crate::sim::world::MoveAction::NoMove,
                    force_move_key,
                ) else {
                    continue;
                };
                move_click_command(sim, rules, order_mode, id, destination)
            }
        };
        output.commands.push(payload);
    }
    output
}

pub(super) fn attack_branch_orders(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    selected_ids: &[u64],
    attack_target: TargetKind,
    force_fire: bool,
    order_mode: OrderMode,
    overlay_registry: &crate::rules::overlay_types::OverlayTypeRegistry,
) -> AttackDispatch {
    let mut consumed_attack_action = false;
    let mut queued = Vec::new();
    let mut attack_receivers = std::collections::BTreeSet::new();
    let mut select_fallback = false;

    let terrain =
        matches!(attack_target, TargetKind::Entity(id) if sim.terrain_objects().get(id).is_some());
    let control = sim.control_projection();
    for &id in selected_ids {
        let is_structure = sim
            .entities()
            .get(id)
            .is_some_and(|entity| entity.category() == EntityCategory::Structure);
        if !(force_fire || is_structure || terrain) {
            continue;
        }
        let action = if terrain {
            Some(attack_action_with(
                sim,
                &control,
                rules,
                id,
                &attack_target,
                force_fire,
                Some(overlay_registry),
            ))
        } else {
            armed_action_with(
                sim,
                &control,
                rules,
                id,
                &attack_target,
                force_fire,
                Some(overlay_registry),
            )
        };
        let Some(action) = action else {
            continue;
        };
        if action == AttackAction::Rally {
            continue;
        }

        if action == AttackAction::Attack
            && let TargetKind::Entity(target_id) = attack_target
            && ivan_cannot_bomb(sim, rules, id, target_id)
        {
            attack_receivers.insert(id);
            consumed_attack_action = true;
            continue;
        }
        if action == AttackAction::None && matches!(attack_target, TargetKind::Cell(..)) {

            continue;
        }
        attack_receivers.insert(id);

        if let Some(move_action) = match action {
            AttackAction::NoMove => Some(crate::sim::world::MoveAction::NoMove),
            AttackAction::Move => Some(crate::sim::world::MoveAction::Move),
            _ => None,
        } && !is_structure
            && let TargetKind::Entity(target_id) = attack_target
        {
            consumed_attack_action = true;
            queued.extend(move_near_object(
                sim,
                &control,
                rules,
                order_mode,
                id,
                target_id,
                move_action,
            ));
            continue;
        }
        match action {

            AttackAction::AttackSupport if matches!(attack_target, TargetKind::Entity(_)) => {
                consumed_attack_action = true;
                queued.extend(attack_support_command(sim, rules, id));
            }
            AttackAction::None
            | AttackAction::NoMove
            | AttackAction::Move
            | AttackAction::AttackSupport => consumed_attack_action = true,
            AttackAction::Rally => unreachable!("rally remains with its existing receiver"),
            AttackAction::Select => select_fallback = true,
            AttackAction::GuardArea => {
                consumed_attack_action = true;

                if matches!(attack_target, TargetKind::Cell(..))
                    && guard_area_admitted(sim, &control, rules, id, None)
                {
                    queued.push(Command::Guard {
                        entity_id: id,
                        target: Some(attack_target),
                    });
                } else if let TargetKind::Entity(target_id) = attack_target {

                    queued.extend(object_guard_command(sim, &control, rules, id, target_id));
                }
            }
            AttackAction::Attack => {
                consumed_attack_action = true;
                let payload = match attack_target {

                    TargetKind::Cell(target_rx, target_ry)
                        if order_mode == OrderMode::AttackMove
                            && entity_can_attack_move(sim, Some(rules), id) =>
                    {
                        Command::AttackMove {
                            entity_id: id,
                            target: Some(TargetKind::Cell(target_rx, target_ry)),
                            destination: None,
                        }
                    }
                    TargetKind::Cell(target_rx, target_ry) => Command::ForceAttackCell {
                        attacker_id: id,
                        target_rx,
                        target_ry,
                    },
                    TargetKind::Entity(target_id) => {
                        match infantry_attack_action_with(sim, &control, rules, id, target_id) {
                            Some(InfantryAttackAction::NoMove) => {
                                let Some(command) = move_near_object(
                                    sim,
                                    &control,
                                    rules,
                                    order_mode,
                                    id,
                                    target_id,
                                    crate::sim::world::MoveAction::NoMove,
                                ) else {
                                    continue;
                                };
                                command
                            }
                            Some(InfantryAttackAction::Infiltrate) => Command::CaptureBuilding {
                                engineer_id: id,
                                target_building_id: target_id,
                            },
                            Some(InfantryAttackAction::Sabotage) => Command::PlantC4 {
                                attacker_id: id,
                                target_building_id: target_id,
                            },
                            Some(InfantryAttackAction::Select) => {
                                select_fallback = true;
                                continue;
                            }
                            _ => {
                                let Some(command) =
                                    object_click_payload(sim, rules, order_mode, id, target_id)
                                else {
                                    continue;
                                };
                                command
                            }
                        }
                    }
                };
                queued.push(payload);
            }
        }
    }
    AttackDispatch {
        receivers: attack_receivers,
        commands: queued,
        consumed: consumed_attack_action,
        select_fallback,
        selects: false,
    }
}

fn move_near_object(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    order_mode: OrderMode,
    id: u64,
    target_id: u64,
    action: crate::sim::world::MoveAction,
) -> Option<Command> {
    let viewer = context_actor_viewer(sim, sim.entities().get(id)?.owner())?;
    let destination = crate::app::input::commands::object_move_destination_with(
        sim, control, rules, viewer, id, target_id, action, false,
    )?;
    Some(move_click_command(sim, rules, order_mode, id, destination))
}

pub(super) fn order_voice_key(command: &Command) -> Option<&'static str> {
    match command {
        Command::Move { .. } | Command::MoveToObject { .. } | Command::AttackMove { .. } => {
            Some("VoiceMove")
        }
        Command::Attack { .. } | Command::ForceAttackCell { .. } => Some("VoiceAttack"),
        Command::MegaMission {
            mission: crate::sim::mission::MissionType::Harvest,
            ..
        } => Some("VoiceHarvest"),
        Command::MegaMission {
            mission: crate::sim::mission::MissionType::Enter,
            ..
        } => Some("VoiceEnter"),

        Command::MegaMission {
            mission: crate::sim::mission::MissionType::Eaten,
            ..
        } => Some("VoiceSpecialAttack"),
        Command::CaptureBuilding { .. }
        | Command::MegaMission {
            mission: crate::sim::mission::MissionType::Capture,
            ..
        } => Some("VoiceCapture"),

        Command::PlantC4 { .. } | Command::Guard { .. } => Some("VoiceSpecialAttack"),

        Command::DeployMcv { .. }
        | Command::ToggleInfantryDeploy { .. }
        | Command::UnloadPassengers { .. } => Some("VoiceDeploy"),
        _ => None,
    }
}

pub(super) fn command_actor_id(command: &Command) -> Option<u64> {
    match command {
        Command::Move { entity_id, .. }
        | Command::MegaMission { entity_id, .. }
        | Command::MoveToObject { entity_id, .. }
        | Command::AttackMove { entity_id, .. }
        | Command::Guard { entity_id, .. }
        | Command::ToggleInfantryDeploy { entity_id }
        | Command::DeployMcv { entity_id }
        | Command::UndeployBuilding { entity_id }

        | Command::SellBuilding { entity_id }
        | Command::ArchiveObject { entity_id, .. }
        | Command::Stop { entity_id } => Some(*entity_id),
        Command::Attack { attacker_id, .. }
        | Command::ForceAttackCell { attacker_id, .. }
        | Command::PlantC4 { attacker_id, .. } => Some(*attacker_id),
        Command::CaptureBuilding { engineer_id, .. } => Some(*engineer_id),
        Command::UnloadPassengers { transport_id } => Some(*transport_id),
        Command::EjectBunker { bunker_id } => Some(*bunker_id),
        Command::SetRally { producer_ids, .. } if producer_ids.len() == 1 => Some(producer_ids[0]),
        _ => None,
    }
}

pub(super) fn restore_selection_dispatch_order(queued: &mut [CommandEnvelope], selected: &[u64]) {
    if queued.iter().any(|envelope| {
        command_actor_id(&envelope.payload).is_none()
            && !matches!(envelope.payload, Command::MoveFlash { .. })
    }) {
        return;
    }
    let positions: std::collections::HashMap<_, _> = selected
        .iter()
        .enumerate()
        .map(|(index, &id)| (id, index))
        .collect();
    queued.sort_by_key(|envelope| match envelope.payload {
        Command::MoveFlash { .. } => (0, false),
        _ => (
            command_actor_id(&envelope.payload)
                .and_then(|id| positions.get(&id).copied())
                .unwrap_or(usize::MAX),
            true,
        ),
    });
}

fn emit_resolved_order_voice(
    match_state: &mut MatchState,
    speaker_id: u64,
    queued: &[CommandEnvelope],
) {
    let Some(envelope) = queued
        .iter()
        .find(|env| command_actor_id(&env.payload) == Some(speaker_id))
    else {
        return;
    };
    let Some(voice_field) = order_voice_key(&envelope.payload) else {
        return;
    };

    let target = match &envelope.payload {
        Command::Attack { target_id, .. } => Some(TargetKind::Entity(*target_id)),
        Command::ForceAttackCell {
            target_rx,
            target_ry,
            ..
        } => Some(TargetKind::Cell(*target_rx, *target_ry)),
        _ => None,
    };
    emit_entity_order_voice(match_state, speaker_id, voice_field, target);
}

fn emit_entity_order_voice(
    match_state: &mut MatchState,
    speaker_id: u64,
    voice_field: &str,
    target: Option<TargetKind>,
) {
    if voice_field == "VoiceDeploy" {
        if let Some(runtime) = match_state.sim_runtime.write_sim(SimWrite::Command)
            && let Some(event) = crate::app::match_runtime::sound_dispatch::deploy_order_voice_event(
                &mut runtime.simulation,
                &runtime.resources.rules,
                speaker_id,
                match_state.input.selection_voice_enabled,
            )
        {
            match_state.match_audio.sound_events.push(event);
        }
        return;
    }
    if voice_field == "VoiceSpecialAttack" {
        if let Some(runtime) = match_state.sim_runtime.write_sim(SimWrite::Command)
            && let Some(event) =
                crate::app::match_runtime::sound_dispatch::default_order_voice_event(
                    &mut runtime.simulation,
                    &runtime.resources.rules,
                    speaker_id,
                    match_state.input.selection_voice_enabled,
                )
        {
            match_state.match_audio.sound_events.push(event);
        }
        return;
    }
    let Some(runtime) = match_state.sim_runtime.write_sim(SimWrite::Command) else {
        return;
    };
    let Some(id) = runtime.simulation.order_voice_request(
        &runtime.resources.rules,
        speaker_id,
        voice_field,
        target,
        match_state.input.selection_voice_enabled,
    ) else {
        return;
    };

    let event = if voice_field == "VoiceAttack" {
        crate::audio::events::GameSoundEvent::UnitAttackOrder {
            speaker_id,
            sound_id: runtime.resources.rules.sound_name(id),
        }
    } else {
        crate::audio::events::GameSoundEvent::UnitMoveOrder {
            speaker_id,
            sound_id: runtime.resources.rules.sound_name(id),
        }
    };
    match_state.match_audio.sound_events.push(event);
}

pub(super) fn finish_order(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    mut queued: Vec<CommandEnvelope>,
    speaker_id: Option<u64>,
    rally_announce: bool,
    clicked_cell: Option<(u16, u16)>,
) -> bool {
    let planning = match_state.input.planning.active();
    if let Some(runtime) = match_state.sim_runtime.runtime() {
        let proposed = !queued.is_empty();
        let sim = &runtime.simulation;
        retain_context_orders(sim, &runtime.resources.rules, &mut queued);
        if sim.session().has_custom_control_grants() {
            let Some(primary) = sim.control_projection().local_command_house() else {
                return false;
            };
            for order in &mut queued {
                order.owner = primary;
            }
        }
        if proposed && queued.is_empty() {
            return true;
        }
    }
    let sim = match_state.sim_runtime.runtime().map(|rt| &rt.simulation);
    let mut selected = selected_stable_ids_in_order(
        sim,
        crate::app::state::active_rules(frontend, match_state),
        &match_state.input.selection_order,
        match_state.input.selection_order_pending,
    );
    if let Some(sim) = sim {
        let control = sim.control_projection();
        selected.retain(|&actor| context_order_receiver(sim, &control, actor));
    }
    restore_selection_dispatch_order(&mut queued, &selected);
    let admitted = if planning {
        crate::app::input::planning_mode::queue_orders(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            persistence,
            &selected,
            queued,
            clicked_cell,
        )
    } else {

        let (encoded, feedback): (Vec<_>, Vec<_>) =
            if let Some(sim) = match_state.sim_runtime.runtime().map(|rt| &rt.simulation) {
                queued
                    .into_iter()
                    .filter_map(|envelope| {
                        crate::app::input::commands::encode_ordinary_local_command(
                            sim,
                            envelope.clone(),
                        )
                        .map(|encoded| (encoded, envelope))
                    })
                    .unzip()
            } else {
                (queued.clone(), queued)
            };
        let mut accepted = true;
        if !encoded.is_empty() {
            if let Some(sim) = match_state
                .sim_runtime
                .write_sim(SimWrite::Command)
                .map(|rt| &mut rt.simulation)
            {
                accepted = sim.issue_local_commands(encoded);
            }
            if accepted {

                crate::app::input::guard_zone::cancel_for_commands(
                    &mut match_state.input,
                    &feedback,
                );
                if let Some(speaker_id) = speaker_id {
                    emit_resolved_order_voice(match_state, speaker_id, &feedback);
                }
            }
        }
        if !accepted {
            super::super::messages::post_command_backpressure(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                sfx_player,
                persistence,
            );
        }
        accepted
    };

    if admitted && rally_announce {
        crate::app::input::dispatch::push_local_eva(
            &mut match_state.match_audio,
            crate::app::match_runtime::eva_producers::EVA_NEW_RALLY_POINT_ESTABLISHED,
        );
    }

    if admitted
        && let Some(frame) = match_state
            .sim_runtime
            .runtime()
            .map(|rt| rt.simulation.session().binary_frame())
    {
        match_state
            .match_presentation
            .target_lines
            .start_timer(frame);
    }
    true
}

pub(super) fn retain_context_orders(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    queued: &mut Vec<CommandEnvelope>,
) {
    let control = sim.control_projection();
    queued.retain(|order| sim.can_issue_local_command_with(&control, &order.payload, rules));
}
