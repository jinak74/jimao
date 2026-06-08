use super::{
    KeyModifiers, ORDINARY_SELECTION_ACTION_LINE_POLICY, TEAM_SELECTION_VOICE_POLICY,
    apply_selection_action_line_policy, apply_selection_mutation, selected_stable_ids_in_order,
};
use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::input::commands::preferred_command_owner;
use crate::app::input::entity_pick::SelectionMutation;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::match_runtime::sim_host::SimWrite;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::audio::sfx::SfxPlayer;
use crate::map::entities::EntityCategory;
use crate::sim::command::Command;

const GROUP_DOUBLE_TAP_MS: u128 = 800;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GroupPressAction {

    Assign,

    AddToSelection,

    Center,

    Recall,
}

pub(super) fn control_group_press_action(
    modifiers: KeyModifiers,
    slot: usize,
    group: &[u64],
    selected: &[u64],
    last_press: Option<(usize, std::time::Duration)>,
) -> Option<GroupPressAction> {
    if modifiers.only_ctrl() {
        return Some(GroupPressAction::Assign);
    }
    if modifiers.only_shift() {
        return Some(GroupPressAction::AddToSelection);
    }
    if modifiers.only_alt() {
        return Some(GroupPressAction::Center);
    }
    if modifiers.any() {

        return None;
    }
    let within_window = last_press.is_some_and(|(last_slot, elapsed)| {
        last_slot == slot && elapsed.as_millis() < GROUP_DOUBLE_TAP_MS
    });
    let selection_is_exactly_the_group = !group.is_empty()
        && group.iter().all(|id| selected.contains(id))
        && selected.iter().all(|id| group.contains(id));
    if within_window && selection_is_exactly_the_group {
        return Some(GroupPressAction::Center);
    }
    Some(GroupPressAction::Recall)
}

pub(super) fn command_bar_team_press_action(group: &[u64], selected: &[u64]) -> GroupPressAction {
    if group.is_empty() {
        GroupPressAction::Assign
    } else if group.iter().all(|id| selected.contains(id)) {
        GroupPressAction::Center
    } else {
        GroupPressAction::Recall
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) enum GroupPress {
    Key,
    CommandBar,
    Fixed(GroupPressAction),
}

pub(super) fn control_group_action_for_input(
    modifiers: KeyModifiers,
    slot: usize,
    group: &[u64],
    selected: &[u64],
    last_press: Option<(usize, std::time::Duration)>,
    sim: Option<&crate::sim::world::Simulation>,
) -> Option<GroupPressAction> {

    control_group_press_action(
        modifiers,
        slot,
        &team_walk_members(sim, group),
        &team_walk_members(sim, selected),
        last_press,
    )
}

pub(super) fn schedule_control_group_assignment(
    sim: &mut crate::sim::world::Simulation,
    owner: &str,
    slot: usize,
    entity_ids: Vec<u64>,
) -> Option<u64> {
    if slot >= 10 {
        return None;
    }
    crate::app::input::commands::schedule_command_in_sim(
        sim,
        owner,
        Command::AssignControlGroup {
            group: ((slot + 9) % 10) as i32,
            entity_ids,
        },
    )
}

pub(super) fn queue_control_group_assignment(
    sim_runtime: &mut SimHost,
    slot: usize,
    entity_ids: Vec<u64>,
) {
    let Some(owner) = preferred_command_owner(sim_runtime) else {
        return;
    };
    let Some(runtime) = sim_runtime.write_sim(SimWrite::Command) else {
        return;
    };
    let _ = schedule_control_group_assignment(&mut runtime.simulation, &owner, slot, entity_ids);
}

fn center_team_deselects(
    sim: Option<&crate::sim::world::Simulation>,
    selected: &[u64],
    group: &[u64],
) -> bool {
    selected.first().is_some_and(|first| {
        let foot = sim
            .and_then(|sim| sim.entities().get(*first))
            .is_some_and(|entity| entity.category() != EntityCategory::Structure);
        !(foot && group.contains(first))
    })
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct TeamSelection {
    pub(super) clear: bool,
    pub(super) select: Vec<u64>,
}

pub(super) fn team_selection(
    sim: Option<&crate::sim::world::Simulation>,
    action: GroupPressAction,
    group: &[u64],
    selected: &[u64],
) -> Option<TeamSelection> {
    let select = team_walk_members(sim, group);
    let clear = match action {
        GroupPressAction::Recall => {
            return Some(TeamSelection {
                clear: true,
                select,
            });
        }
        GroupPressAction::Center => center_team_deselects(sim, selected, group),
        GroupPressAction::AddToSelection => false,
        GroupPressAction::Assign => return None,
    };
    (clear || select.iter().any(|id| !selected.contains(id)))
        .then_some(TeamSelection { clear, select })
}

pub(super) fn team_walk_members(
    sim: Option<&crate::sim::world::Simulation>,
    group: &[u64],
) -> Vec<u64> {
    let Some(sim) = sim else {
        return Vec::new();
    };
    let mut members: Vec<u64> = live_group_members(Some(sim), group)
        .into_iter()
        .filter(|id| {
            sim.entities()
                .get(*id)
                .is_some_and(|entity| !entity.in_limbo())
        })
        .collect();
    members.sort_unstable();
    members
}

pub(super) fn live_group_members(
    sim: Option<&crate::sim::world::Simulation>,
    group: &[u64],
) -> Vec<u64> {
    let Some(sim) = sim else {
        return Vec::new();
    };
    let control = sim.control_projection();
    group
        .iter()
        .copied()
        .filter(|id| {
            sim.entities()
                .get(*id)
                .is_some_and(|entity| control.can_select(entity.owner()))
        })
        .collect()
}

pub(super) fn handle_control_group_command(
    platform: &PlatformState,
    renderer: &mut RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    group_idx: usize,
    press: GroupPress,
) {
    if group_idx >= 10 {
        return;
    }
    let sim = match_state.sim_runtime.runtime().map(|rt| &rt.simulation);
    let group = sim
        .map(|sim| sim.projected_control_groups()[group_idx].clone())
        .unwrap_or_default();
    let selected = selected_stable_ids_in_order(
        sim,
        crate::app::state::active_rules(frontend, match_state),
        &match_state.input.selection_order,
        match_state.input.selection_order_pending,
    );
    let last_press = match_state
        .input
        .last_control_group_press
        .map(|(slot, at)| (slot, at.elapsed()));
    let action = match press {
        GroupPress::Fixed(action) => action,
        GroupPress::CommandBar => command_bar_team_press_action(
            &team_walk_members(sim, &group),
            &team_walk_members(sim, &selected),
        ),
        GroupPress::Key => control_group_action_for_input(
            KeyModifiers::default(),
            group_idx,
            &group,
            &selected,
            last_press,
            sim,
        )
        .expect("a bare team-select binding always resolves"),
    };

    if action != GroupPressAction::Assign {

        crate::app::input::power_mode::disable(match_state);
        match_state
            .match_presentation
            .sidebar_gadget_state
            .disable_selection_modes(match_state.input.armed_building_type().is_some());

        if crate::app::state::active_rules(frontend, match_state)
            .is_some_and(|rules| rules.npatch_fixes())
            && match_state.input.armed_super_weapon_type().is_some()
        {
            match_state.input.targeting_mode = None;
            match_state.input.building_placement_preview = None;
        }
        crate::app::input::beacon::set_place_beacon_mode(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            sfx_player,
            persistence,
            crate::app::input::beacon::BeaconModeRequest::Off,
        );
    }
    let sim = match_state.sim_runtime.runtime().map(|rt| &rt.simulation);
    match action {
        GroupPressAction::Assign => {
            queue_control_group_assignment(&mut match_state.sim_runtime, group_idx, selected);
        }
        GroupPressAction::Center => {

            if let Some(selection) = team_selection(sim, action, &group, &selected) {
                queue_team_selection(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    process_assets,
                    sfx_player,
                    persistence,
                    selection,
                );
            }
            crate::app::input::camera::center_view_on_selection(
                platform,
                renderer,
                frontend,
                match_state,
                persistence,
            );
        }
        GroupPressAction::AddToSelection => {
            if let Some(selection) = team_selection(sim, action, &group, &selected) {
                queue_team_selection(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    process_assets,
                    sfx_player,
                    persistence,
                    selection,
                );
            }
        }
        GroupPressAction::Recall => {

            match_state.input.last_control_group_press =
                Some((group_idx, crate::util::time::Instant::now()));
            if let Some(selection) = team_selection(sim, action, &group, &selected) {
                queue_team_selection(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    process_assets,
                    sfx_player,
                    persistence,
                    selection,
                );
            }
            apply_selection_action_line_policy(match_state, ORDINARY_SELECTION_ACTION_LINE_POLICY);
        }
    }
}

fn queue_team_selection(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    selection: TeamSelection,
) {
    apply_selection_mutation(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        sfx_player,
        persistence,
        SelectionMutation {
            clear: selection.clear,
            select: selection.select,
            ..Default::default()
        },
        TEAM_SELECTION_VOICE_POLICY,
    );
}
