use super::selected_stable_ids_in_order;
use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::input::commands::{preferred_command_owner, schedule_command};
use crate::app::match_runtime::sim_host::SimWrite;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::audio::sfx::SfxPlayer;
use crate::map::entities::EntityCategory;
use crate::sim::command::Command;
use crate::sim::world::ControlProjection;

pub(super) fn queue_stop_for_selected(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
) {
    let sim = match_state.sim_runtime.runtime().map(|rt| &rt.simulation);
    let selected_ids = selected_stable_ids_in_order(
        sim,
        crate::app::state::active_rules(frontend, match_state),
        &match_state.input.selection_order,
        match_state.input.selection_order_pending,
    );
    let qualifies = match (sim, crate::app::state::active_rules(frontend, match_state)) {
        (Some(sim), Some(rules)) => {
            let control = sim.control_projection();
            selected_ids
                .iter()
                .any(|&id| stop_qualifies(sim, &control, rules, id))
        }
        _ => false,
    };
    if qualifies && match_state.input.planning.active() {
        crate::app::input::planning_mode::refuse_clicked_event(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            persistence,
            crate::app::input::planning_mode::PlanningRefusal::Stop,
            1,
        );
        return;
    }
    if !super::commands::selection_input_has_capacity(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        sfx_player,
        persistence,
        selected_ids.len(),
    ) {
        return;
    }

    crate::app::input::ferry::stop_selected(&mut match_state.input, &selected_ids);
    crate::app::input::guard_zone::stop_selected(&mut match_state.input, &selected_ids);
    let Some(runtime) = match_state.sim_runtime.write_sim(SimWrite::Command) else {
        return;
    };
    for sound in queue_stop_orders(
        &mut runtime.simulation,
        &runtime.resources.rules,
        selected_ids,
    ) {
        match_state.match_audio.sound_events.push(sound);
    }
}

fn stop_qualifies(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    id: u64,
) -> bool {
    (sim.local_techno_controllable_with(control, id, rules)
        || sim.local_techno_is_active_with(control, id, rules))
        && !(rules.ares()
            && sim
                .entities()
                .get(id)
                .is_some_and(|entity| entity.berserk.is_active()))
}

pub(super) fn queue_stop_orders(
    sim: &mut crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    mut selected: Vec<u64>,
) -> Vec<crate::audio::events::GameSoundEvent> {
    if selected.is_empty() {
        return Vec::new();
    }
    let control = sim.control_projection();
    let Some(owner) = control.local_command_house() else {
        return Vec::new();
    };
    let owner = sim.interner().resolve(owner).to_owned();

    selected.retain(|&id| stop_qualifies(sim, &control, rules, id));
    for entity_id in selected {
        let payload = Command::Stop { entity_id };
        if super::commands::schedule_command_in_sim(sim, &owner, payload).is_none() {

            return Vec::new();
        }
    }
    rules
        .general
        .stop_sound
        .as_deref()
        .map_or_else(Vec::new, |sound_id| {
            vec![crate::audio::events::GameSoundEvent::UiSound {
                sound_id: rules.sound_name(sound_id),
            }]
        })
}

pub(super) fn queue_guard_for_selected(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
) {
    if match_state.input.planning.active() {
        crate::app::input::planning_mode::refuse(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            persistence,
            crate::app::input::planning_mode::PlanningRefusal::Guard,
        );
        return;
    }

    if crate::app::input::guard_zone::try_support_hotkey_pressed(match_state) {
        return;
    }
    let selected = selected_stable_ids_in_order(
        match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
        crate::app::state::active_rules(frontend, match_state),
        &match_state.input.selection_order,
        match_state.input.selection_order_pending,
    );
    if !super::commands::selection_input_has_capacity(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        sfx_player,
        persistence,
        selected.len(),
    ) {
        return;
    }

    crate::app::input::guard_zone::stop_selected(&mut match_state.input, &selected);
    let Some(runtime) = match_state.sim_runtime.write_sim(SimWrite::Command) else {
        return;
    };
    for event in queue_area_guard_orders(
        &mut runtime.simulation,
        &runtime.resources.rules,
        &selected,
        match_state.input.selection_voice_enabled,
    ) {
        match_state.match_audio.sound_events.push(event);
    }
}

pub(super) fn queue_scatter_for_selected(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
) {
    let selected = selected_stable_ids_in_order(
        match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
        crate::app::state::active_rules(frontend, match_state),
        &match_state.input.selection_order,
        match_state.input.selection_order_pending,
    );

    if match_state.input.planning.active() {
        let eligible = match_state.sim_runtime.runtime().is_some_and(|runtime| {
            selected.iter().any(|&id| {
                runtime
                    .simulation
                    .scatter_key_command(id, &runtime.resources.rules)
                    .is_some()
            })
        });
        if eligible {
            crate::app::input::planning_mode::refuse_clicked_event(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                persistence,
                crate::app::input::planning_mode::PlanningRefusal::Scatter,
                1,
            );
        }
        return;
    }
    if !super::commands::selection_input_has_capacity(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        sfx_player,
        persistence,
        selected.len(),
    ) {
        return;
    }
    crate::app::input::guard_zone::stop_selected(&mut match_state.input, &selected);
    let Some(runtime) = match_state.sim_runtime.write_sim(SimWrite::Command) else {
        return;
    };
    for sound in queue_scatter_orders(&mut runtime.simulation, &runtime.resources.rules, &selected)
    {
        match_state.match_audio.sound_events.push(sound);
    }
}

pub(super) fn queue_scatter_orders(
    sim: &mut crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    selected: &[u64],
) -> Vec<crate::audio::events::GameSoundEvent> {
    use crate::audio::events::GameSoundEvent;

    if selected.is_empty() {
        return Vec::new();
    }
    let Some(owner) = sim.control_projection().local_command_house() else {
        return Vec::new();
    };
    let owner = sim.interner().resolve(owner).to_owned();
    for &entity_id in selected {
        let Some(payload) = sim.scatter_key_command(entity_id, rules) else {
            continue;
        };
        if super::commands::schedule_rules_command_in_sim(sim, rules, &owner, payload).is_none() {
            return Vec::new();
        }
    }

    rules
        .general
        .scatter_sound
        .as_deref()
        .map_or_else(Vec::new, |sound_id| {
            vec![GameSoundEvent::UiSound {
                sound_id: rules.sound_name(sound_id),
            }]
        })
}

pub(super) fn queue_area_guard_orders(
    sim: &mut crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    selected: &[u64],
    voices_enabled: bool,
) -> Vec<crate::audio::events::GameSoundEvent> {
    use crate::audio::events::GameSoundEvent;

    let mut sounds = Vec::new();
    if selected.is_empty() {
        return sounds;
    }
    let Some(owner) = sim.control_projection().local_command_house() else {
        return sounds;
    };
    let owner = sim.interner().resolve(owner).to_owned();
    for &entity_id in selected {
        let Some(payload) = sim.area_guard_key_command(entity_id, rules) else {
            continue;
        };

        if let Some(event) = crate::app::match_runtime::sound_dispatch::default_order_voice_event(
            sim,
            rules,
            entity_id,
            voices_enabled,
        ) {
            sounds.push(event);
        }
        if super::commands::schedule_rules_command_in_sim(sim, rules, &owner, payload).is_none() {

            return sounds;
        }
    }
    if let Some(sound_id) = rules.general.guard_sound.as_deref() {

        sounds.push(GameSoundEvent::UiSound {
            sound_id: rules.sound_name(sound_id),
        });
    }
    sounds
}

pub(super) fn queue_deploy_undeploy_for_selected(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
) {
    let selected_ids = selected_stable_ids_in_order(
        match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
        crate::app::state::active_rules(frontend, match_state),
        &match_state.input.selection_order,
        match_state.input.selection_order_pending,
    );
    if !super::commands::selection_input_has_capacity(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        sfx_player,
        persistence,
        selected_ids.len(),
    ) {
        return;
    }
    let Some(sim) = match_state.sim_runtime.runtime().map(|rt| &rt.simulation) else {
        return;
    };
    if selected_ids.is_empty() {
        return;
    }

    let Some(owner) = preferred_command_owner(&match_state.sim_runtime) else {
        return;
    };
    let local_owner = sim.interner().get(&owner);
    let commands = deploy_key_commands(
        sim,
        crate::app::state::active_rules(frontend, match_state),
        &selected_ids,
        local_owner,
    );

    if !commands.is_empty() && match_state.input.planning.active() {
        crate::app::input::planning_mode::refuse_clicked_event(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            persistence,
            crate::app::input::planning_mode::PlanningRefusal::Deploy,
            commands.len(),
        );
        return;
    }
    if !commands.is_empty() {
        crate::app::input::guard_zone::stop_selected(&mut match_state.input, &selected_ids);
    }
    for cmd in commands {

        let cmd = if let Command::DeployMcv { entity_id }
        | Command::ToggleInfantryDeploy { entity_id } = cmd
        {
            let Some(record) = match_state.sim_runtime.runtime().and_then(|runtime| {
                let sim = &runtime.simulation;
                sim.encode_deploy_record(sim.interner().get(&owner)?, entity_id)
            }) else {
                continue;
            };
            Command::SynchronizedRecord { record }
        } else {
            cmd
        };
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
            cmd,
        );
    }
}

pub(super) fn deploy_key_commands(
    sim: &crate::sim::world::Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    selection: &[u64],
    local_owner: Option<crate::sim::intern::InternedId>,
) -> Vec<Command> {
    let control = sim.control_projection();
    let selected = selection.iter().copied().filter(|id| {
        !sim.session().has_custom_control_grants()
            || sim
                .entities()
                .get(*id)
                .is_some_and(|entity| control.can_order(entity.owner()))
    });
    let first = selected
        .clone()
        .next()
        .and_then(|id| sim.entities().get(id));
    if let Some(building) = first.filter(|entity| {
        entity.category() == EntityCategory::Structure
            && entity.passenger_role().occupants().count() > 0
    }) {
        return deploy_key_command_with(sim, &control, rules, building.stable_id(), local_owner)
            .into_iter()
            .collect();
    }
    let deployed = |id: u64| deployer_is_deployed(sim, rules, id);
    let mut found_deployed = false;
    let mut found_undeployed = false;
    for id in selected.clone() {
        match deployed(id) {
            Some(true) => found_deployed = true,
            Some(false) => found_undeployed = true,
            None => continue,
        }
        if found_deployed && found_undeployed {
            break;
        }
    }
    let mixed = found_deployed && found_undeployed;
    selected
        .filter(|&id| {
            rules.is_none_or(|rules| {
                (sim.local_techno_controllable_with(&control, id, rules)
                    || sim.local_techno_is_active_with(&control, id, rules))
                    && sim.can_deploy_slash_unload(id, rules)
            }) && sim
                .entities()
                .get(id)
                .is_some_and(|entity| !entity.berserk.is_active())
                && !(mixed && deployed(id) == Some(true))
        })
        .filter_map(|id| deploy_key_command_with(sim, &control, rules, id, local_owner))
        .collect()
}

fn deployer_is_deployed(
    sim: &crate::sim::world::Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    id: u64,
) -> Option<bool> {
    let entity = sim.entities().get(id)?;
    let object = sim.interner().object_type(entity.type_ref(), rules?)?;
    match entity.category() {
        EntityCategory::Infantry if object.deployer => Some(entity.infantry_deploy_doing()),
        EntityCategory::Unit if object.is_simple_deployer => Some(
            entity
                .mission_leaf
                .as_unit()
                .is_some_and(|leaf| leaf.deployed() != 0 || leaf.deploy_begin_active() != 0),
        ),
        _ => None,
    }
}

#[cfg(test)]
pub(super) fn deploy_key_command(
    sim: &crate::sim::world::Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    entity_id: u64,
    local_owner: Option<crate::sim::intern::InternedId>,
) -> Option<Command> {
    deploy_key_command_with(
        sim,
        &sim.control_projection(),
        rules,
        entity_id,
        local_owner,
    )
}

fn deploy_key_command_with(
    sim: &crate::sim::world::Simulation,
    control: &ControlProjection<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    entity_id: u64,
    local_owner: Option<crate::sim::intern::InternedId>,
) -> Option<Command> {
    let entity = sim.entities().get(entity_id)?;
    let local_owner = if sim.session().has_custom_control_grants() {
        if !control.can_order(entity.owner()) {
            return None;
        }
        control.local_command_house()
    } else {
        local_owner
    };
    let obj = rules.and_then(|rules| sim.interner().object_type(entity.type_ref(), rules));
    match entity.category() {

        EntityCategory::Structure => (!entity.passenger_role().occupants().is_empty()
            && local_owner.is_none_or(|owner| control.can_order_from(entity.owner(), owner)))
        .then_some(Command::DeployMcv { entity_id }),
        EntityCategory::Infantry => Some(Command::ToggleInfantryDeploy { entity_id }),

        EntityCategory::Unit if entity.bunker.link().installed_in().is_some() => {
            Some(Command::DeployMcv { entity_id })
        }

        EntityCategory::Unit if obj.is_some_and(|object| object.passengers > 0) => {
            Some(Command::DeployMcv { entity_id })
        }
        _ => {

            super::transport_orders::unload_command_with(sim, control, entity, obj, local_owner)
                .or_else(|| {
                    let object = obj?;
                    (super::context_order::is_simple_deploy_unit(entity, object)
                        || object.deploys_into.is_some()
                        || rules.is_some_and(|rules| {
                            crate::sim::deploy::unit_fires_on_deploy(sim.interner(), entity, rules)
                        }))
                    .then_some(Command::DeployMcv { entity_id })
                })
        }
    }
}
