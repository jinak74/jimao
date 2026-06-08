use jimao_gui::{Gui, InputEvent, MouseButton, NodeId, NodeKind, NodeSpec};

use crate::app::App;
use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::audio::sfx::SfxPlayer;
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::RectPx;
use crate::ui::shell::page::{self, PageEvent};

pub(crate) fn event_at(x: i32, y: i32, down: Option<bool>) -> InputEvent {
    let button = MouseButton::Left;
    match down {
        None => InputEvent::PointerMove { x, y },
        Some(true) => InputEvent::PointerDown { x, y, button },
        Some(false) => InputEvent::PointerUp { x, y, button },
    }
}

pub(crate) fn shell_event(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
    down: Option<bool>,
) -> InputEvent {
    let (x, y) = crate::app::frontend::skirmish_shell_render::in_game_shell_cursor(
        platform,
        renderer,
        screen,
        match_state,
        persistence,
    );
    event_at(x, y, down)
}

pub(crate) fn route(
    ui: &mut DialogController,
    dialog: DialogResourceId,
    nodes: impl FnOnce() -> NodeSpec,
    rect_of: impl Fn(u16) -> Option<RectPx>,
    sync: impl FnOnce(&mut Gui, NodeId),
    event: InputEvent,
) -> Vec<PageEvent> {
    sync_dialog(ui, dialog, nodes, rect_of, sync);
    ui.on_input(event);
    let events = ui.drain_events();
    page::page_events(ui.gui(), events)
}

pub(crate) fn sync_dialog(
    ui: &mut DialogController,
    dialog: DialogResourceId,
    nodes: impl FnOnce() -> NodeSpec,
    rect_of: impl Fn(u16) -> Option<RectPx>,
    sync: impl FnOnce(&mut Gui, NodeId),
) {
    ui.ensure_active(dialog);
    crate::ui::shell::menu_page::sync_nodes(ui, dialog, nodes, rect_of, &[]);
    if let Some(root) = ui.root_in(dialog) {
        sync(ui.gui_mut(), root);
    }
}

pub(crate) fn no_sync(_: &mut Gui, _: NodeId) {}

pub(crate) struct InGameDialog {
    pub(crate) id: DialogResourceId,

    pub(crate) title: Option<(&'static str, &'static str)>,

    pub(crate) lower: (u16, (&'static str, &'static str)),

    pub(crate) label: &'static str,

    pub(crate) ui: fn(&MatchPresentationState) -> Option<&DialogController>,
    pub(crate) ui_mut: fn(&mut MatchPresentationState) -> Option<&mut DialogController>,

    pub(crate) own_checkbox_sound: bool,

    pub(crate) help_under_held: bool,

    pub(crate) help_fallback: fn(&str) -> &'static str,
}

impl InGameDialog {

    pub(crate) fn sync(
        &self,
        presentation: &mut MatchPresentationState,
        nodes: impl FnOnce() -> NodeSpec,
        rect_of: impl Fn(u16) -> Option<RectPx>,
        sync: impl FnOnce(&mut Gui, NodeId),
    ) {
        if let Some(ui) = (self.ui_mut)(presentation) {
            sync_dialog(ui, self.id, nodes, rect_of, sync);
        }
    }

    pub(crate) fn route(
        &self,
        platform: &PlatformState,
        renderer: &RendererState,
        frontend: &FrontendState,
        match_state: &mut MatchState,
        process_assets: &ProcessAssets,
        sfx_player: &mut Option<SfxPlayer>,
        persistence: &PersistenceState,
        down: Option<bool>,
        nodes: impl FnOnce() -> NodeSpec,
        rect_of: impl Fn(u16) -> Option<RectPx>,
        sync: impl FnOnce(&mut Gui, NodeId),
    ) -> Vec<PageEvent> {
        let event = shell_event(
            platform,
            renderer,
            &frontend.screen,
            match_state,
            persistence,
            down,
        );
        let Some(ui) = (self.ui_mut)(&mut match_state.match_presentation) else {
            return Vec::new();
        };
        let mut events = route(ui, self.id, nodes, rect_of, sync, event);
        if self.own_checkbox_sound {
            events.retain(|event| *event != PageEvent::Cue(page::PageCue::Checkbox));
        }
        play_cues(frontend, match_state, process_assets, sfx_player, events)
    }
}

pub(crate) fn shared_ui(presentation: &MatchPresentationState) -> Option<&DialogController> {
    Some(&presentation.dialog_ui)
}

pub(crate) fn shared_ui_mut(
    presentation: &mut MatchPresentationState,
) -> Option<&mut DialogController> {
    Some(&mut presentation.dialog_ui)
}

pub(crate) fn layout<L>(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
    layout: impl FnOnce(i32, i32, crate::ui::shell::in_game_shell::InGameShellLayout, [i32; 2]) -> L,
) -> Option<L> {
    Some(
        crate::app::frontend::skirmish_shell_render::current_in_game_shell_layout(
            platform,
            renderer,
            frontend,
            match_state,
            persistence,
        )?
        .place(layout),
    )
}

pub(crate) fn in_game_pointer(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
    diag: &DiagnosticsState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &mut ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &mut PersistenceState,
    menu: crate::ui::pause_menu::InGameMenuState,
    down: Option<bool>,
) {
    use crate::ui::pause_menu::InGameMenuState;
    match menu {
        InGameMenuState::Menu => super::pause_menu::pointer(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            down,
        ),
        InGameMenuState::AbortConfirm => super::abort::pointer(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            down,
        ),
        InGameMenuState::Surrender => super::surrender::pointer(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            down,
        ),
        InGameMenuState::Sound => super::sound::pointer(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            down,
        ),
        InGameMenuState::Diplomacy => super::diplomacy::pointer(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            down,
        ),
        InGameMenuState::MissionBriefing => super::restate::pointer(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            down,
        ),
        _ => {}
    }
}

pub(crate) fn play_cues(
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    events: Vec<PageEvent>,
) -> Vec<PageEvent> {
    let mut rest = Vec::with_capacity(events.len());
    for event in events {
        match event {
            PageEvent::Cue(cue) => {
                App::play_page_cue(frontend, match_state, process_assets, sfx_player, cue)
            }
            event => rest.push(event),
        }
    }
    rest
}

pub(crate) fn pressed(ui: &DialogController, id: u16) -> bool {
    let gui = ui.gui();
    let Some(root) = ui.top_id().and_then(|dialog| ui.root_in(dialog)) else {
        return false;
    };
    gui.find_id(root, id.into())
        .is_some_and(|node| gui.shows_pressed(node))
}

pub(crate) fn hovered(ui: &DialogController) -> Option<u16> {
    u16::try_from(ui.gui().id_of(ui.gui().hovered()?)?).ok()
}

pub(crate) fn help(ui: &DialogController, under: Option<(i32, i32)>) -> Option<&str> {
    let gui = ui.gui();
    let held = gui
        .pressed()
        .filter(|node| gui.tree().kind(*node) == Ok(NodeKind::Trackbar));
    let node = match (held, under) {
        (Some(_), Some((x, y))) => gui.hit_at(ui.root_in(ui.top_id()?)?, x, y, true),
        (Some(held), None) => Some(held),
        (None, _) => gui.hovered(),
    }?;
    page::help_key(gui, node).filter(|key| !key.is_empty())
}
