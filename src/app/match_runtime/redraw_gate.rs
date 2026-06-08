use super::frame_pacer::{FRAME_BUCKET, SERVICE_WAKE};
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::input::precedence::ScreenPage;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::ui::game_screen::GameScreen;
use crate::ui::pause_menu::InGameMenuState;
use crate::util::time::{Duration, Instant};

const PICTURE_INTERVAL: Duration = FRAME_BUCKET;

fn screen_picture_interval(
    profile: &RetailOptionsProfile,
    scrolling: bool,
    draw_work: Duration,
    monitor_rate: impl FnOnce() -> Option<u32>,
) -> Duration {
    if !profile.high_refresh_rate_in_battle && !(profile.vsync && scrolling) {
        return PICTURE_INTERVAL;
    }
    let Some(millihertz) = monitor_rate().filter(|rate| (30_000..=1_000_000).contains(rate)) else {
        return PICTURE_INTERVAL;
    };
    let refresh = Duration::from_nanos(1_000_000_000_000 / u64::from(millihertz));
    if draw_work > refresh / 2 {

        return if profile.vsync {
            PICTURE_INTERVAL
        } else {
            PICTURE_INTERVAL.max(refresh)
        };
    }

    if profile.vsync {
        refresh - refresh / 16
    } else {
        refresh
    }
}

const MENU_INTERVAL: Duration = Duration::from_millis(30);

#[derive(Debug, Clone, Copy)]
pub(crate) struct PictureClock {
    pub(crate) at: Instant,
    wall_ms: u64,
}

impl PictureClock {
    pub(crate) fn now() -> Self {
        Self {
            at: Instant::now(),
            wall_ms: super::frame_pacer::wall_clock_ms(),
        }
    }
}

pub(crate) fn still_frame(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
    capture: bool,
    shake_px: Option<[i32; 2]>,
    clock: PictureClock,
) -> Option<StillFrame> {
    let (modal, page) = crate::app::input::precedence::presented(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
    );
    let presentation = &match_state.match_presentation;
    let input = &match_state.input;
    let simulation = match_state
        .sim_runtime
        .runtime()
        .map(|runtime| &runtime.simulation);
    let still = !capture
        && modal.is_none()
        && frontend.screen == GameScreen::InGame
        && !network_picture_moves(match_state, simulation, clock)

        && (!match_state.match_diagnostics.is_replay_playback()
            || match_state.match_diagnostics.playback_can_advance())
        && !match_state
            .match_diagnostics
            .actor_presentation_observer_active()
        && persistence.pending_load.is_none()
        && frontend.quit_cascade.is_none()
        && match_state.scenario_exit.is_none()
        && match_state.scenario_outcome.is_none()
        && !crate::app::App::house_outcome_wait_pending(&match_state.sim_runtime)
        && !input.tactical_mouse.left_held()
        && !input.tactical_mouse.right_held()
        && !simulation.is_some_and(|sim| {
            presentation
                .screen_shake
                .decays_at(sim.session().binary_frame())
        });
    if !still {
        return None;
    }
    let revision = simulation.map(|sim| sim.revision());
    let tooltip = presentation
        .tooltips
        .active()
        .map(|tip| (tip.id, tip.x, tip.y));
    let panel_due = renderer.performance_overlay.readings_due(clock.at);
    let language_revision = crate::i18n::catalog_revision();
    match page {
        ScreenPage::InGameShell(menu) => {
            Some(StillFrame::Menu {
                menu,
                revision,
                shake_px,
                tooltip,
                caret: matches!(menu, InGameMenuState::SavedGame(_))
                    && presentation
                        .saved_game_browser
                        .as_ref()
                        .is_some_and(|browser| browser.caret_visible()),
                panel_due,
                language_revision,
            })
        }
        ScreenPage::Battlefield => {
            let detail = presentation.detail.borrow();
            let moving = match_state.paused()
                || !crate::app::input::camera::zoom_settled(&match_state.input)
                || presentation
                    .radar_anim
                    .as_ref()
                    .is_some_and(|radar| radar.housing_moving())
                || crate::app::radar_movie::has_pending(&match_state.match_presentation)
                || presentation.chrono_screen.active()
                || presentation.power_bar_anim.in_motion()
                || presentation.message_list.revealing()
                || detail.threshold_wraps()

                || (presentation.ares_fps_counter
                    && crate::app::state::active_rules(frontend, match_state).is_some_and(crate::rules::ruleset::RuleSet::ares))
                || (crate::app::state::use_software_cursor(platform, renderer, frontend, match_state, persistence) && input.software_cursor_step_due())
                || crate::app::presentation::super_timers::blink_due(diag, match_state);
            (!moving).then(|| StillFrame::Battlefield {
                revision,
                composite: presentation.tactical_composite.ticks(),
                camera: [input.camera_x, input.camera_y, input.zoom_level].map(f32::to_bits),
                shake_px,
                tooltip,
                sidebar_view: presentation.sidebar_projection.view_revision(),
                messages: presentation.message_list.messages().len(),
                detail_fps: detail.frame_rate(),
                talk_bubble: presentation.talk_bubble.shown(clock.wall_ms),
                atlas_growths: presentation.atlas_growth.published(),
                panel_due,
                language_revision,
            })
        }
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DrawLimits {

    picture: Duration,

    pointer: Option<Duration>,
}

pub(crate) fn draw_limits(
    platform: &crate::app::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    frontend: &crate::app::frontend::state::FrontendState,
    match_state: &crate::app::match_runtime::state::MatchState,
    persistence: &crate::app::persistence::PersistenceState,
    status_step: bool,
) -> DrawLimits {
    let (_, page) = crate::app::input::precedence::presented(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
    );
    let picture_interval =
        if page == ScreenPage::Battlefield && platform.capture_client_size.is_none() {
            screen_picture_interval(
                &persistence.options_profile,
                crate::app::input::camera::scrolling(&match_state.input),
                platform.frame_pacer.draw_work(),
                || platform.window.current_monitor()?.refresh_rate_millihertz(),
            )
        } else {
            PICTURE_INTERVAL
        };
    page_limits(
        page,
        status_step,
        platform.hardware_cursor.on_cursor_plane(),
        super::network_match::game_frame_ms(platform, match_state),
        picture_interval,
    )
}

fn page_limits(
    page: ScreenPage,
    status_step: bool,
    os_cursor: bool,
    game_frame_ms: Option<f32>,
    picture_interval: Duration,
) -> DrawLimits {
    let picture = match page {

        ScreenPage::Loading => Duration::ZERO,

        _ if is_menu(page) => {
            if status_step {
                PICTURE_INTERVAL
            } else {
                MENU_INTERVAL
            }
        }
        _ => picture_interval,
    };
    let pointer = os_cursor.then(|| match page {

        ScreenPage::Battlefield => {
            game_frame_ms.map_or(FRAME_BUCKET, |ms| Duration::from_millis(ms as u64)) + FRAME_BUCKET
        }
        _ => MENU_INTERVAL,
    });
    DrawLimits { picture, pointer }
}

fn is_menu(page: ScreenPage) -> bool {
    match page {
        ScreenPage::LauncherOptions
        | ScreenPage::InGameShell(_)
        | ScreenPage::Skirmish
        | ScreenPage::MoviesAndCredits
        | ScreenPage::MovieList
        | ScreenPage::Mods
        | ScreenPage::Campaign
        | ScreenPage::LoadSavedGame
        | ScreenPage::MainMenu
        | ScreenPage::CampaignScore
        | ScreenPage::Score => true,
        ScreenPage::Battlefield
        | ScreenPage::FullscreenMovie
        | ScreenPage::CreditsRoll
        | ScreenPage::Loading
        | ScreenPage::InGameCard
        | ScreenPage::ResultCard => false,
    }
}

fn network_picture_moves(
    _match_state: &crate::app::match_runtime::state::MatchState,
    _simulation: Option<&crate::sim::world::Simulation>,
    _clock: PictureClock,
) -> bool {
    false
}


#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StillFrame {

    Menu {
        menu: InGameMenuState,

        revision: Option<u64>,

        shake_px: Option<[i32; 2]>,

        tooltip: Option<(u32, i32, i32)>,

        caret: bool,

        panel_due: bool,

        language_revision: u64,
    },

    Battlefield {
        revision: Option<u64>,

        composite: u64,

        camera: [u32; 3],
        shake_px: Option<[i32; 2]>,
        tooltip: Option<(u32, i32, i32)>,

        sidebar_view: u64,

        messages: usize,

        detail_fps: u32,

        talk_bubble: bool,

        atlas_growths: u64,


        panel_due: bool,
        language_revision: u64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NextPass {

    Draw,

    Probe,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProbeVerdict {
    Draw,

    DrawMotion,

    Stands,

    PointerWaits,

    DrawWaits,
}

#[derive(Debug, Clone, Copy)]
struct LastDraw {
    started: Instant,
    limits: DrawLimits,

    picture_due: Instant,
}

fn next_picture_due(previous: Option<LastDraw>, started: Instant, limits: DrawLimits) -> Instant {
    let fresh = started + limits.picture;
    match previous {
        Some(previous)
            if previous.limits.picture == limits.picture && !limits.picture.is_zero() =>
        {
            (previous.picture_due + limits.picture).clamp(started + limits.picture / 2, fresh)
        }
        _ => fresh,
    }
}

#[derive(Debug, Default)]
pub(crate) struct RedrawGate {

    input_since_present: bool,

    pointer_since_present: bool,

    redraw_held: bool,

    presented: Option<StillFrame>,
    last_draw: Option<LastDraw>,

    next_probe: Option<Instant>,
    audit: Option<GateAudit>,
}

#[derive(Debug, Default)]
struct GateAudit {

    pixels: Vec<u8>,

    checked: u64,
    differed: u64,
}

impl RedrawGate {

    pub(crate) fn from_environment() -> Self {
        let audit = std::env::var("JIMAO_REDRAW_GATE_AUDIT").is_ok_and(|value| value == "1");
        Self {
            audit: audit.then(GateAudit::default),
            ..Self::default()
        }
    }

    pub(crate) fn auditing(&self) -> bool {
        self.audit.is_some()
    }

    pub(crate) fn audit_presented(&mut self, pixels: Vec<u8>, skipped: bool) {
        let Some(audit) = self.audit.as_mut() else {
            return;
        };
        if skipped {
            audit.checked += 1;
            if pixels != audit.pixels {
                audit.differed += 1;
                let changed = pixels
                    .chunks_exact(4)
                    .zip(audit.pixels.chunks_exact(4))
                    .filter(|(now, before)| now != before)
                    .count();
                log::warn!(
                    "redraw gate audit: a skipped pass drew {changed} changed pixels over {:?}",
                    self.presented
                );
            }
            if audit.checked.is_power_of_two() || audit.checked % 4096 == 0 {
                log::info!(
                    "redraw gate audit: {} skipped passes drawn, {} differed",
                    audit.checked,
                    audit.differed
                );
            }
        }
        audit.pixels = pixels;
    }

    pub(crate) fn note_input(&mut self) {
        self.input_since_present = true;
    }

    pub(crate) fn note_pointer_motion(&mut self) {
        self.pointer_since_present = true;
    }

    pub(crate) fn record_presented(
        &mut self,
        still: Option<StillFrame>,
        started: Instant,
        limits: DrawLimits,
    ) {
        self.input_since_present = false;
        self.pointer_since_present = false;
        self.redraw_held = false;
        self.presented = still;
        let picture_due = next_picture_due(self.last_draw, started, limits);
        self.last_draw = Some(LastDraw {
            started,
            limits,
            picture_due,
        });
    }

    fn input_draw_due(&self, now: Instant) -> bool {
        self.input_since_present
            || (self.pointer_since_present
                && self.last_draw.is_none_or(|last| {
                    last.limits
                        .pointer
                        .is_none_or(|limit| now >= last.started + limit)
                }))
    }

    fn inside_picture_limit(&self, now: Instant) -> bool {
        self.last_draw.is_some_and(|last| now < last.picture_due)
    }

    pub(crate) fn picture_interval(&self) -> Duration {
        self.last_draw
            .map_or(PICTURE_INTERVAL, |draw| draw.limits.picture)
    }

    pub(crate) fn next_pass(&self, now: Instant) -> NextPass {
        if self.input_draw_due(now) {
            NextPass::Draw
        } else if self.inside_picture_limit(now) || (self.presented.is_some() && !self.redraw_held)
        {
            NextPass::Probe
        } else {
            NextPass::Draw
        }
    }

    pub(crate) fn hold_requested_draw(&mut self, now: Instant) -> bool {
        let hold = !self.input_draw_due(now) && self.inside_picture_limit(now);
        self.redraw_held |= hold;
        hold
    }

    pub(crate) fn probe_verdict(
        &self,
        current: Option<StillFrame>,
        now: Instant,
        unit_moved: bool,
    ) -> ProbeVerdict {
        if self.input_draw_due(now) {
            return ProbeVerdict::Draw;
        }
        let stands = !self.redraw_held && current.is_some() && current == self.presented;
        match (stands, self.pointer_since_present) {
            (true, _) if unit_moved && self.inside_picture_limit(now) => ProbeVerdict::DrawWaits,
            (true, _) if unit_moved => ProbeVerdict::DrawMotion,
            (true, false) => ProbeVerdict::Stands,
            (true, true) => ProbeVerdict::PointerWaits,
            (false, _) if self.inside_picture_limit(now) => ProbeVerdict::DrawWaits,
            (false, _) => ProbeVerdict::Draw,
        }
    }

    pub(crate) fn probe_due(&self, now: Instant) -> bool {
        self.next_probe.is_none_or(|at| now >= at)
    }

    pub(crate) fn probe_wake(&mut self, now: Instant, frame_due: Option<Instant>) -> Instant {
        let mut service = match self.next_probe {
            Some(at) if at > now => at,
            _ => *self.next_probe.insert(now + SERVICE_WAKE),
        };
        if let Some(due) = frame_due.filter(|due| *due > now && *due < service) {
            service = *self.next_probe.insert(due);
        }
        let Some(last) = self.last_draw else {
            return service;
        };
        let pointer = last
            .limits
            .pointer
            .filter(|_| self.pointer_since_present)
            .map(|limit| last.started + limit);
        [Some(last.picture_due), pointer]
            .into_iter()
            .flatten()
            .filter(|at| *at > now)
            .fold(service, Instant::min)
    }
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::*;

    const LIMITS: DrawLimits = DrawLimits {
        picture: Duration::from_millis(16),
        pointer: Some(Duration::from_millis(64)),
    };

    fn menu(revision: u64, caret: bool, shake: [i32; 2]) -> StillFrame {
        StillFrame::Menu {
            menu: InGameMenuState::Menu,
            revision: Some(revision),
            shake_px: Some(shake),
            tooltip: None,
            caret,
            panel_due: false,
            language_revision: 0,
        }
    }

    fn battlefield(revision: u64, camera_x: f32, sidebar_view: u64, bubble: bool) -> StillFrame {
        StillFrame::Battlefield {
            revision: Some(revision),
            composite: revision,
            camera: [camera_x, 240.0, 1.0].map(f32::to_bits),
            shake_px: Some([0, 0]),
            tooltip: None,
            sidebar_view,
            messages: 2,
            detail_fps: 15,
            talk_bubble: bubble,
            atlas_growths: 0,
            panel_due: false,
            language_revision: 0,
        }
    }

    #[test]
    fn a_still_menu_is_probed_until_input_arrives() {
        let t = Instant::now();
        let shown = menu(120, false, [0, 0]);
        let mut gate = RedrawGate::default();
        assert_eq!(gate.next_pass(t), NextPass::Draw);
        gate.record_presented(Some(shown), t, LIMITS);
        assert_eq!(gate.next_pass(t), NextPass::Probe);
        assert_eq!(
            gate.probe_verdict(Some(shown), t, false),
            ProbeVerdict::Stands
        );
        gate.note_input();
        assert_eq!(gate.next_pass(t), NextPass::Draw);
        assert_eq!(
            gate.probe_verdict(Some(shown), t, false),
            ProbeVerdict::Draw
        );
    }

    #[test]
    fn a_world_change_caret_blink_or_shake_step_draws() {
        let t = Instant::now();
        let after_limit = t + LIMITS.picture;
        let mut gate = RedrawGate::default();
        gate.record_presented(Some(menu(120, false, [0, 0])), t, LIMITS);
        for changed in [
            menu(121, false, [0, 0]),
            menu(120, true, [0, 0]),
            menu(120, false, [-1, 0]),
        ] {
            assert_eq!(
                gate.probe_verdict(Some(changed), after_limit, false),
                ProbeVerdict::Draw
            );
        }
        assert_eq!(
            gate.probe_verdict(None, after_limit, false),
            ProbeVerdict::Draw
        );
        gate.record_presented(None, t, LIMITS);
        assert_eq!(gate.next_pass(after_limit), NextPass::Draw);
    }

    #[test]
    fn a_still_battlefield_draws_on_world_camera_view_or_bubble_changes() {
        let t = Instant::now();
        let after_limit = t + LIMITS.picture;
        let shown = battlefield(120, 480.0, 7, true);
        let mut new_figures = shown;
        if let StillFrame::Battlefield { panel_due, .. } = &mut new_figures {
            *panel_due = true;
        }

        let mut gate = RedrawGate::default();
        gate.record_presented(Some(shown), t, LIMITS);
        assert_eq!(gate.next_pass(after_limit), NextPass::Probe);
        assert_eq!(
            gate.probe_verdict(Some(shown), after_limit, false),
            ProbeVerdict::Stands
        );
        assert_eq!(
            gate.probe_verdict(Some(shown), t, true),
            ProbeVerdict::DrawWaits
        );
        assert_eq!(
            gate.probe_verdict(Some(shown), after_limit, true),
            ProbeVerdict::DrawMotion
        );
        for changed in [
            battlefield(121, 480.0, 7, true),
            battlefield(120, 481.0, 7, true),
            battlefield(120, 480.0, 8, true),
            battlefield(120, 480.0, 7, false),
            menu(120, false, [0, 0]),
            new_figures,
        ] {
            assert_eq!(
                gate.probe_verdict(Some(changed), after_limit, false),
                ProbeVerdict::Draw
            );
        }
        gate.record_presented(None, t, LIMITS);
        assert_eq!(gate.next_pass(after_limit), NextPass::Draw);
    }

    #[test]
    fn a_late_draw_does_not_push_the_next_one_back() {
        let t = Instant::now();
        let ms = |n| t + Duration::from_millis(n);
        let mut gate = RedrawGate::default();
        gate.record_presented(None, t, LIMITS);
        assert_eq!(gate.next_pass(ms(15)), NextPass::Probe);
        assert_eq!(gate.next_pass(ms(16)), NextPass::Draw);

        gate.record_presented(None, ms(21), LIMITS);
        assert_eq!(gate.next_pass(ms(31)), NextPass::Probe);
        assert_eq!(gate.next_pass(ms(32)), NextPass::Draw);

        gate.record_presented(None, ms(1_000), LIMITS);
        assert_eq!(gate.next_pass(ms(1_007)), NextPass::Probe);
        assert_eq!(gate.next_pass(ms(1_008)), NextPass::Draw);
    }

    #[test]
    fn a_probe_wake_moves_up_to_the_next_frames_due_time() {
        let t = Instant::now();
        let mut gate = RedrawGate::default();
        gate.record_presented(Some(battlefield(120, 480.0, 7, true)), t, LIMITS);
        let now = t + Duration::from_millis(20);
        let due = now + Duration::from_millis(3);
        assert_eq!(gate.probe_wake(now, Some(due)), due);
        assert!(!gate.probe_due(due - Duration::from_millis(1)));
        assert!(gate.probe_due(due));

        let later = due + Duration::from_millis(1);
        assert_eq!(gate.probe_wake(later, Some(due)), later + SERVICE_WAKE);
        assert_eq!(
            gate.probe_wake(later, Some(later + SERVICE_WAKE * 2)),
            later + SERVICE_WAKE
        );
    }

    #[test]
    fn pointer_motion_waits_for_its_limit_unless_the_frame_holds_the_cursor() {
        let t = Instant::now();
        let shown = battlefield(120, 480.0, 7, true);
        let early = t + Duration::from_millis(20);
        let pointer_limit = t + LIMITS.pointer.unwrap();
        let mut gate = RedrawGate::default();
        gate.record_presented(Some(shown), t, LIMITS);
        gate.note_pointer_motion();
        assert_eq!(gate.next_pass(early), NextPass::Probe);
        assert_eq!(
            gate.probe_verdict(Some(shown), early, false),
            ProbeVerdict::PointerWaits
        );
        let wake = gate.probe_wake(early, None);
        assert_eq!(wake, early + SERVICE_WAKE);
        assert!(!gate.probe_due(early + Duration::from_millis(1)));
        assert!(gate.probe_due(wake));

        assert_eq!(
            gate.probe_wake(pointer_limit - Duration::from_millis(4), None),
            pointer_limit
        );
        assert_eq!(gate.next_pass(pointer_limit), NextPass::Draw);
        assert_eq!(
            gate.probe_verdict(Some(shown), pointer_limit, false),
            ProbeVerdict::Draw
        );

        gate.note_input();
        assert_eq!(gate.next_pass(early), NextPass::Draw);

        let cursor_in_frame = DrawLimits {
            pointer: None,
            ..LIMITS
        };
        gate.record_presented(Some(shown), t, cursor_in_frame);
        gate.note_pointer_motion();
        assert_eq!(gate.next_pass(t), NextPass::Draw);
        assert_eq!(
            gate.probe_verdict(Some(shown), t, false),
            ProbeVerdict::Draw
        );
    }

    #[test]
    fn a_changed_picture_or_an_asked_for_redraw_waits_for_the_picture_limit() {
        let t = Instant::now();
        let early = t + Duration::from_millis(10);
        let after_limit = t + LIMITS.picture;
        let shown = menu(120, false, [0, 0]);
        let mut gate = RedrawGate::default();
        gate.record_presented(None, t, LIMITS);
        assert_eq!(gate.next_pass(early), NextPass::Probe);
        assert_eq!(
            gate.probe_verdict(None, early, false),
            ProbeVerdict::DrawWaits
        );
        assert_eq!(gate.next_pass(after_limit), NextPass::Draw);

        gate.record_presented(Some(shown), t, LIMITS);
        assert!(gate.hold_requested_draw(early));
        assert_eq!(
            gate.probe_verdict(Some(shown), early, false),
            ProbeVerdict::DrawWaits
        );
        assert_eq!(gate.next_pass(after_limit), NextPass::Draw);
        assert!(!gate.hold_requested_draw(after_limit));

        gate.note_input();
        assert!(!gate.hold_requested_draw(early));
        assert_eq!(
            gate.probe_verdict(Some(shown), early, false),
            ProbeVerdict::Draw
        );
    }

    #[test]
    fn menus_battles_and_loads_have_their_own_limits() {
        let limits = |page, status_step, os_cursor| {
            page_limits(page, status_step, os_cursor, Some(48.0), PICTURE_INTERVAL)
        };
        assert_eq!(
            limits(ScreenPage::MainMenu, false, true),
            DrawLimits {
                picture: MENU_INTERVAL,
                pointer: Some(MENU_INTERVAL),
            }
        );

        assert_eq!(
            limits(ScreenPage::Skirmish, true, true).picture,
            PICTURE_INTERVAL
        );
        assert_eq!(
            limits(ScreenPage::Battlefield, false, true),
            DrawLimits {
                picture: PICTURE_INTERVAL,
                pointer: Some(Duration::from_millis(64)),
            }
        );
        assert_eq!(
            limits(ScreenPage::Loading, false, true).picture,
            Duration::ZERO
        );
        assert_eq!(limits(ScreenPage::Battlefield, false, false).pointer, None);
        assert_eq!(
            page_limits(ScreenPage::Battlefield, false, true, None, PICTURE_INTERVAL).pointer,
            Some(FRAME_BUCKET * 2),
            "unlimited speed has no game frame to wait for"
        );
    }

    #[test]
    fn a_still_battlefield_keeps_the_plain_limit_by_default() {
        let profile = RetailOptionsProfile::default();
        let screen = screen_picture_interval(&profile, false, Duration::ZERO, || Some(144_000));
        assert_eq!(screen, PICTURE_INTERVAL);
        let limits = |page| page_limits(page, false, true, Some(48.0), screen).picture;
        assert_eq!(limits(ScreenPage::Battlefield), PICTURE_INTERVAL);
        assert_eq!(limits(ScreenPage::MainMenu), MENU_INTERVAL);
    }

    #[test]
    fn a_scrolling_view_draws_every_refresh_while_draws_are_quick() {
        let profile = RetailOptionsProfile::default();
        let refresh = Duration::from_nanos(1_000_000_000_000 / 144_000);
        let scrolling = |draw| screen_picture_interval(&profile, true, draw, || Some(144_000));
        assert_eq!(scrolling(refresh / 2), refresh - refresh / 16);
        assert_eq!(
            scrolling(refresh / 2 + Duration::from_micros(1)),
            PICTURE_INTERVAL
        );
        assert_eq!(
            screen_picture_interval(&profile, true, Duration::ZERO, || None),
            PICTURE_INTERVAL
        );
    }

    #[test]
    fn high_refresh_paces_a_parked_battlefield_with_either_vsync_setting() {
        let mut profile = RetailOptionsProfile {
            high_refresh_rate_in_battle: true,
            ..Default::default()
        };
        let refresh = Duration::from_millis(10);
        let parked = |profile: &RetailOptionsProfile, draw| {
            screen_picture_interval(profile, false, draw, || Some(100_000))
        };
        assert_eq!(parked(&profile, refresh / 2), refresh - refresh / 16);
        profile.vsync = false;
        assert_eq!(parked(&profile, refresh / 2), refresh);
        assert_eq!(
            parked(&profile, refresh / 2 + Duration::from_nanos(1)),
            PICTURE_INTERVAL
        );
        assert_eq!(
            screen_picture_interval(&profile, false, Duration::from_millis(18), || Some(30_000)),
            Duration::from_nanos(1_000_000_000 / 30),
        );
    }

    #[test]
    fn the_audit_flags_a_skipped_pass_that_drew_other_pixels() {
        let mut gate = RedrawGate {
            audit: Some(GateAudit::default()),
            ..RedrawGate::default()
        };
        gate.audit_presented(vec![1, 2, 3, 4], false);
        gate.audit_presented(vec![1, 2, 3, 4], true);
        gate.audit_presented(vec![9, 2, 3, 4], false);
        gate.audit_presented(vec![1, 2, 3, 4], true);
        let audit = gate.audit.as_ref().unwrap();
        assert_eq!((audit.checked, audit.differed), (2, 1));
    }
}
