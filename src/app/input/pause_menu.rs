use crate::app::App;
use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::performance_overlay::PerformanceOverlay;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::session::{PauseEventLimiters, SessionMode, WallBucketTimer};
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::audio::sfx::SfxPlayer;
use crate::ui::main_menu_dialogs::OptionsDialogState;
use crate::ui::main_menu_dialogs::options::shell::{IN_GAME_KEYBOARD_HELP, LauncherOptionsLayout};
use crate::ui::main_menu_dialogs::options::{
    Category, LauncherCheckboxId, LauncherOptionsEvent, LauncherOptionsPacked,
    LauncherParentResult, LauncherTrackbarId,
};
use crate::ui::pause_menu::InGameMenuState;
use crate::ui::shell::page::PageEvent;
use crate::ui::shell::pause_menu::{
    self, InternetSlider, PauseMenuButton, PauseMenuButtonState, PauseMenuLayout,
    PauseMenuTemplate,
};
use crate::ui::skirmish_shell::SavedSeedMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct InternetPauseControls {

    pub(crate) positions: [i32; 2],
}

impl InternetPauseControls {

    pub(crate) fn open(latency_fudge: i32, game_speed: i32) -> Self {
        Self {
            positions: [
                InternetSlider::Connection.range().set_up(3 - latency_fudge),
                InternetSlider::Speed.range().set_up(
                    crate::ui::shell::game_speed::SpeedContext::Network.visual_position(game_speed),
                ),
            ],
        }
    }

    pub(crate) fn value_caption(&self, slider: InternetSlider) -> (&'static str, &'static str) {
        slider.value_caption(self.positions[slider as usize])
    }

    fn set(&mut self, slider: InternetSlider, position: i32) -> bool {
        let stored = &mut self.positions[slider as usize];
        if *stored == position {
            return false;
        }
        *stored = position;
        true
    }
}

#[derive(Debug)]
pub(crate) struct InGameOptionsPage {
    pub(crate) dialog: OptionsDialogState,

    opened: LauncherOptionsPacked,

    opened_profile: RetailOptionsProfile,

    game_speed_shown: bool,
    opened_speed_position: u8,
}

impl InGameOptionsPage {

    fn untouched(&self, profile: &RetailOptionsProfile) -> bool {
        self.dialog.pack() == self.opened && *profile == self.opened_profile
    }

    fn moved_speed_position(&self) -> Option<u8> {
        let position = self.dialog.trackbar_position(LauncherTrackbarId::GameSpeed);
        (self.game_speed_shown && position != self.opened_speed_position).then_some(position)
    }
}

fn refit_match(
    platform: &PlatformState,
    renderer: &mut RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
) {
    App::sync_zoom_pass(platform, renderer, &persistence.options_profile);
    crate::app::presentation::sidebar_render::refresh_sidebar_projection(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        audio,
        persistence,
    );
}

pub(crate) fn current_template(presentation: &MatchPresentationState) -> PauseMenuTemplate {
    presentation.pause_menu_template
}

fn select_template(match_state: &MatchState) -> PauseMenuTemplate {
    let mode = match_state.session_mode();
    let local_defeated = match_state
        .sim_runtime
        .runtime()
        .is_some_and(|runtime| runtime.simulation.local_player_defeated());
    PauseMenuTemplate::select(
        mode.is_single_player(),
        mode == SessionMode::Jol,
        local_defeated,
    )
}

pub(crate) fn current_layout(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> Option<PauseMenuLayout> {
    let (width, height) = crate::app::frontend::skirmish_shell_render::in_game_shell_size(
        platform,
        renderer,
        &frontend.screen,
        &match_state.match_presentation,
        persistence,
    );
    let template = current_template(&match_state.match_presentation);
    let category = match_state
        .match_presentation
        .options_page
        .as_ref()
        .map(|page| page.dialog.category());

    Some(PauseMenuLayout::for_headquarters(
        width,
        height,
        template,
        category.is_some_and(|category| category != Category::GameControls),
        multiplayer_control(match_state).is_some(),
        template == PauseMenuTemplate::Internet && match_state.jol_match.is_none()
            && matches!(category, None | Some(Category::Gameplay)),
    ))
}

pub(crate) fn options_page_layout(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> Option<LauncherOptionsLayout> {
    let page = match_state.match_presentation.options_page.as_ref()?;
    let size = crate::app::frontend::skirmish_shell_render::in_game_shell_size(
        platform,
        renderer,
        &frontend.screen,
        &match_state.match_presentation,
        persistence,
    );
    let battle = App::match_zoom_geometry(platform, &renderer.gpu, &persistence.options_profile);
    let menu = current_layout(platform, renderer, frontend, match_state, persistence)?;
    Some(
        LauncherOptionsLayout::in_game(
            size,
            menu.page_column(),
            page.dialog.category(),
            current_template(&match_state.match_presentation) == PauseMenuTemplate::Internet,
            menu.internet.is_some(),
            page.game_speed_shown,
            menu.button(PauseMenuButton::Keyboard).is_none(),
            (renderer.gpu.config.width, renderer.gpu.config.height),
        )
        .with_battle_frame((battle.src_width, battle.src_height))
        .fit_battle_controls(menu.title, menu.footer, if menu.internet.is_some() { 208 } else { 91 }),
    )
}

fn run_options_page(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
    diag: &DiagnosticsState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &mut ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &mut PersistenceState,
) {
    let Some(page) = match_state.match_presentation.options_page.as_mut() else {
        return;
    };
    let output = page.dialog.drain_output();
    let edit_layout = output
        .events
        .contains(&LauncherOptionsEvent::EditLayoutRequested);

    let child = output
        .events
        .iter()
        .find_map(|event| match event {
            LauncherOptionsEvent::InGameKeyboardRequested => Some(InGameMenuState::Keyboard),
            LauncherOptionsEvent::InGameSoundRequested => Some(InGameMenuState::Sound),
            _ => None,
        })
        .or((output.result == Some(LauncherParentResult::Keyboard))
            .then_some(InGameMenuState::Keyboard));
    let refit = output.events.iter().any(|event| {
        matches!(
            event,
            LauncherOptionsEvent::ZoomSelected(_)
                | LauncherOptionsEvent::SidebarSelected(_)
                | LauncherOptionsEvent::SidebarColumnsSelected(_)
                | LauncherOptionsEvent::Toggled(
                    LauncherCheckboxId::OriginalShape
                        | LauncherCheckboxId::HdRadar
                        | LauncherCheckboxId::SmoothSidebar,
                    _
                )
        )
    });
    let language = App::run_launcher_options_events(
        platform,
        renderer,
        frontend,
        match_state,
        process_assets,
        audio,
        persistence,
        output.cues,
        output.events,
    );
    if refit {
        refit_match(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
        );
    }
    if language {
        let labels = App::launcher_options_labels(frontend.shell_route, process_assets);
        if let Some(page) = match_state.match_presentation.options_page.as_mut() {
            page.dialog.set_labels(labels);
        }
    }

    match child {
        Some(InGameMenuState::Keyboard) => crate::app::input::keyboard::open(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            crate::ui::shell::keyboard::KeyboardParent::GameControls,
        ),
        Some(InGameMenuState::Sound) => crate::app::input::sound::open(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
        ),
        _ => {}
    }

    if edit_layout {
        activate(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            PauseMenuButton::Resume,
        );
        crate::app::input::layout_edit::start(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            &mut audio.sfx_player,
            persistence,
        );
    }
}

fn options_page_pointer(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
    diag: &DiagnosticsState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &mut ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &mut PersistenceState,
    pressed: Option<bool>,
) -> bool {
    let Some(layout) = options_page_layout(platform, renderer, frontend, match_state, persistence)
    else {
        return false;
    };
    let (x, y) = crate::app::frontend::skirmish_shell_render::in_game_shell_cursor(
        platform,
        renderer,
        &frontend.screen,
        match_state,
        persistence,
    );
    let Some(page) = match_state.match_presentation.options_page.as_mut() else {
        return false;
    };
    let was_taken = page.dialog.shell_pointer_taken();
    match pressed {
        Some(true) => page.dialog.shell_mouse_down(x, y, &layout),
        Some(false) => page.dialog.shell_mouse_up(x, y, &layout),
        None => page.dialog.shell_mouse_move(x, y, &layout),
    }
    run_options_page(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        audio,
        persistence,
    );
    was_taken || match_state.match_presentation.options_page.is_none()
}

pub(crate) fn back_from_options(presentation: &mut MatchPresentationState) -> bool {
    let Some(page) = presentation.options_page.as_mut() else {
        return false;
    };
    if page.dialog.category() == Category::GameControls {
        return false;
    }
    page.dialog.select_category(Category::GameControls);
    true
}

pub(crate) fn close_options_list(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
    diag: &DiagnosticsState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &mut ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &mut PersistenceState,
) -> bool {
    let closed = match_state
        .match_presentation
        .options_page
        .as_mut()
        .is_some_and(|page| page.dialog.shell_close_list());
    if closed {
        run_options_page(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
        );
    }
    closed
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct MultiplayerPauseControl {

    pub(crate) caption: &'static str,
    pub(crate) enabled: bool,

    pub(crate) status: Option<&'static str>,
}



pub(crate) fn multiplayer_control(_: &MatchState) -> Option<MultiplayerPauseControl> {
    None
}


pub(crate) fn toggle_multiplayer_pause(
    _: &crate::app::state::PlatformWindow,
    _: &mut MatchState,
) -> bool {
    false
}



#[cfg(test)]
fn chat_command_for(
    control: Option<MultiplayerPauseControl>,
    paused: bool,
    want: bool,
) -> (bool, Option<&'static str>) {
    match control {
        None => (false, Some("JIM:PauseNotAvailable")),
        Some(control) if !control.enabled || paused == want => (false, control.status),
        Some(_) if want => (true, Some("JIM:PauseRequested")),
        Some(_) => (true, Some("JIM:ResumeRequested")),
    }
}

pub(crate) fn chat_command(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    want: bool,
) {
    let answer = {
        let _ = want;
        Some("JIM:PauseNotAvailable")
    };
    if let Some(label) = answer {
        crate::app::input::messages::post_chat_command_answer(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            sfx_player,
            persistence,
            &crate::i18n::tr(label),
        );
    }
}

fn current_game_speed(sim_runtime: &SimHost) -> i32 {
    sim_runtime.runtime().map_or(0, |runtime| {
        runtime.simulation.session().game_options().game_speed
    })
}

pub(crate) fn on_open(
    platform: &PlatformState,
    performance_overlay: &PerformanceOverlay,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    launcher_audio_available: bool,
    options_profile: &RetailOptionsProfile,
) {
    match_state.match_presentation.pause_menu_template = select_template(match_state);
    match_state.match_presentation.internet_pause = InternetPauseControls::open(
        match_state.session.latency_fudge(),
        current_game_speed(&match_state.sim_runtime),
    );

    let category = match_state
        .match_presentation
        .options_page_category
        .unwrap_or(Category::GameControls);

    crate::app::input::in_game_options::on_open(frontend, match_state);
    let options = &match_state.match_presentation.in_game_options;
    let (context, game_speed_shown) = (options.speed_context, !options.game_speed_hidden);
    let speed_position = u8::try_from(options.game_speed_position()).unwrap_or(0);
    let label = |key: &str, fallback: &str| process_assets.csf_label(key, fallback);
    let speed_names = (0..=options.game_speed_fastest as i32)
        .map(|position| label(context.label_key(context.stored_speed(position)), ""))
        .collect();
    let speed_caption = label("GUI:GameSpeed", "Game Speed");
    let sound_label = label("GUI:Sound", "Sound");
    let mut dialog = App::launcher_options_from_state(
        platform,
        performance_overlay,
        frontend.shell_route,
        process_assets,
        launcher_audio_available,
        options_profile,
    );
    dialog.set_in_game_controls(speed_caption, speed_names, speed_position, sound_label);
    dialog.select_category(category);
    let opened = dialog.pack();
    let opened_profile = options_profile.clone();
    match_state.match_presentation.options_page = Some(InGameOptionsPage {
        opened_speed_position: dialog.trackbar_position(LauncherTrackbarId::GameSpeed),
        dialog,
        opened,
        opened_profile,
        game_speed_shown,
    });
}

pub(crate) fn on_close(
    platform: &mut PlatformState,
    renderer: &RendererState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &mut PersistenceState,
) {
    close_page(
        platform,
        renderer,
        frontend,
        match_state,
        process_assets,
        audio,
        persistence,
        true,
    );
}

pub(crate) fn on_match_end(
    platform: &mut PlatformState,
    renderer: &RendererState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &mut PersistenceState,
) {
    close_page(
        platform,
        renderer,
        frontend,
        match_state,
        process_assets,
        audio,
        persistence,
        false,
    );
}

fn close_page(
    platform: &mut PlatformState,
    renderer: &RendererState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &mut PersistenceState,
    apply_speed: bool,
) {
    let Some(page) = match_state.match_presentation.options_page.take() else {
        return;
    };
    match_state.match_presentation.options_page_category = Some(page.dialog.category());

    let context = match_state.match_presentation.in_game_options.speed_context;
    let speed = page
        .moved_speed_position()
        .filter(|_| apply_speed)
        .map(|position| context.stored_speed(i32::from(position)));
    if let Some(stored) = speed {
        let options = &mut match_state.match_presentation.in_game_options;
        options.game_speed = u32::try_from(stored).unwrap_or(0);
        persistence.options_profile.game_speed = stored;
        crate::app::persistence::options::apply_in_game_speed(match_state);
    }
    if speed.is_some() || !page.untouched(&persistence.options_profile) {
        App::commit_in_game_options_page(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            page.dialog,
            page.opened,
        );
    }
}



pub(crate) fn button_states(match_state: &MatchState) -> [PauseMenuButtonState; 8] {
    let ui = &match_state.match_presentation.dialog_ui;
    let template = current_template(&match_state.match_presentation);

    let has_saves = match_state.match_presentation.pause_menu_has_saves;
    let controls_page = match_state
        .match_presentation
        .options_page
        .as_ref()
        .is_some_and(|page| page.dialog.category() == Category::GameControls);
    PauseMenuButton::ALL.map(|button| PauseMenuButtonState {
        pressed: super::dialog_page::pressed(ui, template.id(button)),

        highlighted: button == PauseMenuButton::GameControls && controls_page,
        enabled: if button == PauseMenuButton::SharedPause {
            multiplayer_control(match_state).is_some_and(|control| control.enabled)
        } else {
            has_saves || !matches!(button, PauseMenuButton::Load | PauseMenuButton::Delete)
        },
    })
}

pub(crate) fn hovered_help(presentation: &MatchPresentationState) -> Option<&str> {
    if let Some(help) = presentation
        .options_page
        .as_ref()
        .and_then(|page| page.dialog.shell_status_help())
    {
        return Some(help);
    }
    super::dialog_page::help(&presentation.dialog_ui, None)
}

fn sync_values(
    gui: &mut jimao_gui::Gui,
    root: jimao_gui::NodeId,
    template: PauseMenuTemplate,
    states: &[PauseMenuButtonState; 8],
    positions: [i32; 2],
) {
    use crate::ui::shell::page::set;
    use jimao_gui::{Prop, Value};

    for button in PauseMenuButton::ALL
        .into_iter()
        .filter(|b| template.id(*b) != 0)
    {
        let (id, look) = (template.id(button), states[button as usize]);
        set(gui, root, id, Prop::Enabled, Value::Bool(look.enabled));
        set(gui, root, id, Prop::Toggled, Value::Bool(look.highlighted));
    }
    for slider in InternetSlider::ALL {
        let position = Value::Int(positions[slider as usize]);
        set(gui, root, slider.id(), Prop::Pos, position);
    }
}

pub(crate) fn sync(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    states: &[PauseMenuButtonState; 8],
) -> Option<(PauseMenuLayout, Option<LauncherOptionsLayout>)> {
    let layout = current_layout(platform, renderer, frontend, match_state, persistence)?;
    let page_layout = options_page_layout(platform, renderer, frontend, match_state, persistence);
    if let (Some(page_layout), Some(page)) = (
        &page_layout,
        match_state.match_presentation.options_page.as_mut(),
    ) {
        page.dialog.shell_sync(page_layout);
    }
    let template = layout.template;
    let positions = match_state.match_presentation.internet_pause.positions;
    super::dialog_page::sync_dialog(
        &mut match_state.match_presentation.dialog_ui,
        template.dialog(),
        || pause_menu::spec(template, positions, IN_GAME_KEYBOARD_HELP),
        |id| layout.rect(id),
        |gui, root| sync_values(gui, root, template, states, positions),
    );
    Some((layout, page_layout))
}

pub(super) fn pointer(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
    diag: &DiagnosticsState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &mut ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &mut PersistenceState,
    down: Option<bool>,
) {
    let Some(layout) = current_layout(platform, renderer, frontend, match_state, persistence)
    else {
        return;
    };
    if options_page_pointer(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        audio,
        persistence,
        down,
    ) {
        return;
    }
    let states = button_states(match_state);
    let template = layout.template;
    let positions = match_state.match_presentation.internet_pause.positions;
    let event = super::dialog_page::shell_event(
        platform,
        renderer,
        &frontend.screen,
        match_state,
        persistence,
        down,
    );
    let ui = &mut match_state.match_presentation.dialog_ui;
    let rect = |id| {
        let enabled = template
            .button(id)
            .is_none_or(|button| states[button as usize].enabled);
        layout.rect(id).filter(|_| enabled)
    };
    let events = super::dialog_page::route(
        ui,
        template.dialog(),
        || pause_menu::spec(template, positions, IN_GAME_KEYBOARD_HELP),
        rect,
        |gui, root| sync_values(gui, root, template, &states, positions),
        event,
    );

    for event in super::dialog_page::play_cues(
        frontend,
        match_state,
        process_assets,
        &mut audio.sfx_player,
        events,
    ) {
        match event {
            PageEvent::Activated(id) => {
                if let Some(button) = template.button(id) {
                    activate(
                        platform,
                        renderer,
                        diag,
                        frontend,
                        match_state,
                        process_assets,
                        audio,
                        persistence,
                        button,
                    );
                }
            }

            PageEvent::Slid {
                id,
                value,
                final_: false,
            } => {
                if let Some(slider) = InternetSlider::from_id(id)
                    && match_state
                        .match_presentation
                        .internet_pause
                        .set(slider, value)
                {
                    App::play_page_cue(
                        frontend,
                        match_state,
                        process_assets,
                        &mut audio.sfx_player,
                        crate::ui::shell::page::PageCue::ListClick,
                    );
                }
            }
            _ => {}
        }
    }
}

fn activate(
    platform: &mut PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &mut PersistenceState,
    button: PauseMenuButton,
) {
    match button {

        PauseMenuButton::GameControls => {
            if let Some(page) = match_state.match_presentation.options_page.as_mut() {
                page.dialog.select_category(Category::GameControls);
            }
        }
        PauseMenuButton::Resume => {
            resume_internet_events(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                &mut audio.sfx_player,
                persistence,
            );
            App::enter_in_game_menu_state(
                platform,
                renderer,
                frontend,
                match_state,
                process_assets,
                audio,
                persistence,
                InGameMenuState::Closed,
            )
        }

        PauseMenuButton::Abort => {
            if match_state
                .sim_runtime
                .runtime()
                .is_some_and(|runtime| runtime.simulation.session().jol_tournament_game())
            {
                crate::app::input::surrender::open(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    process_assets,
                    audio,
                    persistence,
                );
            } else {
                App::enter_in_game_menu_state(
                    platform,
                    renderer,
                    frontend,
                    match_state,
                    process_assets,
                    audio,
                    persistence,
                    InGameMenuState::AbortConfirm,
                )
            }
        }
        PauseMenuButton::Load => App::open_saved_game_browser(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            SavedSeedMode::Load,
        ),
        PauseMenuButton::Save => App::open_saved_game_browser(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            SavedSeedMode::Save,
        ),
        PauseMenuButton::Delete => App::open_saved_game_browser(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            SavedSeedMode::Delete,
        ),
        PauseMenuButton::SharedPause => {
            toggle_multiplayer_pause(&platform.window, match_state);
        }

        PauseMenuButton::Keyboard => crate::app::input::keyboard::open(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            crate::ui::shell::keyboard::KeyboardParent::GameControls,
        ),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct InternetResume {
    pub(crate) latency_fudge: Option<i32>,
    pub(crate) game_speed: Option<i32>,
}

pub(crate) fn internet_resume(
    controls: &InternetPauseControls,
    latency_fudge: i32,
    game_speed: i32,
    limiters: &mut PauseEventLimiters,
    now_bucket: u32,
    relay_paced: bool,
) -> InternetResume {
    let mut out = InternetResume::default();
    if relay_paced {
        return out;
    }
    let fudge = 3 - controls.positions[InternetSlider::Connection as usize];
    if fudge != latency_fudge {
        if limiters.latency.remaining(now_bucket) == 0 {
            limiters.latency =
                WallBucketTimer::start(now_bucket, PauseEventLimiters::COOLDOWN_BUCKETS);
            out.latency_fudge = Some(fudge);
        } else {
            log::info!("Ignoring latency change to avoid congestion");
        }
    }
    let speed = crate::ui::shell::game_speed::SpeedContext::Network
        .stored_speed(controls.positions[InternetSlider::Speed as usize]);
    if speed != game_speed {
        if limiters.speed.remaining(now_bucket) == 0 {
            limiters.speed =
                WallBucketTimer::start(now_bucket, PauseEventLimiters::COOLDOWN_BUCKETS);
            out.game_speed = Some(speed);
        } else {
            log::info!("Ignoring speed change to avoid congestion");
        }
    }
    out
}

fn resume_internet_events(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
) {
    let local_defeated = match_state
        .sim_runtime
        .runtime()
        .is_some_and(|runtime| runtime.simulation.local_player_defeated());
    if current_template(&match_state.match_presentation) != PauseMenuTemplate::Internet
        || match_state.session_mode() != SessionMode::Jol
        || match_state.jol_match.is_some()
        || local_defeated
    {
        return;
    }
    let controls = match_state.match_presentation.internet_pause;
    let latency_fudge = match_state.session.latency_fudge();
    let game_speed = current_game_speed(&match_state.sim_runtime);
    let now_bucket = crate::app::match_runtime::frame_pacer::wall_clock_bucket();
    let relay_paced = false;
    let resume = internet_resume(
        &controls,
        latency_fudge,
        game_speed,
        match_state.session.pause_event_limiters_mut(),
        now_bucket,
        relay_paced,
    );
    let Some(owner) = crate::app::input::commands::preferred_local_owner(match_state) else {
        return;
    };

    if let Some(value) = resume.latency_fudge {
        crate::app::input::commands::schedule_command(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            sfx_player,
            persistence,
            &owner,
            crate::sim::command::Command::SetLatencyFudge { value },
        );
    }
    if let Some(speed) = resume.game_speed {
        crate::app::input::commands::schedule_command(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            sfx_player,
            persistence,
            &owner,
            crate::sim::command::Command::LiveGameSpeed { speed: speed as u8 },
        );
    }
}

#[cfg(all(test, tests_app_input_d_z))]
mod tests {
    use super::*;

    #[test]
    fn only_a_moved_control_or_live_change_commits_the_page() {
        use crate::ui::main_menu_dialogs::options::{LauncherOptionsLabels, LauncherTrackbarId};
        let profile = RetailOptionsProfile::default();
        let dialog = crate::app::persistence::options::launcher::launcher_dialog_from_profile(
            &profile,
            LauncherOptionsLabels::resolve(&|_| None),
            false,
            false,
            true,
            Vec::new(),
        );
        let opened = dialog.pack();
        let mut page = InGameOptionsPage {
            dialog,
            opened,
            opened_profile: profile.clone(),
            game_speed_shown: true,
            opened_speed_position: 0,
        };
        assert!(page.untouched(&profile));
        assert_eq!(page.moved_speed_position(), None);

        page.dialog
            .set_in_game_controls(String::new(), Vec::new(), 6, String::new());
        assert_eq!(page.moved_speed_position(), Some(6));
        page.game_speed_shown = false;
        assert_eq!(page.moved_speed_position(), None);
        page.game_speed_shown = true;
        page.dialog
            .set_in_game_controls(String::new(), Vec::new(), 0, String::new());

        page.dialog.select_category(Category::Display);
        assert!(page.untouched(&profile), "a page only shows other controls");

        let live = RetailOptionsProfile {
            shift_queue: !profile.shift_queue,
            ..profile.clone()
        };
        assert!(!page.untouched(&live), "a list or box that applies at once");

        let row = |row| crate::ui::shell::geom::RectPx::new(653, 227 + row * 25, 125, 25);
        let column: Vec<_> = (0..8).map(row).collect();
        let layout = LauncherOptionsLayout::in_game(
            (800, 600),
            &column,
            Category::Display,
            false,
            false,
            true,
            false,
            (800, 600),
        );
        let detail = layout
            .trackbar_rect(LauncherTrackbarId::Detail)
            .expect("Visual Details is on this page");
        let (x, y) = (detail.x + 5, detail.y + detail.h - 3);
        page.dialog.shell_mouse_down(x, y, &layout);
        page.dialog.shell_mouse_up(x, y, &layout);
        assert!(!page.untouched(&profile), "a control the close commits");
    }



    #[test]
    fn ff_init_projects_latency_and_speed_onto_the_trackbars() {
        let controls = InternetPauseControls::open(1, 3);
        assert_eq!(controls.positions, [2, 3]);

        assert_eq!(
            controls.value_caption(InternetSlider::Connection).0,
            "TXT_GOOD_CONNECTION"
        );
        assert_eq!(
            controls.value_caption(InternetSlider::Speed).0,
            "TXT_MEDIUM"
        );

        assert_eq!(InternetPauseControls::open(5, 9).positions, [0, 0]);
    }

    #[test]
    fn a_changed_position_updates_the_right_static() {
        let mut controls = InternetPauseControls::open(1, 3);
        assert!(!controls.set(InternetSlider::Speed, 3));
        assert!(controls.set(InternetSlider::Speed, 7));
        assert_eq!(
            controls.value_caption(InternetSlider::Speed).0,
            "JIM:GameSpeed90"
        );
        assert!(controls.set(InternetSlider::Connection, 0));
        assert_eq!(
            controls.value_caption(InternetSlider::Connection).0,
            "TXT_WORST_CONNECTION"
        );
    }

    #[test]
    fn resume_rate_limits_each_event_for_900_buckets() {
        let mut limiters = PauseEventLimiters::default();
        let mut controls = InternetPauseControls::open(1, 3);

        assert_eq!(
            internet_resume(&controls, 1, 3, &mut limiters, 100, false),
            InternetResume::default()
        );
        controls.set(InternetSlider::Connection, 3);
        controls.set(InternetSlider::Speed, 5);
        assert_eq!(
            internet_resume(&controls, 1, 3, &mut limiters, 100, false),
            InternetResume {
                latency_fudge: Some(0),
                game_speed: Some(1),
            }
        );

        assert_eq!(
            internet_resume(&controls, 2, 4, &mut limiters, 999, false),
            InternetResume::default()
        );
        assert_eq!(
            internet_resume(&controls, 2, 4, &mut limiters, 1000, false),
            InternetResume {
                latency_fudge: Some(0),
                game_speed: Some(1),
            }
        );
    }

    #[test]
    fn a_relay_paced_match_sends_neither_slider_event() {
        let mut limiters = PauseEventLimiters::default();
        let mut controls = InternetPauseControls::open(1, 3);
        controls.set(InternetSlider::Connection, 3);
        controls.set(InternetSlider::Speed, 5);
        assert_eq!(
            internet_resume(&controls, 1, 3, &mut limiters, 100, true),
            InternetResume::default()
        );

        assert_eq!(
            internet_resume(&controls, 1, 3, &mut limiters, 101, false),
            InternetResume {
                latency_fudge: Some(0),
                game_speed: Some(1),
            }
        );
    }
}
