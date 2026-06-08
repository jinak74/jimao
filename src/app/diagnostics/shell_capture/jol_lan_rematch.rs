use anyhow::{Context, Result, ensure};
use jimao_jol_protocol::{PlayerId, RoomId, RoomPhase, RoomState, Seat};
use serde::Serialize;

use super::PresentedShell;
use crate::app::frontend::{
    shell_layout,
    state::{FrontendState, ShellMessageBoxPurpose},
};
use crate::app::{App, AppState};
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::{geom::RectPx, modal::control};

const ROUNDS: usize = 2;

#[derive(Default)]
pub(super) struct Capture {
    phase: Phase,
    original_room: Option<Room>,
    active_round: Option<Round>,
    rounds: Vec<Round>,
}

#[derive(Default)]
enum Phase {
    #[default]
    MainMenu,
    Host,
    HostSetup,
    HostMap,
    HostCapacity,
    HostAddress,
    Ready,
    Start,
    Playing,
    Returning,
    Done,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct Room {
    id: RoomId,
    revision: u64,
    host: PlayerId,
    seats: Vec<(PlayerId, Seat)>,
}

impl From<&RoomState> for Room {
    fn from(room: &RoomState) -> Self {
        let mut seats: Vec<_> = room.players.iter().map(|p| (p.id, p.seat)).collect();
        seats.sort_unstable_by_key(|seat| seat.1);
        Self {
            id: room.id,
            revision: room.revision,
            host: room.host,
            seats,
        }
    }
}

impl Room {
    fn verify_identity(&self, original: &Room) -> Result<()> {
        ensure!(
            self.id == original.id && self.host == original.host && self.seats == original.seats,
            "the displayed JOL room did not retain its identity and seats"
        );
        Ok(())
    }
}

#[derive(Serialize)]
struct Round {
    started: Room,
    observed_frame: u32,
    result_control: Option<&'static str>,
    returned: Option<Room>,
}

impl Capture {
    pub(super) fn after_present(
        &mut self,
        state: &mut AppState,
        rendered: PresentedShell,
    ) -> Result<()> {
        match self.phase {
            Phase::MainMenu => {
                if rendered == PresentedShell::Headquarters
                    && state.frontend.shell_message_box.is_none()
                    && state.frontend.main_menu_shell_error.is_none()
                {
                    crate::app::frontend::headquarters::open_multiplayer(state, true);
                    self.phase = Phase::Host;
                }
            }
            Phase::Host => {
                if lobby_button(state, control::OK) {
                    click_modal(state, control::OK)?;
                    let setup = state
                        .frontend
                        .jol_gui
                        .as_deref()
                        .is_some_and(|lobby| lobby.showing_lan_setup());
                    ensure!(
                        setup || std::env::var_os("JIMAO_JOL_CAPTURE_DEFAULT_LAN").is_none(),
                        "the default LAN path did not open its local room setup",
                    );
                    self.phase = if setup {
                        Phase::HostSetup
                    } else {
                        Phase::Ready
                    };
                }
            }
            Phase::HostSetup => {
                if std::env::var_os("JIMAO_JOL_CAPTURE_LAN_MAP").is_some() {
                    ensure!(
                        lobby_button(state, control::THIRD),
                        "the LAN map picker is disabled"
                    );
                    click_modal(state, control::THIRD)?;
                    self.phase = Phase::HostMap;
                } else {
                    self.phase = Phase::HostCapacity;
                }
            }
            Phase::HostMap => {
                let map = std::env::var("JIMAO_JOL_CAPTURE_LAN_MAP")?;
                crate::app::jol_gui::chat_text(state, &map);
                ensure!(
                    lobby_button(state, control::OK),
                    "the LAN map search found no match for {map}"
                );
                click_modal(state, control::OK)?;
                self.phase = Phase::HostCapacity;
            }
            Phase::HostCapacity => {
                let (capacity, maximum) = state
                    .frontend
                    .jol_gui
                    .as_deref()
                    .and_then(|lobby| lobby.lan_setup_capacity())
                    .context("the LAN setup closed before confirming the seat count")?;
                if let Ok(requested) = std::env::var("JIMAO_JOL_CAPTURE_LAN_SEATS") {
                    let requested: u8 = requested.parse()?;
                    ensure!(
                        (2..=maximum).contains(&requested),
                        "the map cannot accommodate {requested} seats"
                    );
                    if capacity != requested {
                        click_modal(state, crate::app::jol_gui::LAN_SEATS)?;
                        return Ok(());
                    }
                }
                if lobby_button(state, control::OK) {
                    click_modal(state, control::OK)?;
                    ensure!(
                        state
                            .frontend
                            .jol_gui
                            .as_deref()
                            .is_some_and(|lobby| lobby.choosing_lan_address()),
                        "the LAN setup did not open the local address picker"
                    );
                    self.phase = Phase::HostAddress;
                }
            }
            Phase::HostAddress => {
                if lobby_button(state, control::OK) {
                    click_modal(state, control::OK)?;
                    self.phase = Phase::Ready;
                }
            }
            Phase::Ready => {
                let Some(room) = displayed_room(&state.frontend).filter(|room| {
                    room.players.len() == 2
                        && room
                            .players
                            .iter()
                            .any(|player| player.id != room.host && player.ready)
                }) else {
                    return Ok(());
                };
                let room = Room::from(room);
                if let Some(original) = &self.original_room {
                    room.verify_identity(original)?;
                    ensure!(
                        self.rounds.last().and_then(|round| round.returned.as_ref()) == Some(&room),
                        "the next JOL round was prepared in an unexpected room revision"
                    );
                } else {
                    self.original_room = Some(room.clone());
                }
                if lobby_button(state, control::OK) {
                    click_modal(state, control::OK)?;
                    self.active_round = Some(Round {
                        started: room,
                        observed_frame: 0,
                        result_control: None,
                        returned: None,
                    });
                    self.phase = Phase::Start;
                }
            }
            Phase::Start => {
                if lobby_button(state, control::THIRD) {
                    click_modal(state, control::THIRD)?;
                    self.phase = Phase::Playing;
                }
            }
            Phase::Playing => {
                let round = self
                    .active_round
                    .as_mut()
                    .context("JOL capture has no active round")?;
                if state.frontend.screen == GameScreen::InGame {
                    let runtime = state
                        .match_state
                        .sim_runtime
                        .runtime()
                        .context("JOL capture has no World")?;
                    ensure!(
                        state.match_state.jol_match.is_some()
                            && runtime.simulation.session().uses_jol_frames(),
                        "the displayed game did not enter through the JOL frame lane"
                    );
                    round.observed_frame = round
                        .observed_frame
                        .max(runtime.simulation.session().binary_frame());
                } else if let Some(control) = dismiss_result(state)? {
                    ensure!(
                        round.observed_frame > 0,
                        "the result was shown without running a JOL frame"
                    );
                    round.result_control = Some(control);
                    self.phase = Phase::Returning;
                }
            }
            Phase::Returning => {
                let Some(room) = displayed_room(&state.frontend) else {
                    return Ok(());
                };
                let round = self
                    .active_round
                    .as_mut()
                    .context("JOL capture has no returning round")?;
                let returned = Room::from(room);
                returned.verify_identity(&round.started)?;
                ensure!(
                    returned.revision > round.started.revision,
                    "JOL returned to a stale room revision"
                );
                ensure!(
                    room.phase == RoomPhase::Lobby && room.players.iter().any(|p| p.id == room.host && !p.ready),
                    "the host must be ready again after a round"
                );
                ensure!(
                    lobby_button(state, control::OK),
                    "the returned room did not display an enabled Ready button"
                );
                round.returned = Some(returned);
                self.rounds.push(
                    self.active_round
                        .take()
                        .context("JOL capture has no completed round")?,
                );
                self.phase = if self.rounds.len() == ROUNDS {
                    Phase::Done
                } else {
                    Phase::Ready
                };
            }
            Phase::Done => {}
        }
        Ok(())
    }

    pub(super) fn ready(&self, frontend: &FrontendState) -> Result<bool> {
        if !matches!(self.phase, Phase::Done) {
            return Ok(false);
        }
        ensure!(
            self.rounds.last().and_then(|round| round.returned.as_ref())
                == displayed_room(frontend).map(Room::from).as_ref(),
            "the final displayed JOL room changed before capture"
        );
        Ok(true)
    }

    pub(super) fn receipt(&self) -> Result<Vec<u8>> {
        let mut json = serde_json::to_vec_pretty(&self.rounds)?;
        json.push(b'\n');
        Ok(json)
    }
}

fn displayed_room(frontend: &FrontendState) -> Option<&RoomState> {
    frontend.jol_gui.as_deref()?.displayed_room()
}

fn lobby_button(state: &AppState, id: u16) -> bool {
    state
        .frontend
        .shell_message_box
        .as_ref()
        .is_some_and(|message| {
            matches!(message.purpose, ShellMessageBoxPurpose::JolGui)
                && message
                    .shell_box
                    .buttons
                    .iter()
                    .any(|button| button.id == id && button.enabled)
        })
}

fn point_at(state: &mut AppState, rect: RectPx) {
    state.match_state.input.cursor_x = (rect.x + rect.w / 2) as f32;
    state.match_state.input.cursor_y = (rect.y + rect.h / 2) as f32;
}

fn click_modal(state: &mut AppState, id: u16) -> Result<()> {
    let message = state
        .frontend
        .shell_message_box
        .as_ref()
        .context("the JOL modal closed before its click")?;
    let rect = shell_layout::shell_box_parts(&state.renderer.gpu, &message.shell_box)
        .rect_of(id)
        .context("the modal button is missing from its rendered layout")?;
    point_at(state, rect);
    for down in [true, false] {
        App::handle_shell_message_box_mouse(state, down);
    }
    Ok(())
}

fn dismiss_result(state: &mut AppState) -> Result<Option<&'static str>> {
    if let (GameScreen::MissionResult { .. }, Some(score)) =
        (&state.frontend.screen, &state.frontend.score_page)
    {
        if state.frontend.shell_first_paint_slide.is_some() || state.frontend.shell_exit.is_some() {
            return Ok(None);
        }
        let rect = crate::app::frontend::score_shell_render::control_rect(
            &state.renderer.gpu,
            crate::ui::score_shell::CONTINUE_BUTTON,
            score.page_count() > 1,
        ).context("the score page has no Continue button")?;
        point_at(state, rect);
        for down in [true, false] {
            App::handle_score_shell_mouse(state, Some(down));
        }
        return Ok(Some("score-continue"));
    }
    if let Some(message) = state.frontend.shell_message_box.as_ref()
        && matches!(message.purpose, ShellMessageBoxPurpose::Notice)
    {
        let body = &message.shell_box.body;
        ensure!(
            [
                "JIM:YouAreVictorious",
                "JIM:YouHaveLost",
                "JIM:JolEndComplete"
            ]
            .into_iter()
            .any(|key| *body == crate::i18n::tr(key)),
            "unexpected notice while waiting for the JOL result: {body}"
        );
        let button = message
            .shell_box
            .buttons
            .iter()
            .find(|b| b.enabled)
            .context("the JOL result notice has no enabled button")?
            .id;
        click_modal(state, button)?;
        return Ok(Some("result-notice"));
    }
    Ok(None)
}
