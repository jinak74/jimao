use crate::app::input::dialog_page;
use crate::sim::world::NetworkInterruption;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::{RETAIL_SCALE, RectPx};
use crate::ui::shell::modal::{BoxParts, control};
use crate::ui::shell::page::PageEvent;
use jimao_gui::{InputEvent, NodeKind, NodeSpec, Prop, Value};
use winit::event::{KeyEvent, MouseButton};
use winit::keyboard::PhysicalKey;

pub(crate) const DIALOG: DialogResourceId = DialogResourceId(0xCE);
pub(crate) const BODY: (&str, &str) = ("TXT_OUT_OF_SYNC", "Reconnection Error!");
pub(crate) const STOP: (&str, &str) = ("TXT_STOP", "Stop");

fn interruption(
    sim_runtime: &crate::app::match_runtime::sim_host::SimHost,
) -> Option<NetworkInterruption> {
    sim_runtime
        .runtime()
        .and_then(|rt| rt.simulation.pending_network_interruption())
}

pub(crate) fn labels(
    sim_runtime: &crate::app::match_runtime::sim_host::SimHost,
) -> ((&'static str, &'static str), (&'static str, &'static str)) {
    let body = match interruption(sim_runtime) {
        Some(NetworkInterruption::ScenariosDiffer) => {
            ("TXT_SCENARIOS_DO_NOT_MATCH", "Scenarios do not match.")
        }
        Some(NetworkInterruption::QueueFull) => ("TXT_QUEUE_FULL", "Network event queue is full."),

        Some(
            NetworkInterruption::ConnectionFailed
            | NetworkInterruption::NewerClientRequired
            | NetworkInterruption::StartMismatch
            | NetworkInterruption::StartCancelled
            | NetworkInterruption::FederationLost,
        ) => (
            "TXT_SYSTEM_NOT_RESPONDING",
            "The other system is not responding.",
        ),
        None => return (BODY, STOP),
    };

    (body, ("TXT_OK", "OK"))
}

pub(crate) fn jim_body(
    frontend: &crate::app::frontend::state::FrontendState,
    match_state: &crate::app::match_runtime::state::MatchState,
    process_assets: &crate::app::process_assets::ProcessAssets,
) -> Option<String> {
    let mut body = reason(frontend, match_state, process_assets)?;
    if match_state.frame_stopped
        && let Some(path) = crate::util::logging::log_file()
    {
        body.push_str("\n\n");
        body.push_str(&crate::i18n::tr_fill(
            "JIM:LogFileDetails",
            &[("path", &path.display())],
        ));
    }
    Some(body)
}

fn reason(
    frontend: &crate::app::frontend::state::FrontendState,
    match_state: &crate::app::match_runtime::state::MatchState,
    process_assets: &crate::app::process_assets::ProcessAssets,
) -> Option<String> {
    if match_state.frame_stopped {
        return Some(crate::i18n::tr("JIM:MatchInternalError"));
    }
    match interruption(&match_state.sim_runtime)? {
        NetworkInterruption::NewerClientRequired => Some(crate::i18n::tr_fill(
            "JIM:MatchNeedsNewerJim",
            &[("url", &crate::app::web_link::DOWNLOAD_PAGE)],
        )),
        NetworkInterruption::ConnectionFailed if online(match_state) => {
            Some(crate::i18n::tr("JIM:GameServerConnectionFailed"))
        }
        NetworkInterruption::FederationLost => Some(crate::i18n::tr("JIM:FederationLost")),
        NetworkInterruption::StartMismatch => {
            Some(start_mismatch_text(frontend, match_state, process_assets))
        }
        NetworkInterruption::StartCancelled => Some(crate::i18n::tr("JIM:MatchStartCancelled")),
        _ => None,
    }
}

fn start_mismatch_text(
    frontend: &crate::app::frontend::state::FrontendState,
    match_state: &crate::app::match_runtime::state::MatchState,
    process_assets: &crate::app::process_assets::ProcessAssets,
) -> String {
    use crate::app::shell_network_setup::agreement::{
        match_keeps_ares_off, match_picture_files, start_changes_text,
    };
    let mut text = crate::i18n::tr("JIM:MatchStartMismatch");
    text.push_str("\n\n");
    text.push_str(
        &start_changes_text(&frontend.mods, &match_state.sim_runtime, process_assets)
            .unwrap_or_else(|| crate::i18n::tr("JIM:RulesDifferOriginal")),
    );
    if frontend.external_launch
        && !process_assets.match_reads_folder_terrain()
        && !match_keeps_ares_off(&match_state.sim_runtime)
        && match_picture_files(&match_state.sim_runtime, process_assets).is_empty()
    {
        text.push('\n');
        text.push_str(&crate::i18n::tr("JIM:LauncherShowsMismatch"));
    }
    text
}

fn online(match_state: &crate::app::match_runtime::state::MatchState) -> bool {
    match_state.session_mode() == crate::app::match_runtime::session::SessionMode::Jol
}

fn nodes() -> NodeSpec {
    NodeSpec::new(NodeKind::Dialog).child(
        NodeSpec::new(NodeKind::Button)
            .id(control::OK.into())
            .with(Prop::Default, Value::Bool(true))
            .with(Prop::Cancel, Value::Bool(true)),
    )
}

pub(crate) fn sync_box(
    shell_controller: &mut DialogController,
    shell_box: &crate::ui::shell::modal::ShellBox,
    parts: &crate::ui::shell::modal::BoxParts,
) {
    let rect = |id| (id == control::OK).then(|| parts.button(0));
    let sync = |gui: &mut jimao_gui::Gui, root| shell_box.sync(gui, root, parts);
    dialog_page::sync_dialog(shell_controller, DIALOG, nodes, rect, sync);
}

#[derive(Debug, Default)]
pub(crate) struct NetworkFailureModal {
    acknowledged: bool,
}

impl NetworkFailureModal {

    fn input(
        &mut self,
        controller: &mut DialogController,
        event: InputEvent,
        ok: RectPx,
    ) -> Vec<PageEvent> {
        let rect = |id| (id == control::OK).then_some(ok);
        let events =
            dialog_page::route(controller, DIALOG, nodes, rect, dialog_page::no_sync, event);
        self.acknowledged |= events.contains(&PageEvent::Activated(control::OK));
        events
    }
}

pub(crate) fn pending(
    screen: &crate::ui::game_screen::GameScreen,
    match_state: &crate::app::match_runtime::state::MatchState,
) -> bool {
    *screen == crate::app::GameScreen::InGame
        && (match_state.frame_stopped
            || match_state.sim_runtime.runtime().is_some_and(|rt| {
                rt.simulation.pending_network_failure().is_some()
                    || rt.simulation.pending_network_interruption().is_some()
            }))
}

pub(crate) fn show(
    platform: &crate::app::PlatformState,
    shell_controller: &mut DialogController,
    match_state: &mut crate::app::match_runtime::state::MatchState,
) {
    if match_state.network_failure.is_none() {
        if let Some(failure) = match_state
            .sim_runtime
            .runtime()
            .and_then(|rt| rt.simulation.pending_network_failure())
        {
            log::error!("{failure}");
        }
        if let Some(failure) = match_state
            .sim_runtime
            .runtime()
            .and_then(|rt| rt.simulation.pending_network_interruption())
        {
            log::error!("{failure}");
        }
        match_state.network_failure = Some(NetworkFailureModal::default());
        match_state.input.cancel_tactical_drag();
        match_state.input.keys_held.clear();
        crate::app::input::chrome_input::cancel(&mut match_state.match_presentation);
    }
    shell_controller.ensure_active(DIALOG);
    platform.window.request_redraw();
}

pub(crate) fn take_acknowledged(
    frontend: &mut crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    _process_assets: &crate::app::process_assets::ProcessAssets,
) -> bool {
    if !match_state
        .network_failure
        .as_ref()
        .is_some_and(|modal| modal.acknowledged)
    {
        return false;
    }
    match_state.network_failure = None;
    if frontend.shell_controller.top_id() == Some(DIALOG) {
        frontend.shell_controller.pop();
    }
    true
}

pub(crate) fn parts(width: i32, height: i32) -> BoxParts {
    let width = width.max(1);
    let height = height.max(1);
    let scale = (width as f32 / 1100.0).min(height as f32 / 650.0).max(0.1);
    let fit = |value: f32| (value * scale).round().max(1.0) as i32;
    let panel_w = fit(620.0).min(width);
    let panel_h = fit(350.0).min(height);
    let x = (width - panel_w) / 2;
    let y = (height - panel_h) / 2;
    let inset = fit(24.0).min(panel_w.min(panel_h) / 4);
    let button_w = fit(208.0).min(panel_w - 2 * inset);
    let button_h = fit(50.0).min(panel_h - 2 * inset);
    let button = RectPx::new(
        x + panel_w - inset - button_w,
        y + panel_h - inset - button_h,
        button_w,
        button_h,
    );
    BoxParts {
        dialog: RectPx::new(x, y, panel_w, panel_h),
        body: RectPx::new(
            x + inset,
            y + fit(90.0),
            (panel_w - 2 * inset).max(0),
            (button.y - y - fit(103.0)).max(0),
        ),
        centred: false,
        buttons: [(control::OK, button)].into_iter().collect(),
        scale: RETAIL_SCALE,
    }
}

pub(crate) fn ok_pressed(shell_controller: &DialogController) -> bool {
    shell_controller.top_id() == Some(DIALOG) && dialog_page::pressed(shell_controller, control::OK)
}

pub(crate) fn key(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    frontend: &mut crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    sfx_player: &mut Option<crate::audio::sfx::SfxPlayer>,
    event: &KeyEvent,
) {
    show(platform, &mut frontend.shell_controller, match_state);
    if let PhysicalKey::Code(code) = event.physical_key {
        if !event.state.is_pressed() {
            match_state.input.keys_held.remove(&code);
        } else if !event.repeat
            && let Some(key) = crate::ui::shell::controller::gui_key(code, false)
        {
            route(
                renderer,
                frontend,
                match_state,
                process_assets,
                sfx_player,
                InputEvent::Key(key),
            );
        }
    }
}

fn pointer(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    frontend: &mut crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    sfx_player: &mut Option<crate::audio::sfx::SfxPlayer>,
    down: Option<bool>,
) {
    show(platform, &mut frontend.shell_controller, match_state);
    let (x, y) = match_state
        .input
        .window_cursor_position(renderer.tactical_zoom(&frontend.screen));
    route(
        renderer,
        frontend,
        match_state,
        process_assets,
        sfx_player,
        dialog_page::event_at(x.round() as i32, y.round() as i32, down),
    );
}

fn route(
    renderer: &crate::app::renderer_state::RendererState,
    frontend: &mut crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    sfx_player: &mut Option<crate::audio::sfx::SfxPlayer>,
    event: InputEvent,
) {
    let ok = parts(renderer.gpu.config.width as i32, renderer.gpu.config.height as i32).button(0);
    let events = match_state
        .network_failure
        .as_mut()
        .expect("shown modal")
        .input(&mut frontend.shell_controller, event, ok);

    dialog_page::play_cues(frontend, match_state, process_assets, sfx_player, events);
}

pub(crate) fn cursor_moved(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    frontend: &mut crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    sfx_player: &mut Option<crate::audio::sfx::SfxPlayer>,
) {
    pointer(
        platform,
        renderer,
        frontend,
        match_state,
        process_assets,
        sfx_player,
        None,
    );
}

pub(crate) fn mouse(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    frontend: &mut crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    sfx_player: &mut Option<crate::audio::sfx::SfxPlayer>,
    button: MouseButton,
    pressed: bool,
) {
    if button == MouseButton::Left {
        pointer(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            sfx_player,
            Some(pressed),
        );
    } else {
        show(platform, &mut frontend.shell_controller, match_state);
    }
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::*;

    #[test]
    fn checksum_stop_requires_the_shared_press_and_release_capture() {
        let mut controller = DialogController::default();
        controller.ensure_active(DIALOG);
        let mut modal = NetworkFailureModal::default();
        let rect = parts(800, 600).button(0);
        let (x, y) = (rect.x + 1, rect.y + 1);
        let mut send = |modal: &mut NetworkFailureModal, x, y, down| {
            modal.input(&mut controller, dialog_page::event_at(x, y, down), rect);
        };
        send(&mut modal, x, y, None);
        send(&mut modal, x, y, Some(false));
        assert!(!modal.acknowledged);
        send(&mut modal, x, y, Some(true));
        send(&mut modal, 0, 0, Some(false));
        assert!(!modal.acknowledged);
        send(&mut modal, x, y, None);
        send(&mut modal, x, y, Some(true));
        send(&mut modal, x, y, Some(false));
        assert!(modal.acknowledged);
    }

    #[test]
    fn checksum_message_uses_the_shared_single_button_key_results() {
        use jimao_gui::Key;
        for key in [Key::Enter, Key::Escape] {
            let mut controller = DialogController::default();
            controller.ensure_active(DIALOG);
            let mut modal = NetworkFailureModal::default();
            let ok = parts(800, 600).button(0);
            modal.input(&mut controller, InputEvent::Key(Key::Tab), ok);
            assert!(!modal.acknowledged);
            modal.input(&mut controller, InputEvent::Key(key), ok);
            assert!(modal.acknowledged);
        }
    }
}
