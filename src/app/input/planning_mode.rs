use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::input::dispatch::selected_in_order;
use crate::app::input::hotkeys::{HotkeyCommand, HotkeyResolution};
use crate::app::input::state::MatchInputState;
use crate::app::match_audio::MatchAudioState;
use crate::app::match_runtime::sim_host::SimWrite;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::audio::events::{GameSoundEvent, SoundEventQueue};
use crate::audio::sfx::SfxPlayer;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::CommandEnvelope;
use crate::sim::selection::SelectionState;
use crate::sim::world::{
    ClientWorld, PlanningAppendMessage, PlanningPressRefusal, PlanningSelectionCheck,
};
use crate::ui::game_screen::GameScreen;
use winit::event::ElementState;
use winit::keyboard::KeyCode;

pub(crate) fn plan_commit_command(sim: ClientWorld<'_>) -> Option<CommandEnvelope> {
    let owner = sim.control_projection().local_command_house()?;
    let record = sim.encode_plan_commit_record(owner)?;
    Some(CommandEnvelope::synchronized(record, sim.session().tick()))
}

#[derive(Debug, Default)]
pub(crate) struct PlanningInputState {
    active: bool,
    key: Option<KeyCode>,

    refusal_latched: bool,

    highlighted_node: Option<u64>,

    frame_pass_message: Option<PlanningAppendMessage>,

    help_shown: [i32; 5],

    right_press: [i32; 2],

    right_hover: Option<Option<u64>>,

    hover_seen: std::cell::RefCell<Option<u64>>,
}

impl PlanningInputState {
    pub(crate) fn active(&self) -> bool {
        self.active
    }
    pub(crate) fn highlighted_node(&self) -> Option<u64> {
        self.highlighted_node
    }

    pub(crate) fn node_deleted(&mut self, node_id: u64, next_node: Option<u64>) {
        if next_node.is_some() {
            self.highlighted_node = next_node;
        } else if self.highlighted_node == Some(node_id) {
            self.highlighted_node = None;
        }
    }
    pub(crate) fn owns_key(&self, key: KeyCode) -> bool {
        self.key == Some(key)
    }
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    #[cfg(test)]
    pub(crate) fn restore_active(&mut self, active: bool) {
        *self = Self {
            active,
            ..Self::default()
        };
    }

    pub(crate) fn set_active(
        &mut self,
        active: bool,
        sim: Option<ClientWorld<'_>>,
        rules: Option<&RuleSet>,
        selection: &mut SelectionState,
        sounds: &mut SoundEventQueue,
    ) -> Option<CommandEnvelope> {

        if self.active == active || (active && sim.is_some_and(ClientWorld::local_player_defeated))
        {
            return None;
        }
        let commit = if active {
            None
        } else {
            sim.and_then(plan_commit_command)
        };

        if !active {
            self.highlighted_node = None;
            if let Some(held) = self.right_hover.as_mut() {
                *held = None;
            }
        }
        self.active = active;
        selection.cancel_drag();
        let sound = rules.and_then(|rules| {
            if active {
                rules.general.start_planning_mode_sound.as_deref()
            } else {
                rules.general.end_planning_mode_sound.as_deref()
            }
            .map(|name| rules.sound_name(name))
        });
        if let Some(sound_id) = sound {
            sounds.push(GameSoundEvent::UiSound { sound_id });
        }
        commit
    }

    fn admit_refusal(&mut self) -> bool {
        !std::mem::replace(&mut self.refusal_latched, true)
    }

    fn clicked_event_refusal(&mut self, calls: usize) -> (bool, usize) {
        let posts = calls > 0 && self.admit_refusal();
        (posts, calls + usize::from(posts))
    }

    fn admit_help(&mut self, index: usize, threshold: i32) -> bool {
        if self.help_shown[index] >= threshold {
            return false;
        }
        self.help_shown[index] += 1;
        true
    }

    fn intro(&mut self, button: bool, press: bool) -> Option<&'static str> {
        let (index, csf_key) = match (press, button) {
            (true, true) => (0, "MSG:PlanningModeIntro1Button"),
            (true, false) => (1, "MSG:PlanningModeIntro1Key"),
            (false, _) => (2, "MSG:PlanningModeIntro3"),
        };
        let threshold = if button {
            self.help_shown[index] + 1
        } else {
            1
        };
        self.admit_help(index, threshold).then_some(csf_key)
    }

    fn retain_clicked_node(&mut self, node: u64) -> Option<&'static str> {
        self.highlighted_node = Some(node);
        self.admit_help(4, 1)
            .then_some("MSG:PlanningModeDeleteHelp")
    }

    fn right_press(&mut self, hover: Option<u64>, empty_selection: bool, point: [i32; 2]) {
        self.right_hover = Some(hover);
        self.right_press = if self.active && empty_selection {
            point
        } else {
            [-1, -1]
        };
    }

    fn right_release(&mut self, empty_selection: bool, point: [i32; 2]) {
        self.right_hover = None;
        if self.active
            && empty_selection
            && self.highlighted_node.is_some()
            && (point[0] - self.right_press[0]).abs() <= 3
            && (point[1] - self.right_press[1]).abs() <= 3
        {
            self.highlighted_node = None;
        }
    }

    fn begin_frame_pass(&mut self, empty_selection: bool) -> Option<PlanningAppendMessage> {
        if !empty_selection {
            self.highlighted_node = None;
        }
        self.frame_pass_message.take()
    }

    fn end_frame_pass(&mut self) {
        self.refusal_latched = false;
    }

    fn key_transition(
        &mut self,
        planning: bool,
        key: KeyCode,
        pressed: bool,
        repeat: bool,
    ) -> Option<bool> {
        if pressed {
            if !planning {
                return None;
            }
            if !repeat {
                self.key = Some(key);
            }
            Some(if repeat { self.active } else { true })
        } else if self.key == Some(key) {
            self.key = None;
            Some(false)
        } else {
            None
        }
    }
}

pub(crate) fn key_edge(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    resolution: HotkeyResolution,
    key: KeyCode,
    edge: ElementState,
    repeat: bool,
) -> bool {
    let planning = resolution == HotkeyResolution::Command(HotkeyCommand::PlanningMode);
    let Some(active) =
        match_state
            .input
            .planning
            .key_transition(planning, key, edge.is_pressed(), repeat)
    else {
        return false;
    };

    set_active(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        persistence,
        active,
        (!repeat).then_some(false),
    );
    true
}

pub(crate) fn toggle(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    button: bool,
) {
    let active = !match_state.input.planning.active();
    set_active(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        persistence,
        active,
        Some(button),
    );
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum PlanningRefusal {
    Guard,
    Stop,
    Scatter,
    Deploy,
    Capacity,
    Heterogeneous,

    Silent,
    Press(PlanningPressRefusal),
    Append(PlanningAppendMessage),
}

impl PlanningRefusal {
    fn csf_key(self) -> Option<&'static str> {
        Some(match self {
            Self::Guard => "MSG:PlanningModeNoGuardArea",
            Self::Stop => "MSG:PlanningModeNoStop",
            Self::Scatter => "MSG:PlanningModeNoScatter",
            Self::Deploy => "MSG:PlanningModeNoDeploy",
            Self::Capacity => "MSG:PlannerMaximum",
            Self::Heterogeneous => "MSG:PlanningModeHeteroSel",

            Self::Press(PlanningPressRefusal::InvalidNode) => "MSG:PlanningModeInvalidNodeX",
            Self::Press(PlanningPressRefusal::NoAircraft) => "MSG:PlanningModeNoAircraft",
            Self::Press(PlanningPressRefusal::NoBuildings) => "MSG:PlanningModeNoBuildings",
            Self::Press(PlanningPressRefusal::NoUnknowns) => "MSG:PlanningModeNoUnknowns",

            Self::Append(PlanningAppendMessage::PostTerminatingCommand) => {
                "MSG:PostTerminatingCommand"
            }
            Self::Append(PlanningAppendMessage::PostContinualCommand) => "MSG:PostContinualCommand",
            Self::Append(PlanningAppendMessage::PostLoop) => "MSG:PostLoop",
            Self::Append(PlanningAppendMessage::NodeMaximum) => "MSG:NodeMaximum",
            Self::Silent => return None,
        })
    }
}

pub(crate) fn refuse(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    action: PlanningRefusal,
) {
    let Some(csf_key) = action.csf_key() else {
        return;
    };
    if !match_state.input.planning.admit_refusal() {
        return;
    }
    crate::app::input::messages::post_planning_message(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        persistence,
        csf_key,
    );
    let sound = crate::app::state::active_rules(frontend, match_state)
        .and_then(|rules| Some(rules.sound_name(rules.general.scold_sound.as_deref()?)));
    ui_sound(&mut match_state.match_audio, sound);
}

pub(crate) fn refuse_clicked_event(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    action: PlanningRefusal,
    calls: usize,
) {
    let Some(csf_key) = action.csf_key() else {
        return;
    };
    let (posts, scolds) = match_state.input.planning.clicked_event_refusal(calls);
    if posts {
        crate::app::input::messages::post_planning_message(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            persistence,
            csf_key,
        );
    }
    let sound = crate::app::state::active_rules(frontend, match_state)
        .and_then(|rules| Some(rules.sound_name(rules.general.scold_sound.as_deref()?)));
    for _ in 0..scolds {
        ui_sound(&mut match_state.match_audio, sound.clone());
    }
}

pub(crate) fn append_output(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    local: bool,
    message: PlanningAppendMessage,
    frame_pass: bool,
) {
    if !local {
        return;
    }
    if frame_pass {
        match_state.input.planning.frame_pass_message = Some(message);
    } else {
        refuse(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            persistence,
            PlanningRefusal::Append(message),
        );
    }
}

pub(crate) fn frame_pass(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
) {
    let empty = selected_planning_actors(frontend, match_state).is_empty();
    if let Some(message) = match_state.input.planning.begin_frame_pass(empty) {
        crate::app::input::dispatch::unselect_all(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            sfx_player,
            persistence,
        );
        refuse(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            persistence,
            PlanningRefusal::Append(message),
        );
    }
    match_state.input.planning.end_frame_pass();
}

fn post_help(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    csf_key: Option<&str>,
) {
    if let Some(csf_key) = csf_key {
        crate::app::input::messages::post_planning_message(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            persistence,
            csf_key,
        );
    }
}

pub(crate) fn release_on_focus_change(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
) {
    match_state.input.planning.key = None;
    set_active(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        persistence,
        false,
        None,
    );
}

fn ui_sound(match_audio: &mut MatchAudioState, sound: Option<crate::rules::ruleset::SoundName>) {
    if let Some(sound_id) = sound {
        match_audio
            .sound_events
            .push(GameSoundEvent::UiSound { sound_id });
    }
}

fn set_active(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    active: bool,
    intro_source: Option<bool>,
) {

    let defeated = match_state
        .sim_runtime
        .runtime()
        .is_some_and(|rt| rt.simulation.local_player_defeated());
    let rt = match_state.sim_runtime.write_sim(SimWrite::Command);
    let command = match_state.input.planning.set_active(
        active,
        rt.as_ref().map(|rt| rt.simulation.client_world()),
        rt.as_ref()
            .map(|rt| &rt.resources.rules)
            .or(frontend.frontend_rules.as_ref()),
        &mut match_state.input.selection_state,
        &mut match_state.match_audio.sound_events,
    );
    if let (Some(rt), Some(command)) = (rt, command) {
        rt.simulation.issue_local_command(command);
    }
    if let Some(button) = intro_source
        && !defeated
    {
        let message = match_state.input.planning.intro(button, active);
        post_help(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            persistence,
            message,
        );
    }
}

pub(crate) fn queue_orders(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    selected: &[u64],
    orders: Vec<CommandEnvelope>,
    clicked_cell: Option<(u16, u16)>,
) -> bool {
    let Some(rt) = match_state.sim_runtime.write_sim(SimWrite::Command) else {
        return false;
    };
    let Some(owner) = rt.simulation.control_projection().local_command_house() else {
        return false;
    };
    match queue_orders_in_sim(&mut rt.simulation, owner, selected, orders, clicked_cell) {
        Ok(_) => true,
        Err(refusal) => {
            refuse(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                persistence,
                refusal,
            );
            false
        }
    }
}

fn queue_orders_in_sim(
    sim: &mut crate::sim::world::Simulation,
    owner: crate::sim::intern::InternedId,
    selected: &[u64],
    orders: Vec<CommandEnvelope>,
    clicked_cell: Option<(u16, u16)>,
) -> Result<bool, PlanningRefusal> {

    let check = sim.planning_selection_check(selected);
    let capacity = sim.planning_selection_has_capacity(owner, selected);
    match check {
        PlanningSelectionCheck::Admit => {}
        PlanningSelectionCheck::Heterogeneous => return Err(PlanningRefusal::Heterogeneous),
        PlanningSelectionCheck::Refuse if capacity => return Err(PlanningRefusal::Silent),
        PlanningSelectionCheck::Refuse => {}
    }
    if !capacity {
        return Err(PlanningRefusal::Capacity);
    }
    let mut added = false;
    for order in orders {
        if matches!(
            order.payload,
            crate::sim::command::Command::TogglePrimaryFactory { .. }
                | crate::sim::command::Command::SetRally { .. }
                | crate::sim::command::Command::ArchiveObject { .. }
                | crate::sim::command::Command::SellBuilding { .. }
                | crate::sim::command::Command::UndeployBuilding { .. }
                | crate::sim::command::Command::MoveFlash { .. }
        ) {

            let Some(order) = super::commands::encode_ordinary_local_command(sim, order) else {
                continue;
            };
            sim.issue_local_command(order);
            added = true;
            continue;
        }
        let Some(record) =
            sim.encode_planning_order_record(order.owner, &order.payload, clicked_cell)
        else {
            continue;
        };
        sim.issue_local_command(CommandEnvelope::synchronized(record, order.execute_tick));
        added = true;
    }
    Ok(added)
}

fn selected_planning_actors(frontend: &FrontendState, match_state: &MatchState) -> Vec<u64> {
    let mut selected = selected_in_order(frontend, match_state);
    if let Some(rt) = match_state.sim_runtime.runtime()
        && rt.simulation.session().has_custom_control_grants()
    {
        let sim = &rt.simulation;
        let control = sim.control_projection();
        selected.retain(|&id| super::context_order::projected_actor_can_order(sim, &control, id));
    }
    selected
}

pub(crate) fn hover_node(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> Option<u64> {
    if let Some(held) = match_state.input.planning.right_hover {

        let sim = &match_state.sim_runtime.runtime()?.simulation;
        return held.filter(|&node| sim.planning_node_exists(node));
    }
    live_hover_node(platform, renderer, frontend, match_state, persistence)
}

fn live_hover_node(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> Option<u64> {
    crate::app::match_runtime::sim_host::home_answer(
        &match_state.sim_runtime,
        &match_state.input.planning.hover_seen,
        || find_hover_node(platform, renderer, frontend, match_state, persistence),
    )
}

fn find_hover_node(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> Option<u64> {
    let point = hover_native_screen(
        platform,
        renderer,
        &frontend.screen,
        match_state,
        persistence,
    )?;
    let sim = &match_state.sim_runtime.runtime()?.simulation;
    let owner = sim.control_projection().local_command_house()?;

    sim.planning_input_node_at_screen(owner, None, point)?;
    sim.planning_hover_node(
        owner,
        &selected_planning_actors(frontend, match_state),
        point,
    )
}

pub(crate) fn node_at_cursor(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> Option<u64> {
    if match_state.input.planning.right_hover.is_some() {
        return None;
    }
    live_hover_node(platform, renderer, frontend, match_state, persistence)
}

pub(crate) fn refuse_press_at_cursor(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
) -> bool {
    let Some(point) = hover_native_screen(
        platform,
        renderer,
        &frontend.screen,
        match_state,
        persistence,
    ) else {
        return false;
    };
    let selected = selected_planning_actors(frontend, match_state);
    let Some(refusal) = match_state
        .sim_runtime
        .runtime()
        .and_then(|rt| rt.simulation.planning_press_refusal(&selected, point))
    else {
        return false;
    };
    refuse(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        persistence,
        PlanningRefusal::Press(refusal),
    );
    true
}

pub(crate) fn hover_native_screen(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> Option<[i32; 2]> {
    if !match_state.input.planning.active() {
        return None;
    }
    if !crate::app::input::camera::cursor_over_battlefield(
        platform,
        renderer,
        screen,
        match_state,
        persistence,
    ) {
        return None;
    }
    Some(cursor_native_screen(&match_state.input))
}

fn cursor_native_screen(input: &MatchInputState) -> [i32; 2] {
    input_native_screen(input)
}

fn input_native_screen(input: &crate::app::input::state::MatchInputState) -> [i32; 2] {

    let point = crate::app::match_runtime::sim_tick::screen_point_to_world_with_camera(
        (input.cursor_x, input.cursor_y),
        (input.camera_x.round(), input.camera_y.round()),
        input.zoom_level,
    );
    [point.0.floor() as i32, point.1.floor() as i32]
}

pub(crate) fn connect_at_cursor(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
) -> bool {
    let selected = selected_planning_actors(frontend, match_state);
    let Some(node) = live_hover_node(platform, renderer, frontend, match_state, persistence) else {
        return hover_native_screen(
            platform,
            renderer,
            &frontend.screen,
            match_state,
            persistence,
        )
        .is_some_and(|point| {
            match_state
                .sim_runtime
                .runtime()
                .is_some_and(|rt| rt.simulation.planning_release_refused(&selected, point))
        });
    };
    if selected.is_empty() {
        let message = match_state.input.planning.retain_clicked_node(node);
        post_help(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            persistence,
            message,
        );
        return true;
    }
    let point = cursor_native_screen(&match_state.input);
    let mut collected = false;
    if let Some(rt) = match_state.sim_runtime.write_sim(SimWrite::Command)
        && let Some(owner) = rt.simulation.control_projection().local_command_house()
    {
        for actor in rt.simulation.planning_connect_actors(&selected) {
            if let Some(record) = rt
                .simulation
                .encode_plan_connect_record_at_screen(owner, actor, point)
            {
                let command = CommandEnvelope::synchronized(record, rt.simulation.session().tick());
                collected |= rt.simulation.issue_local_command(command);
            }
            collected |= !rt.simulation.session().has_custom_control_grants();
        }
    }
    if collected && match_state.input.planning.admit_help(3, 1) {
        post_help(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            persistence,
            Some("MSG:PlanningModeLoopHelp"),
        );
    }
    true
}

pub(crate) fn delete_highlighted(match_state: &mut MatchState) -> bool {
    let Some(node) = match_state.input.planning.highlighted_node else {
        return false;
    };
    let Some(rt) = match_state.sim_runtime.write_sim(SimWrite::Command) else {
        return false;
    };
    if !rt.simulation.planning_node_exists(node) {
        return false;
    }
    if let Some(owner) = rt.simulation.control_projection().local_command_house()
        && let Some(record) = rt
            .simulation
            .encode_plan_node_delete_record_for_node(owner, node)
    {
        let command = CommandEnvelope::synchronized(record, rt.simulation.session().tick());
        rt.simulation.issue_local_command(command);
    }
    true
}

fn tactical_point(input: &MatchInputState) -> [i32; 2] {
    [
        (input.cursor_x / input.zoom_level).floor() as i32,
        (input.cursor_y / input.zoom_level).floor() as i32,
    ]
}

pub(crate) fn right_press(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
) {
    let hover = hover_node(platform, renderer, frontend, match_state, persistence);
    let empty = selected_planning_actors(frontend, match_state).is_empty();
    let point = tactical_point(&match_state.input);
    match_state.input.planning.right_press(hover, empty, point);
}

pub(crate) fn right_release(frontend: &FrontendState, match_state: &mut MatchState) {
    let empty = selected_planning_actors(frontend, match_state).is_empty();
    let point = tactical_point(&match_state.input);
    match_state.input.planning.right_release(empty, point);
}

#[cfg(all(test, tests_app_input_d_z))]
mod tests {
    use super::*;
    use crate::map::entities::EntityCategory;
    use crate::sim::combat::Health;
    use crate::sim::command::Command;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::house_state::HouseState;
    use crate::sim::world::Simulation;

    #[test]
    fn zoomed_planning_node_hit_connect_and_delete_use_drawn_logical_pixels() {
        for zoom in [0.75, 1.0, 1.25, 2.0] {
            let (mut sim, local) = populated_sim();
            let record = sim
                .encode_planning_order_record(
                    local,
                    &Command::Move {
                        entity_id: 42,
                        target_rx: 5,
                        target_ry: 7,
                    },
                    None,
                )
                .unwrap();
            let command = sim.decode_native_command_record(&record, 0).unwrap();
            assert!(sim.apply_command("Local", &command.payload, None));
            let coord = sim.planning_draw_graph(local, None, None).nodes[0].coord;
            let (x, y) = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
            let mut input = crate::app::input::state::MatchInputState::new(Default::default());
            input.camera_x = x - 100.25;
            input.camera_y = y - 80.75;
            input.zoom_level = zoom;

            input.cursor_x = (x as i32 - input.camera_x.round() as i32) as f32 * zoom;
            input.cursor_y = (y as i32 - input.camera_y.round() as i32) as f32 * zoom;
            let point = input_native_screen(&input);
            let node = sim.planning_hover_node(local, &[], point);
            assert!(node.is_some(), "zoom {zoom}");
            let connect = sim
                .encode_plan_connect_record_at_screen(local, 43, point)
                .unwrap();
            let command = sim.decode_native_command_record(&connect, 0).unwrap();
            assert!(sim.apply_command("Local", &command.payload, None));
            assert_eq!(sim.planning_paths(local).len(), 2);
            let delete = sim
                .encode_plan_node_delete_record_for_node(local, node.unwrap())
                .unwrap();
            let command = sim.decode_native_command_record(&delete, 0).unwrap();
            assert!(sim.apply_command("Local", &command.payload, None));
            assert!(sim.planning_paths(local).is_empty());
        }
    }

    #[test]
    fn empty_selection_click_retains_node_until_a_selection_or_right_click() {
        let mut input = PlanningInputState::default();
        input.restore_active(true);
        assert_eq!(
            input.retain_clicked_node(5),
            Some("MSG:PlanningModeDeleteHelp")
        );
        assert_eq!(input.retain_clicked_node(5), None, "DeleteHelp is once");
        assert_eq!(input.highlighted_node(), Some(5));

        input.right_press(Some(9), true, [10, 10]);
        assert_eq!(input.right_hover, Some(Some(9)));
        input.right_release(true, [14, 10]);
        assert_eq!(input.right_hover, None);
        assert_eq!(input.highlighted_node(), Some(5));
        input.right_press(None, true, [10, 10]);
        input.right_release(true, [13, 7]);
        assert_eq!(input.highlighted_node(), None);

        input.retain_clicked_node(5);
        input.right_press(None, false, [10, 10]);
        input.right_release(true, [10, 10]);
        assert_eq!(input.highlighted_node(), Some(5));
        assert_eq!(input.begin_frame_pass(true), None);
        assert_eq!(input.highlighted_node(), Some(5));
        input.begin_frame_pass(false);
        assert_eq!(input.highlighted_node(), None);
    }

    #[test]
    fn a_key_refusal_scolds_again_on_every_call_whatever_the_latch() {
        let mut input = PlanningInputState::default();
        assert_eq!(input.clicked_event_refusal(1), (true, 2), "Stop key");
        assert_eq!(input.clicked_event_refusal(1), (false, 1), "repeat press");
        input.end_frame_pass();
        assert_eq!(input.clicked_event_refusal(3), (true, 4), "Deploy, 3 units");
        assert_eq!(input.clicked_event_refusal(0), (false, 0));
    }

    #[test]
    fn planning_intro_shows_once_by_key_and_every_time_by_button() {
        let mut input = PlanningInputState::default();
        assert_eq!(input.intro(false, true), Some("MSG:PlanningModeIntro1Key"));
        assert_eq!(input.intro(false, true), None);
        for _ in 0..2 {
            assert_eq!(
                input.intro(true, true),
                Some("MSG:PlanningModeIntro1Button")
            );
            assert_eq!(input.intro(true, false), Some("MSG:PlanningModeIntro3"));
        }

        assert_eq!(input.intro(false, false), None);
        input.reset();
        assert_eq!(input.intro(false, false), Some("MSG:PlanningModeIntro3"));
    }

    #[test]
    fn delete_handoff_keeps_local_highlight_until_its_node_expires() {
        let mut input = PlanningInputState::default();
        input.node_deleted(2, Some(3));
        assert_eq!(input.highlighted_node(), Some(3));
        input.node_deleted(7, None);
        assert_eq!(input.highlighted_node(), Some(3));
        input.node_deleted(3, None);
        assert_eq!(input.highlighted_node(), None);
        input.node_deleted(8, Some(9));
        input.restore_active(true);
        assert_eq!(input.highlighted_node(), None);
    }

    fn populated_sim() -> (Simulation, crate::sim::intern::InternedId) {
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let kind = sim.intern("TESTUNIT");
        sim.houses_mut_for_test()
            .register(HouseState::new(local, 0, None, false, 0, 10));
        for id in [42, 43] {
            let mut entity = GameEntity::new_at_frame_zero_for_test(
                id,
                1,
                1,
                0,
                0,
                local,
                Health::new(100),
                kind,
                EntityCategory::Unit,
                0,
                5,
                false,
            );
            entity.lifecycle.set_in_limbo_for_test(false);
            sim.entities_mut_for_test().insert(entity);
        }
        (sim, local)
    }
    #[test]
    fn planning_edges_ignore_repeat_and_release_original_physical_key() {
        let mut input = PlanningInputState::default();
        assert_eq!(
            input.key_transition(true, KeyCode::KeyZ, true, false),
            Some(true)
        );
        input.active = true;
        assert_eq!(
            input.key_transition(true, KeyCode::KeyZ, true, true),
            Some(true)
        );
        assert_eq!(
            input.key_transition(false, KeyCode::ShiftLeft, false, false),
            None
        );
        assert_eq!(
            input.key_transition(false, KeyCode::KeyZ, false, false),
            Some(false)
        );
        assert_eq!(
            input.key_transition(false, KeyCode::KeyZ, false, false),
            None
        );
    }
    #[test]
    fn unsupported_planning_actions_never_fall_back_to_ordinary_execution() {
        let (mut sim, local) = populated_sim();
        for payload in [
            Command::Stop { entity_id: 42 },
            Command::Scatter { entity_id: 42 },
        ] {
            assert!(
                queue_orders_in_sim(
                    &mut sim,
                    local,
                    &[42],
                    vec![CommandEnvelope::new(local, 0, payload)],
                    None,
                )
                .is_ok_and(|added| !added)
            );
            assert!(sim.pending_command_snapshot().is_empty());
        }
    }

    #[test]
    fn planning_keeps_c4_capture_enter_and_harvest_orders() {
        let (mut sim, local) = populated_sim();
        let commands = [
            (
                17,
                Command::PlantC4 {
                    attacker_id: 42,
                    target_building_id: 43,
                },
            ),
            (
                8,
                Command::CaptureBuilding {
                    engineer_id: 42,
                    target_building_id: 43,
                },
            ),
            (
                7,
                Command::clicked_mission(
                    42,
                    crate::sim::mission::MissionType::Enter,
                    crate::sim::combat::TargetKind::Entity(43),
                ),
            ),
            (
                10,
                Command::clicked_mission(
                    42,
                    crate::sim::mission::MissionType::Harvest,
                    crate::sim::combat::TargetKind::Cell(5, 6),
                ),
            ),
        ];
        for (mission, payload) in commands {
            assert!(
                queue_orders_in_sim(
                    &mut sim,
                    local,
                    &[42],
                    vec![CommandEnvelope::new(local, 0, payload.clone())],
                    None,
                )
                .is_ok_and(|added| added),
                "lost {payload:?}"
            );
            let queued = sim.take_frame_commands_for_test();
            assert_eq!(queued.len(), 1);
            let Command::PlanningRecord { record } = &queued[0].payload else {
                panic!("ordinary order escaped planning");
            };
            assert_eq!(record.payload()[5], mission);
            assert_eq!(record.payload()[22], 1);
        }
    }

    #[test]
    fn planning_preserves_direct_building_events_and_encodes_mobile_self_clicks() {
        let (mut sim, local) = populated_sim();
        for payload in [
            Command::SetRally {
                producer_ids: vec![42],
                rx: 5,
                ry: 6,
            },
            Command::ArchiveObject {
                entity_id: 42,
                target_id: 43,
            },
            Command::SellBuilding { entity_id: 42 },
            Command::UndeployBuilding { entity_id: 42 },
            Command::MoveFlash { rx: 5, ry: 6 },
        ] {
            let envelope = CommandEnvelope::new(local, 0, payload);
            assert!(
                queue_orders_in_sim(&mut sim, local, &[42], vec![envelope.clone()], None).unwrap()
            );
            assert_eq!(sim.take_frame_commands_for_test(), vec![envelope]);
        }
        for payload in [
            Command::DeployMcv { entity_id: 42 },
            Command::ToggleInfantryDeploy { entity_id: 42 },
            Command::UnloadPassengers { transport_id: 42 },
        ] {
            assert!(
                queue_orders_in_sim(
                    &mut sim,
                    local,
                    &[42],
                    vec![CommandEnvelope::new(local, 0, payload)],
                    None,
                )
                .unwrap()
            );
            let queued = sim.take_frame_commands_for_test();
            assert_eq!(queued.len(), 1);
            let Command::PlanningRecord { record } = &queued[0].payload else {
                panic!("mobile self-click escaped Planning Mode");
            };
            let (decoded, _) =
                crate::sim::command::MegaMissionRecord::decode_planned(record).unwrap();
            assert!(matches!(
                decoded.order,
                crate::sim::command::MegaMissionOrder::Mission {
                    mission: crate::sim::mission::MissionType::Unload,
                    target: crate::sim::command::MegaMissionTarget::Null,
                    destination: crate::sim::command::MegaMissionTarget::Null,
                }
            ));
        }
    }

    fn retail_primary_planning_fixture() -> Option<(
        Simulation,
        crate::rules::retail_ini_fixture::RetailBattleRules,
        u64,
        u64,
    )> {
        let retail = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")?;
        let rules = &retail.rules;
        let mut sim = Simulation::with_seed(0x004A_BFA9);
        sim.intern_rule_type_ids(rules);
        sim.resolve_type_handles(rules);
        sim.session_mut_for_test().set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .short_game = false;
        let owner = sim.intern("Americans");
        let side = rules.country_side_index("Americans").unwrap().0;
        let mut house = HouseState::new(owner, side, Some(owner), true, 50_000, 10);
        house.project_country_mults(rules, sim.interner());
        sim.houses_mut_for_test().register(house);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        crate::sim::arena_fixture::flat_ground(&mut sim, rules);
        let first = sim
            .spawn_object("GAWEAP", "Americans", 6, 6, 0, rules)
            .expect("stock initial primary War Factory");
        let second = sim
            .spawn_object("GAWEAP", "Americans", 20, 6, 0, rules)
            .expect("stock nonprimary War Factory");
        assert!(sim.production().is_primary_factory(first));
        assert!(!sim.production().is_primary_factory(second));
        Some((sim, retail, first, second))
    }

    #[test]
    fn retail_planning_primary_selection_keeps_its_ordinary_scheduled_event() {
        use crate::sim::runtime::{SimResources, SimRuntime};
        use crate::sim::world::{FrameEffects, TickLane};

        let Some((mut sim, retail, first, second)) = retail_primary_planning_fixture() else {
            return;
        };
        let owner = sim.session().current_house().unwrap();
        let rules = retail.rules;
        let order = CommandEnvelope::new(
            owner,
            2,
            Command::TogglePrimaryFactory { entity_id: second },
        );
        assert!(
            queue_orders_in_sim(&mut sim, owner, &[second], vec![order.clone()], None).unwrap()
        );
        let (opcode, frame_stamp) = {
            let queues = sim.network_command_queues();
            let records = queues.local_records().unwrap();
            assert_eq!(records.len(), 1);
            (records[0].opcode(), records[0].frame_stamp())
        };
        assert_eq!(opcode, 0x11);
        assert_eq!(frame_stamp, sim.session().binary_frame() as i32);
        assert_eq!(
            sim.pending_command_snapshot(),
            vec![order],
            "the planning boundary preserves the Event17 target, issuer and execute tick"
        );
        assert!(sim.planning_paths(owner).is_empty());

        let resources = SimResources::new(rules);
        let mut runtime = SimRuntime {
            simulation: sim,
            resources: resources.into(),
        };

        for selected in [true, true] {
            let due = runtime.simulation.take_due_commands();
            runtime
                .advance_frame(&due, 67, TickLane::Ordinary, &mut FrameEffects::default())
                .expect("ordinary planning-active primary-selection frame");
            assert_eq!(
                runtime.simulation.production().is_primary_factory(second),
                selected
            );
            assert_eq!(
                runtime.simulation.production().is_primary_factory(first),
                !selected
            );
            assert!(runtime.simulation.planning_paths(owner).is_empty());
        }
        assert!(runtime.simulation.pending_command_snapshot().is_empty());
    }

    #[test]
    fn planning_producer_streams_resolved_moves_in_selection_order() {
        let (mut sim, local) = populated_sim();
        let orders: Vec<_> = [43, 42]
            .into_iter()
            .map(|entity_id| {
                CommandEnvelope::new(
                    local,
                    17,
                    Command::Move {
                        entity_id,
                        target_rx: 5,
                        target_ry: 7,
                    },
                )
            })
            .collect();
        assert!(queue_orders_in_sim(&mut sim, local, &[43, 42], orders.clone(), None).unwrap());
        let pending = sim.pending_command_snapshot();
        assert_eq!(pending.len(), 2);
        for (planned, ordinary) in pending.iter().zip(&orders) {
            assert_eq!(planned.owner, ordinary.owner);
            assert_eq!(planned.execute_tick, ordinary.execute_tick);
            assert_eq!(
                planned.payload,
                Command::PlanningRecord {
                    record: sim
                        .encode_planning_order_record(local, &ordinary.payload, None)
                        .unwrap()
                }
            );
        }
        assert!(
            sim.entities()
                .get(42)
                .unwrap()
                .navigation
                .nav_com()
                .is_none()
        );
        assert!(
            sim.entities()
                .get(43)
                .unwrap()
                .navigation
                .nav_com()
                .is_none()
        );
    }

    #[test]
    fn fixture_activation_does_not_retain_physical_key() {
        let mut input = PlanningInputState::default();
        input.key_transition(true, KeyCode::KeyZ, true, false);
        input.restore_active(true);
        assert!(input.active());
        assert!(!input.owns_key(KeyCode::KeyZ));
        input.key_transition(true, KeyCode::KeyZ, true, false);
        input.node_deleted(99, Some(7));
        assert!(input.owns_key(KeyCode::KeyZ));
        input.reset();
        assert!(!input.active());
        assert!(!input.owns_key(KeyCode::KeyZ));
        assert_eq!(input.highlighted_node(), None);
    }

    #[test]
    fn planning_refusal_is_latched_until_the_frame_pass() {
        let mut input = PlanningInputState::default();
        assert!(input.admit_refusal());
        assert!(!input.admit_refusal());
        input.refusal_latched = false;
        assert!(input.admit_refusal());
        input.restore_active(true);
        assert!(input.admit_refusal());
    }

    #[test]
    fn a_queued_append_message_posts_under_the_latch_then_the_latch_resets() {
        let mut input = PlanningInputState::default();
        input.frame_pass_message = Some(PlanningAppendMessage::NodeMaximum);
        assert!(input.admit_refusal(), "an earlier refusal this frame");
        assert_eq!(
            input.begin_frame_pass(true),
            Some(PlanningAppendMessage::NodeMaximum)
        );
        assert!(!input.admit_refusal(), "the queued post shares AC4C08");
        assert_eq!(input.begin_frame_pass(true), None, "consumed once");
        input.end_frame_pass();
        assert!(input.admit_refusal(), "0x0063753F resets the latch");
    }
}
