use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::{App, PlatformState};
use crate::ui::game_screen::GameScreen;
use crate::ui::pause_menu::{InGameMenuState, ModalOutcome};
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::{RETAIL_SCALE, RectPx};
use crate::ui::shell::modal::BoxParts;
use crate::ui::shell::page::PageEvent;

const DIALOG: DialogResourceId = DialogResourceId(0x120);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SurrenderButton {
    Ok = 0x5AE,

    Cancel = 2,
}

pub(crate) fn open(
    platform: &mut PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &mut PersistenceState,
) {
    if frontend.multiplayer_shell_runtime.lan_observer() {
        App::apply_in_game_modal_outcome(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            ModalOutcome::LeaveMatch { destruct: false },
        );
        return;
    }
    let finished = match_state
        .sim_runtime
        .runtime()
        .and_then(|runtime| {
            let sim = &runtime.simulation;
            let house = sim.houses().get(&sim.session().current_house()?)?;
            Some(house.is_defeated() || house.is_to_die() || house.has_won() || house.has_lost())
        })
        .unwrap_or(true);
    App::enter_in_game_menu_state(
        platform,
        renderer,
        frontend,
        match_state,
        process_assets,
        audio,
        persistence,
        if finished {
            InGameMenuState::Closed
        } else {
            InGameMenuState::Surrender
        },
    );
}

pub(crate) fn layout(renderer: &RendererState, screen: &GameScreen) -> BoxParts {
    let (w, h) = renderer.render_size(screen);
    layout_in(w as i32, h as i32)
}

fn layout_in(width: i32, height: i32) -> BoxParts {
    let w = 440.min((width - 24).max(1));
    let h = 186.min((height - 24).max(1));
    let x = (width - w) / 2;
    let y = (height - h) / 2;
    let padding = 22.min(w / 8);
    let gap = 12.min(w / 12);
    let button_height = 38.min(h / 4);
    let button_width = 124.min((w - 2 * padding - gap) / 2);
    let button_y = y + h - padding - button_height;
    let right = x + w - padding - button_width;
    let body_y = y + 66.min(h / 3);
    BoxParts {
        dialog: RectPx::new(x, y, w, h),
        body: RectPx::new(x + padding, body_y, w - 2 * padding, button_y - body_y - 7),
        centred: false,
        buttons: [
            (
                SurrenderButton::Ok as u16,
                RectPx::new(
                    right - gap - button_width,
                    button_y,
                    button_width,
                    button_height,
                ),
            ),
            (
                SurrenderButton::Cancel as u16,
                RectPx::new(right, button_y, button_width, button_height),
            ),
        ]
        .into_iter()
        .collect(),
        scale: RETAIL_SCALE,
    }
}

pub(crate) const BODY: u16 = 0x5B0;

fn nodes() -> jimao_gui::NodeSpec {
    use jimao_gui::{NodeKind, NodeSpec, Prop, Value};
    let button = |id: SurrenderButton| NodeSpec::new(NodeKind::Button).id(id as i32);
    NodeSpec::new(NodeKind::Dialog)
        .child(
            NodeSpec::new(NodeKind::Text)
                .id(BODY.into())
                .with(Prop::Align, Value::Int(0)),
        )
        .child(button(SurrenderButton::Ok))
        .child(button(SurrenderButton::Cancel))
}

fn rect_of(layout: &BoxParts, id: u16) -> Option<RectPx> {
    match id {
        BODY => Some(layout.body),
        _ => layout.rect_of(id),
    }
}

pub(crate) fn sync(
    renderer: &RendererState,
    screen: &GameScreen,
    presentation: &mut MatchPresentationState,
) {
    if presentation.in_game_menu != InGameMenuState::Surrender {
        return;
    }
    let layout = layout(renderer, screen);
    let ui = &mut presentation.dialog_ui;
    let rect = |id| rect_of(&layout, id);
    super::dialog_page::sync_dialog(ui, DIALOG, nodes, rect, super::dialog_page::no_sync);
}

pub(crate) fn root(presentation: &MatchPresentationState) -> Option<jimao_gui::NodeId> {
    presentation.dialog_ui.root_in(DIALOG)
}

pub(super) fn pointer(
    platform: &mut PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &mut PersistenceState,
    down: Option<bool>,
) {
    let layout = layout(renderer, &frontend.screen);
    let (x, y) = match_state.input.cursor_px();
    let event = super::dialog_page::event_at(x, y, down);
    let ui = &mut match_state.match_presentation.dialog_ui;
    let rect = |id| rect_of(&layout, id);
    let events =
        super::dialog_page::route(ui, DIALOG, nodes, rect, super::dialog_page::no_sync, event);
    for event in super::dialog_page::play_cues(
        frontend,
        match_state,
        process_assets,
        &mut audio.sfx_player,
        events,
    ) {
        match event {
            PageEvent::Activated(0x5AE) => activate(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                audio,
                persistence,
                SurrenderButton::Ok,
            ),
            PageEvent::Activated(2) => activate(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                audio,
                persistence,
                SurrenderButton::Cancel,
            ),
            _ => {}
        }
    }
    platform.window.request_redraw();
}

pub(crate) fn pressed(presentation: &MatchPresentationState, button: SurrenderButton) -> bool {
    super::dialog_page::pressed(&presentation.dialog_ui, button as u16)
}

pub(crate) fn key(
    platform: &mut PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &mut PersistenceState,
) {
    activate(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        audio,
        persistence,
        SurrenderButton::Cancel,
    );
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
    button: SurrenderButton,
) {
    App::apply_in_game_modal_outcome(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        audio,
        persistence,
        match button {
            SurrenderButton::Ok => ModalOutcome::LeaveMatch { destruct: true },
            SurrenderButton::Cancel => ModalOutcome::Enter(InGameMenuState::Closed),
        },
    );
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::ui::shell::controller::DialogController;

    #[test]
    fn surrender_uses_the_visible_button_rectangles_for_both_answers() {
        for (width, height) in [(640, 480), (480, 300), (1024, 768)] {
            let layout = layout_in(width, height);
            for button in [SurrenderButton::Ok, SurrenderButton::Cancel] {
                let id = button as u16;
                let rect = layout.rect_of(id).unwrap();
                let (x, y) = (rect.x + rect.w / 2, rect.y + rect.h / 2);
                assert!(layout.dialog.contains(x, y));
                let mut ui = DialogController::default();
                let route = |ui: &mut DialogController, down| {
                    super::super::dialog_page::route(
                        ui,
                        DIALOG,
                        nodes,
                        |id| rect_of(&layout, id),
                        super::super::dialog_page::no_sync,
                        super::super::dialog_page::event_at(x, y, Some(down)),
                    )
                };
                route(&mut ui, true);
                assert!(route(&mut ui, false).iter().any(|event| {
                    matches!(event, PageEvent::Activated(activated) if *activated == id)
                }));
            }
        }
    }
}
