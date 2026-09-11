use super::{ORDINARY_SELECTION_VOICE_POLICY, SelectionActionLinePolicy, SelectionVoicePolicy};
use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::input::commands::{preferred_local_owner, schedule_command};
use crate::app::input::entity_pick::SelectionMutation;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::sim_host::SimWrite;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::audio::sfx::SfxPlayer;
use crate::sim::command::Command;
use std::collections::{HashSet, VecDeque};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct KeyModifiers {
    pub(crate) shift: bool,
    pub(crate) ctrl: bool,
    pub(crate) alt: bool,
}

impl KeyModifiers {
    #[cfg(feature = "dev-overlays")]
    pub(super) fn from_modifiers_state(modifiers: winit::keyboard::ModifiersState) -> Self {
        Self {
            shift: modifiers.shift_key(),
            ctrl: modifiers.control_key(),
            alt: modifiers.alt_key(),
        }
    }

    pub(crate) fn none(self) -> bool {
        !self.shift && !self.ctrl && !self.alt
    }

    pub(crate) fn any(self) -> bool {
        !self.none()
    }

    pub(crate) fn only_shift(self) -> bool {
        self.shift && !self.ctrl && !self.alt
    }

    pub(crate) fn only_ctrl(self) -> bool {
        self.ctrl && !self.shift && !self.alt
    }

    pub(crate) fn only_alt(self) -> bool {
        self.alt && !self.shift && !self.ctrl
    }

    #[cfg(any(feature = "dev-overlays", test))]
    pub(crate) fn dev_chord(self) -> bool {
        self.ctrl && self.shift && !self.alt
    }
}

pub(crate) fn is_shift_held(input: &MatchInputState) -> bool {
    input.hotkey_modifiers.shift_key()
}

pub(crate) fn is_ctrl_held(input: &MatchInputState) -> bool {

    input.hotkey_modifiers.control_key() || input.touch_force_fire
}

pub(crate) fn is_alt_held(input: &MatchInputState) -> bool {
    input.hotkey_modifiers.alt_key()
}

pub(crate) fn selected_in_order(frontend: &FrontendState, match_state: &MatchState) -> Vec<u64> {
    let input = &match_state.input;
    let sim = match_state.sim_runtime.runtime().map(|rt| &rt.simulation);
    let read = || {
        selected_stable_ids_in_order(
            sim,
            crate::app::state::active_rules(frontend, match_state),
            &input.selection_order,
            input.selection_order_pending,
        )
    };
    if let Some(sim) = sim
        && !input.selection_order_pending
        && input.selection_committed.as_ref().is_some_and(|committed| {
            committed.holds(
                sim,
                crate::app::state::active_rules(frontend, match_state),
                &input.selection_order,
            )
        })
    {
        debug_assert!(
            !crate::sim::live_read_check_enabled() || input.selection_order == read(),
            "the committed selection ledger differs from the selected objects"
        );
        return input.selection_order.clone();
    }
    read()
}

#[derive(Debug)]
pub(crate) struct CommittedSelection {
    rules: Option<u64>,
    revision: u64,
    order: Vec<u64>,
}

impl CommittedSelection {
    fn of(
        sim: &crate::sim::world::Simulation,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        order: &[u64],
    ) -> Self {
        Self {
            rules: rules.map(crate::rules::ruleset::RuleSet::serial),
            revision: sim.revision(),
            order: order.to_vec(),
        }
    }

    pub(super) fn holds(
        &self,
        sim: &crate::sim::world::Simulation,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        order: &[u64],
    ) -> bool {
        self.revision == sim.revision()
            && self.rules == rules.map(crate::rules::ruleset::RuleSet::serial)
            && self.order == order
    }
}

pub(crate) fn selected_stable_ids_in_order(
    sim: Option<&crate::sim::world::Simulation>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    selection_order: &[u64],
    selection_order_pending: bool,
) -> Vec<u64> {
    let Some(sim) = sim else {
        return Vec::new();
    };
    let mut ordered = Vec::with_capacity(selection_order.len());
    for &id in selection_order {
        if let Some(entity) = sim.entities().get(id)
            && (selection_order_pending || entity.seldom.selection.is_selected())
        {
            ordered.push(id);
        }
    }
    if selection_order_pending {
        ordered
    } else {
        admit_missing_selected_ids(ordered, sim, rules, &[])
    }
}

pub(super) fn logic_selects(outputs: &[crate::sim::world::LifecycleOutput]) -> Vec<u64> {
    outputs
        .iter()
        .filter_map(|output| match output {
            crate::sim::world::LifecycleOutput::ObjectSelected { stable_id } => Some(*stable_id),
            _ => None,
        })
        .collect()
}

fn admit_logic_selects(
    ordered: &mut VecDeque<u64>,
    members: &mut HashSet<u64>,
    sim: &crate::sim::world::Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    logic_selects: &[u64],
    committed: bool,
) {
    if logic_selects.is_empty() {
        return;
    }
    if committed {
        let reselected: HashSet<_> = logic_selects.iter().copied().collect();
        ordered.retain(|id| !reselected.contains(id));
        members.retain(|id| !reselected.contains(id));
    }
    for (index, &id) in logic_selects.iter().enumerate() {
        let last = !logic_selects[index + 1..].contains(&id);
        if last
            && sim
                .entities()
                .get(id)
                .is_some_and(|entity| entity.seldom.selection.is_selected())
            && members.insert(id)
        {
            insert_selected_id(ordered, id, sim, rules);
        }
    }
}

fn admit_missing_selected_ids(
    ordered: Vec<u64>,
    sim: &crate::sim::world::Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    logic_selects: &[u64],
) -> Vec<u64> {
    let mut members: HashSet<_> = ordered.iter().copied().collect();
    let mut ordered = VecDeque::from(ordered);
    admit_logic_selects(&mut ordered, &mut members, sim, rules, logic_selects, true);

    let selected = sim
        .entities()
        .par_filter_map(|id, entity| entity.seldom.selection.is_selected().then_some(id));
    for id in selected {
        if members.insert(id) {
            insert_selected_id(&mut ordered, id, sim, rules);
        }
    }
    ordered.into()
}

pub(super) fn selection_membership_committed(
    sim: &crate::sim::world::Simulation,
    ordered: &[u64],
) -> bool {
    let members: HashSet<_> = ordered.iter().copied().collect();
    let mut committed_count = 0;
    sim.entities()
        .values()
        .filter(|entity| entity.seldom.selection.is_selected())
        .all(|entity| {
            committed_count += 1;
            members.contains(&entity.stable_id())
        })
        && committed_count == ordered.len()
}

pub(crate) fn reconcile_selection_order_after_sim(
    match_state: &mut MatchState,
    outputs: &[crate::sim::world::LifecycleOutput],
) {
    let Some(runtime) = match_state.sim_runtime.runtime() else {
        match_state.input.selection_order.clear();
        match_state.input.selection_order_pending = false;
        match_state.input.category_navigation = Default::default();

        match_state.input.type_select.reset_scope();
        return;
    };
    let selected = logic_selects(outputs);
    reconcile_selection_order_for_sim(
        &mut match_state.input,
        &runtime.simulation,
        Some(&runtime.resources.rules),
        &selected,
    );

    #[cfg(feature = "phobos")]
    if match_state.match_presentation.show_flash_on_selecting
        && !selected.is_empty()
        && let Some(runtime) = match_state.sim_runtime.write_sim(SimWrite::Command)
    {
        runtime
            .simulation
            .flash_selected_for_current_player(&selected, &runtime.resources.rules);
    }
}

pub(super) fn reconcile_selection_order_for_sim(
    input: &mut crate::app::input::state::MatchInputState,
    sim: &crate::sim::world::Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    logic_selects: &[u64],
) {

    let (order, pending) = selection_order_for_world(
        sim,
        rules,
        &input.selection_order,
        input.selection_order_pending,
        logic_selects,
    );
    input.selection_committed = (!pending).then(|| CommittedSelection::of(sim, rules, &order));
    input.selection_order = order;
    input.selection_order_pending = pending;
}

pub(crate) fn selection_order_for_world(
    sim: &crate::sim::world::Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    order: &[u64],
    pending: bool,
    logic_selects: &[u64],
) -> (Vec<u64>, bool) {
    if pending && sim.has_pending_selection_commands() {
        let mut ordered: VecDeque<u64> = order
            .iter()
            .copied()
            .filter(|id| {
                sim.entities()
                    .get(*id)
                    .is_some_and(|entity| entity.lifecycle.object_alive())
            })
            .collect();

        let mut members = ordered.iter().copied().collect();
        admit_logic_selects(&mut ordered, &mut members, sim, rules, logic_selects, false);
        return (ordered.into(), true);
    }

    let reconciled: Vec<u64> = order
        .iter()
        .copied()
        .filter(|id| {
            sim.entities()
                .get(*id)
                .is_some_and(|entity| entity.seldom.selection.is_selected())
        })
        .collect();
    let reconciled = admit_missing_selected_ids(reconciled, sim, rules, logic_selects);
    debug_assert!(selection_membership_committed(sim, &reconciled));
    (reconciled, false)
}

pub(super) fn apply_selection_mutation(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    mutation: SelectionMutation,
    voice_policy: SelectionVoicePolicy,
) -> bool {
    if !mutation.clear && mutation.deselect.is_empty() && mutation.select.is_empty() {
        return false;
    }
    let Some(sim) = match_state.sim_runtime.runtime().map(|rt| &rt.simulation) else {
        return false;
    };
    let current = selected_stable_ids_in_order(
        Some(sim),
        crate::app::state::active_rules(frontend, match_state),
        &match_state.input.selection_order,
        match_state.input.selection_order_pending,
    );
    let SelectionMutationEffects {
        ordered,
        successful_adds,
        first_select_adds,
        first_attempt_added,
        follow_target,
        native_selection_mode_reset,
        unselected_all,
    } = resolve_selection_mutation(
        sim,
        crate::app::state::active_rules(frontend, match_state),
        current,
        match_state.input.follow_target,
        match_state.input.armed_building_type().is_some(),
        match_state.input.planning.active(),
        &mutation,
    );
    match_state.input.follow_target = follow_target;

    #[cfg(feature = "phobos")]
    if match_state.match_presentation.show_flash_on_selecting
        && !successful_adds.is_empty()
        && let Some(runtime) = match_state.sim_runtime.write_sim(SimWrite::Command)
    {
        runtime
            .simulation
            .flash_selected_for_current_player(&successful_adds, &runtime.resources.rules);
    }
    if unselected_all {

        match_state.match_presentation.beacons.clear_selection();
    }

    if native_selection_mode_reset {
        match_state
            .input
            .type_select
            .note_successful_selection_mutation(false);
    }
    for id in selection_voice_recipients(
        voice_policy,
        match_state.input.selection_voice_enabled,
        &successful_adds,
        first_select_adds,
        first_attempt_added,
    ) {
        emit_selection_voice(match_state, *id);
    }
    match_state.input.selection_order = ordered.clone();
    match_state.input.selection_order_pending = true;
    match_state.input.guard_zone.disarm();
    let Some(owner) = preferred_local_owner(match_state) else {
        return true;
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
        Command::Select {
            entity_ids: ordered,
            additive: !mutation.clear,
        },
    );
    true
}

pub(super) struct SelectionMutationEffects {
    pub(super) ordered: Vec<u64>,
    pub(super) successful_adds: Vec<u64>,

    pub(super) first_select_adds: usize,

    pub(super) first_attempt_added: bool,
    pub(super) follow_target: Option<u64>,
    pub(super) native_selection_mode_reset: bool,

    unselected_all: bool,
}

pub(super) fn resolve_selection_mutation(
    sim: &crate::sim::world::Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    current: Vec<u64>,
    mut follow_target: Option<u64>,
    placement_armed: bool,
    planning_active: bool,
    mutation: &SelectionMutation,
) -> SelectionMutationEffects {
    let deselected: HashSet<_> = mutation.deselect.iter().copied().collect();
    let mut native_selection_mode_reset = mutation.clear;
    let mut ordered: VecDeque<_> = current
        .into_iter()
        .filter(|id| {
            let remove = mutation.clear || deselected.contains(id);
            if remove {

                if follow_target == Some(*id) {
                    follow_target = None;
                }
            }
            !remove
        })
        .collect();
    let mut members: HashSet<_> = ordered.iter().copied().collect();
    let mut successful_adds = Vec::new();
    let mut first_select_adds = 0;
    let mut first_attempt_added = None;
    let mut unselected_all = mutation.clear;

    let mut select = |id: u64,
                      ordered: &mut VecDeque<u64>,
                      members: &mut HashSet<u64>,
                      adds: &mut Vec<u64>,
                      follow_target: &mut Option<u64>| {
        if placement_armed
            || members.contains(&id)
            || !sim.techno_select_admits(id)
            || !rules.is_some_and(|rules| sim.can_select_object(id, rules))
        {
            return false;
        }
        if ordered
            .front()
            .is_some_and(|&first| sim.select_unselects_all(first, id))
        {
            unselected_all = true;
            for removed in ordered.drain(..) {
                members.remove(&removed);
                if *follow_target == Some(removed) {
                    *follow_target = None;
                }
            }
        }
        members.insert(id);
        adds.push(id);
        insert_selected_id(ordered, id, sim, rules);
        true
    };
    for &id in &mutation.select {
        let attempted = !members.contains(&id);
        let added = select(
            id,
            &mut ordered,
            &mut members,
            &mut successful_adds,
            &mut follow_target,
        );
        if attempted && first_attempt_added.is_none() {
            first_attempt_added = Some(added);
        }
        if !added {
            continue;
        }
        native_selection_mode_reset = true;

        for member in sim.planning_select_partners(id, planning_active) {
            select(
                member,
                &mut ordered,
                &mut members,
                &mut successful_adds,
                &mut follow_target,
            );
        }
        if first_select_adds == 0 {
            first_select_adds = successful_adds.len();
        }
    }
    SelectionMutationEffects {
        ordered: ordered.into(),
        successful_adds,
        first_select_adds,
        first_attempt_added: first_attempt_added.unwrap_or(true),
        follow_target,
        native_selection_mode_reset,
        unselected_all,
    }
}

fn insert_selected_id(
    ordered: &mut VecDeque<u64>,
    id: u64,
    sim: &crate::sim::world::Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) {
    let positive_damage_primary = sim.entities().get(id).is_some_and(|entity| {
        let type_id = sim.interner().resolve(entity.type_ref());
        rules
            .and_then(|rules| rules.object(type_id))
            .and_then(|object| object.primary())
            .and_then(|weapon_id| rules.and_then(|rules| rules.weapon(weapon_id)))
            .is_some_and(|weapon| weapon.damage > 0)
    });
    insert_selected_id_by_role(ordered, id, positive_damage_primary);
}

pub(super) fn insert_selected_id_by_role(
    ordered: &mut VecDeque<u64>,
    id: u64,
    positive_damage_primary: bool,
) {
    if positive_damage_primary {
        ordered.push_front(id);
    } else {
        ordered.push_back(id);
    }
}

pub(super) fn selection_voice_recipients(
    policy: SelectionVoicePolicy,
    voice_enabled: bool,
    successful_adds: &[u64],
    first_select_adds: usize,
    first_attempt_added: bool,
) -> &[u64] {
    if !voice_enabled || policy == SelectionVoicePolicy::Suppressed {
        return &[];
    }
    match policy {
        SelectionVoicePolicy::FirstAttempted if !first_attempt_added => &[],
        SelectionVoicePolicy::FirstAdded | SelectionVoicePolicy::FirstAttempted => {
            &successful_adds[..successful_adds.len().min(first_select_adds)]
        }
        SelectionVoicePolicy::EveryAdded => successful_adds,
        SelectionVoicePolicy::Suppressed => &[],
    }
}

pub(crate) fn queue_selection_snapshot_command(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    selected_ids: Vec<u64>,
    additive: bool,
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
            clear: !additive,
            select: selected_ids,
            ..Default::default()
        },
        ORDINARY_SELECTION_VOICE_POLICY,
    );
}

pub(super) fn apply_selection_action_line_policy(
    match_state: &mut MatchState,
    policy: SelectionActionLinePolicy,
) {
    let Some(frame) = match_state
        .sim_runtime
        .runtime()
        .map(|rt| &rt.simulation)
        .map(|sim| sim.session().binary_frame())
    else {
        return;
    };
    apply_selection_action_line_policy_at_frame(
        &mut match_state.match_presentation.target_lines,
        frame,
        policy,
    );
}

pub(super) fn apply_selection_action_line_policy_at_frame(
    target_lines: &mut crate::app::presentation::target_lines::TargetLineState,
    frame: u32,
    policy: SelectionActionLinePolicy,
) {
    if policy == SelectionActionLinePolicy::Start {
        target_lines.start_timer(frame);
    }
}

fn emit_selection_voice(match_state: &mut MatchState, entity_id: u64) {
    let Some(runtime) = match_state.sim_runtime.write_sim(SimWrite::Command) else {
        return;
    };
    if let Some(event) = crate::app::match_runtime::sound_dispatch::selection_voice_event(
        &mut runtime.simulation,
        &runtime.resources.rules,
        entity_id,
        match_state.input.selection_voice_enabled,
    ) {
        match_state.match_audio.sound_events.push(event);
    }
}
