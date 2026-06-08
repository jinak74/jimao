use crate::ui::score_shell::ScoreScreenModel;

const AUDIO_FADE_MS: u64 = 1_000;

const OUTCOME_VOICE_WAIT_BUCKETS: u64 = 0x78;

const VOICE_WAIT_BUCKETS: u64 = 300;

fn wall_bucket(wall_ms: u64) -> u64 {
    wall_ms >> 4
}

pub(crate) fn outcome_title(kind: crate::sim::house_state::HouseOutcomeKind) -> String {
    crate::i18n::tr(match kind {
        crate::sim::house_state::HouseOutcomeKind::Victory => "JIM:YouAreVictorious",
        crate::sim::house_state::HouseOutcomeKind::Defeat => "JIM:YouHaveLost",
    })
}

pub(crate) fn outcome_detail(kind: crate::sim::house_state::HouseOutcomeKind) -> String {
    crate::i18n::tr(match kind {
        crate::sim::house_state::HouseOutcomeKind::Victory => "JIM:EnemyForcesDefeated",
        crate::sim::house_state::HouseOutcomeKind::Defeat => "JIM:YourForcesEliminated",
    })
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct TerminationRequests {
    pub outcome_ready: bool,
    pub restart: bool,
    pub exit: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TerminationRoute {

    Outcome,

    Restart,

    Exit,
}

pub(crate) const fn route_scenario_termination(
    requests: TerminationRequests,
) -> Option<TerminationRoute> {
    if requests.outcome_ready {
        Some(TerminationRoute::Outcome)
    } else if requests.restart {
        Some(TerminationRoute::Restart)
    } else if requests.exit {
        Some(TerminationRoute::Exit)
    } else {
        None
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ScenarioOutcomeVoiceWait {
    kind: crate::sim::house_state::HouseOutcomeKind,
    started_bucket: u64,
}

impl ScenarioOutcomeVoiceWait {
    pub(crate) fn start(wall_ms: u64, kind: crate::sim::house_state::HouseOutcomeKind) -> Self {
        Self {
            kind,
            started_bucket: wall_bucket(wall_ms),
        }
    }

    pub(crate) fn kind(&self) -> crate::sim::house_state::HouseOutcomeKind {
        self.kind
    }

    pub(crate) fn tick(&self, wall_ms: u64, voices_active: bool) -> bool {
        !voices_active
            || wall_bucket(wall_ms).saturating_sub(self.started_bucket)
                >= OUTCOME_VOICE_WAIT_BUCKETS
    }

    pub(crate) fn poll_pending(
        pending: &mut Option<Self>,
        kind: crate::sim::house_state::HouseOutcomeKind,
        wall_ms: u64,
        voices_active: bool,
    ) -> bool {
        let wait = pending.get_or_insert_with(|| Self::start(wall_ms, kind));
        assert_eq!(
            wait.kind(),
            kind,
            "suspended House outcome changed during its wait"
        );
        if wait.tick(wall_ms, voices_active) {
            *pending = None;
            true
        } else {
            false
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) enum ScenarioExitDestination {

    Score {
        title: String,
        detail: String,
        model: ScoreScreenModel,
    },

    CampaignScore {
        title: String,
        detail: String,
        model: crate::ui::campaign_score_shell::CampaignScoreScreenModel,
    },

    CampaignVictoryContinue,

    CampaignDefeat,

    CooperativeResult {
        victory: bool,
    },
    MainMenu,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CampaignOutcomeRoute {
    VictoryScore,
    VictoryContinue,
    DefeatPrompt,
}

pub(crate) fn campaign_outcome_route(
    mode: super::session::SessionMode,
    outcome: crate::sim::house_state::HouseOutcomeKind,
    skip_score: bool,
) -> Option<CampaignOutcomeRoute> {
    if mode != super::session::SessionMode::Campaign {
        return None;
    }
    Some(match outcome {
        crate::sim::house_state::HouseOutcomeKind::Victory if skip_score => {
            CampaignOutcomeRoute::VictoryContinue
        }
        crate::sim::house_state::HouseOutcomeKind::Victory => CampaignOutcomeRoute::VictoryScore,
        crate::sim::house_state::HouseOutcomeKind::Defeat => CampaignOutcomeRoute::DefeatPrompt,
    })
}

pub(crate) const SCORE_THEME: &str = "SCORE";

pub(crate) fn scenario_exit_destination(
    mode: super::session::SessionMode,
    outcome: crate::sim::house_state::HouseOutcomeKind,
    skip_score: bool,
    cooperative: bool,
    title: String,
    detail: String,
    campaign_score: impl FnOnce() -> crate::ui::campaign_score_shell::CampaignScoreScreenModel,
    skirmish_score: impl FnOnce() -> ScoreScreenModel,
) -> ScenarioExitDestination {
    match campaign_outcome_route(mode, outcome, skip_score) {
        Some(CampaignOutcomeRoute::VictoryScore) => ScenarioExitDestination::CampaignScore {
            title,
            detail,
            model: campaign_score(),
        },
        Some(CampaignOutcomeRoute::VictoryContinue) => {
            ScenarioExitDestination::CampaignVictoryContinue
        }
        Some(CampaignOutcomeRoute::DefeatPrompt) => ScenarioExitDestination::CampaignDefeat,
        None if cooperative => ScenarioExitDestination::CooperativeResult {
            victory: outcome == crate::sim::house_state::HouseOutcomeKind::Victory,
        },
        None => ScenarioExitDestination::Score {
            title,
            detail,
            model: skirmish_score(),
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScenarioExitPhase {

    HoldBanner,
    FadeAudio,
    WaitForVoices,
    Done,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct ScenarioExitTick {

    pub fade_sound_master: bool,

    pub clear_sounds: bool,

    pub after_cleanup: Option<ScenarioExitAudioAction>,
    pub finished: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ScenarioExitAudioAction {

    PlayTheme(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScenarioExitVoiceAction {
    InterruptBattleControlTerminated,
}

#[derive(Debug, Clone)]
pub(crate) struct ScenarioExitCascade {
    phase: ScenarioExitPhase,
    started_at_ms: u64,
    fade_requested: bool,
    voice_wait_started_bucket: Option<u64>,
    start_voice_action: Option<ScenarioExitVoiceAction>,
    destination: Option<ScenarioExitDestination>,

    verdict: Option<crate::sim::house_state::HouseOutcomeKind>,

    banner_hold_until_ms: u64,
}

pub(crate) const BANNER_HOLD_MS: u64 = 3_000;

impl ScenarioExitCascade {
    pub(crate) fn start(wall_ms: u64, destination: ScenarioExitDestination) -> Self {
        Self::start_holding_banner(wall_ms, destination, false)
    }

    pub(crate) fn start_holding_banner(
        wall_ms: u64,
        destination: ScenarioExitDestination,
        hold_banner: bool,
    ) -> Self {
        let start_voice_action = matches!(&destination, ScenarioExitDestination::MainMenu)
            .then_some(ScenarioExitVoiceAction::InterruptBattleControlTerminated);
        Self {
            phase: if hold_banner {
                ScenarioExitPhase::HoldBanner
            } else {
                ScenarioExitPhase::FadeAudio
            },
            started_at_ms: wall_ms,
            fade_requested: false,
            voice_wait_started_bucket: None,
            start_voice_action,
            destination: Some(destination),
            verdict: None,
            banner_hold_until_ms: wall_ms.saturating_add(BANNER_HOLD_MS),
        }
    }

    pub(crate) fn with_battle_control_terminated(mut self) -> Self {
        self.start_voice_action = Some(ScenarioExitVoiceAction::InterruptBattleControlTerminated);
        self
    }

    pub(crate) fn with_verdict(mut self, kind: crate::sim::house_state::HouseOutcomeKind) -> Self {
        self.verdict = Some(kind);
        self
    }

    pub(crate) fn with_banner_hold_until(mut self, until_ms: u64) -> Self {
        self.banner_hold_until_ms = until_ms;
        self
    }

    pub(crate) fn verdict(&self) -> Option<crate::sim::house_state::HouseOutcomeKind> {
        self.verdict
    }

    pub(crate) fn holding_banner(&self) -> bool {
        self.phase == ScenarioExitPhase::HoldBanner
    }

    pub(crate) fn take_start_voice_action(&mut self) -> Option<ScenarioExitVoiceAction> {
        self.start_voice_action.take()
    }

    pub(crate) fn needs_voice_poll(&self, wall_ms: u64, master_moving: bool) -> bool {
        self.phase == ScenarioExitPhase::WaitForVoices
            || (self.phase == ScenarioExitPhase::FadeAudio
                && self.fade_done(wall_ms, master_moving))
    }

    fn fade_done(&self, wall_ms: u64, master_moving: bool) -> bool {
        self.fade_requested
            && (!master_moving || wall_ms.saturating_sub(self.started_at_ms) >= AUDIO_FADE_MS)
    }

    pub(crate) fn tick(
        &mut self,
        wall_ms: u64,
        master_moving: bool,
        voices_active: bool,
    ) -> ScenarioExitTick {
        match self.phase {

            ScenarioExitPhase::HoldBanner => {
                if wall_ms < self.banner_hold_until_ms {
                    return ScenarioExitTick::default();
                }
                log::info!("The verdict beat is over; the retail teardown starts");
                self.phase = ScenarioExitPhase::FadeAudio;
                self.started_at_ms = wall_ms;
                self.fade_requested = true;
                ScenarioExitTick {
                    fade_sound_master: true,
                    ..Default::default()
                }
            }
            ScenarioExitPhase::FadeAudio if !self.fade_done(wall_ms, master_moving) => {
                self.fade_requested = true;
                ScenarioExitTick {
                    fade_sound_master: true,
                    ..Default::default()
                }
            }
            ScenarioExitPhase::FadeAudio => {
                self.phase = ScenarioExitPhase::WaitForVoices;

                self.voice_wait_started_bucket = Some(wall_bucket(wall_ms));
                self.finish_voice_wait_if_due(wall_ms, voices_active)
            }
            ScenarioExitPhase::WaitForVoices => {
                self.finish_voice_wait_if_due(wall_ms, voices_active)
            }
            ScenarioExitPhase::Done => ScenarioExitTick {
                finished: true,
                ..Default::default()
            },
        }
    }

    fn finish_voice_wait_if_due(&mut self, wall_ms: u64, voices_active: bool) -> ScenarioExitTick {
        let voice_wait_started_bucket = self
            .voice_wait_started_bucket
            .expect("voice wait phase has a fresh start timestamp");
        let elapsed_buckets = wall_bucket(wall_ms).saturating_sub(voice_wait_started_bucket);
        if !voices_active || elapsed_buckets >= VOICE_WAIT_BUCKETS {
            self.phase = ScenarioExitPhase::Done;
            ScenarioExitTick {
                clear_sounds: true,
                after_cleanup: match self.destination.as_ref() {
                    Some(ScenarioExitDestination::Score { model, .. }) => {
                        Some(ScenarioExitAudioAction::PlayTheme(
                            model.theme.clone().unwrap_or_else(|| SCORE_THEME.into()),
                        ))
                    }
                    _ => None,
                },
                finished: true,
                ..Default::default()
            }
        } else {
            ScenarioExitTick::default()
        }
    }

    pub(crate) fn take_destination(&mut self) -> Option<ScenarioExitDestination> {
        (self.phase == ScenarioExitPhase::Done)
            .then(|| self.destination.take())
            .flatten()
    }
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::*;

    #[test]
    fn gsi_01_04_outcome_voice_wait_uses_absolute_120_bucket_boundary() {
        let wait =
            ScenarioOutcomeVoiceWait::start(15, crate::sim::house_state::HouseOutcomeKind::Victory);
        assert!(!wait.tick(1_919, true));

        assert!(wait.tick(1_920, true));
        assert!(wait.tick(16, false));
    }

    fn score_destination() -> ScenarioExitDestination {
        ScenarioExitDestination::Score {
            title: "won".to_string(),
            detail: "done".to_string(),
            model: ScoreScreenModel::default(),
        }
    }

    #[test]
    fn ares_score_exit_carries_the_side_theme_name() {
        let mut exit = ScenarioExitCascade::start(
            15,
            ScenarioExitDestination::Score {
                title: "won".to_string(),
                detail: "done".to_string(),
                model: ScoreScreenModel {
                    theme: Some("MYLOSE".to_owned()),
                    ..Default::default()
                },
            },
        );
        exit.tick(515, true, false);
        exit.tick(1_015, true, true);
        let done = exit.tick(1_016, false, false);
        assert_eq!(
            done.after_cleanup,
            Some(ScenarioExitAudioAction::PlayTheme("MYLOSE".to_owned()))
        );
    }

    #[test]
    fn production_destination_keeps_campaign_and_skirmish_models_on_their_owners() {
        use crate::app::match_runtime::session::SessionMode;
        use crate::sim::house_state::HouseOutcomeKind::{Defeat, Victory};

        let campaign_model = crate::ui::campaign_score_shell::CampaignScoreScreenModel {
            side: 0,
            par_time: "00:00:10".into(),
            your_time: "00:00:09".into(),
            enemies_destroyed: "8".into(),
            rank: "fast".into(),
            commendation: "well done".into(),
            ..Default::default()
        };
        let victory = scenario_exit_destination(
            SessionMode::Campaign,
            Victory,
            false,
            false,
            "victory".into(),
            "detail".into(),
            || campaign_model.clone(),
            || panic!("campaign victory must not build multiplayer score"),
        );
        let mut exit = ScenarioExitCascade::start(0, victory.clone());
        exit.tick(0, true, false);
        let finished = exit.tick(1_000, false, false);
        assert!(finished.finished);
        assert_eq!(
            finished.after_cleanup, None,
            "the campaign's Win movie precedes the score dialog's SCORE request"
        );
        assert!(matches!(
            victory,
            ScenarioExitDestination::CampaignScore { model, .. }
                if model == campaign_model
        ));

        let skipped = scenario_exit_destination(
            SessionMode::Campaign,
            Victory,
            true,
            false,
            "victory".into(),
            "detail".into(),
            || panic!("SkipScore must continue without a score model"),
            || panic!("SkipScore must not build multiplayer score"),
        );
        assert!(matches!(
            skipped,
            ScenarioExitDestination::CampaignVictoryContinue
        ));

        let defeat = scenario_exit_destination(
            SessionMode::Campaign,
            Defeat,
            false,
            false,
            "defeat".into(),
            "detail".into(),
            || panic!("campaign defeat does not build a score model"),
            || panic!("campaign defeat must not build multiplayer score"),
        );
        assert!(matches!(defeat, ScenarioExitDestination::CampaignDefeat));

        let skirmish = scenario_exit_destination(
            SessionMode::Skirmish,
            Victory,
            false,
            false,
            "victory".into(),
            "detail".into(),
            || panic!("skirmish must not build campaign score"),
            || ScoreScreenModel {
                side: 3,
                ..ScoreScreenModel::default()
            },
        );
        assert!(matches!(
            skirmish,
            ScenarioExitDestination::Score { model, .. } if model.side == 3
        ));

        let cooperative = scenario_exit_destination(
            SessionMode::Lan,
            Defeat,
            false,
            true,
            "defeat".into(),
            "detail".into(),
            || panic!("co-op must not build campaign score"),
            || panic!("co-op skips the multiplayer score dialog"),
        );
        assert!(matches!(
            cooperative,
            ScenarioExitDestination::CooperativeResult { victory: false }
        ));
    }

    #[test]
    fn termination_router_takes_outcome_then_restart_then_exit() {
        let route = |outcome_ready, restart, exit| {
            route_scenario_termination(TerminationRequests {
                outcome_ready,
                restart,
                exit,
            })
        };
        assert_eq!(route(false, false, false), None);
        assert_eq!(route(true, true, true), Some(TerminationRoute::Outcome));
        assert_eq!(route(true, false, true), Some(TerminationRoute::Outcome));
        assert_eq!(route(false, true, true), Some(TerminationRoute::Restart));
        assert_eq!(route(false, true, false), Some(TerminationRoute::Restart));
        assert_eq!(route(false, false, true), Some(TerminationRoute::Exit));
    }

    #[test]
    fn gsi_01_04_outcome_fade_voice_wait_then_score_theme() {
        let mut exit = ScenarioExitCascade::start(15, score_destination());
        assert_eq!(exit.take_start_voice_action(), None);

        let half = exit.tick(515, true, false);
        assert!(half.fade_sound_master);
        assert!(!half.clear_sounds && !half.finished);
        assert!(exit.take_destination().is_none());

        let fade_edge = exit.tick(1_015, true, true);
        assert!(!fade_edge.fade_sound_master);
        assert!(!fade_edge.clear_sounds && !fade_edge.finished);
        assert!(exit.take_destination().is_none());

        let voice_done = exit.tick(1_016, false, false);
        assert!(voice_done.clear_sounds && voice_done.finished);
        assert_eq!(
            voice_done.after_cleanup,
            Some(ScenarioExitAudioAction::PlayTheme("SCORE".to_owned()))
        );
        assert!(matches!(
            exit.take_destination(),
            Some(ScenarioExitDestination::Score { .. })
        ));
    }

    #[test]
    fn gsi_01_04_trailing_voice_wait_is_bounded_to_300_buckets() {
        let mut exit = ScenarioExitCascade::start(15, ScenarioExitDestination::MainMenu);
        assert_eq!(
            exit.take_start_voice_action(),
            Some(ScenarioExitVoiceAction::InterruptBattleControlTerminated)
        );
        assert_eq!(exit.take_start_voice_action(), None);

        let half = exit.tick(515, true, true);
        assert!(half.fade_sound_master);
        assert!(!exit.needs_voice_poll(1_014, true));
        assert!(exit.needs_voice_poll(1_015, true));

        let fade_edge = exit.tick(1_015, true, true);
        assert!(!fade_edge.clear_sounds && !fade_edge.finished);

        let before_ceiling = exit.tick(5_807, false, true);
        assert!(!before_ceiling.clear_sounds && !before_ceiling.finished);

        let ceiling = exit.tick(5_808, false, true);
        assert!(ceiling.clear_sounds && ceiling.finished);
        assert_eq!(ceiling.after_cleanup, None);
        assert!(matches!(
            exit.take_destination(),
            Some(ScenarioExitDestination::MainMenu)
        ));
    }

    #[test]
    fn exit_fade_ends_when_the_master_stops_moving() {
        let mut exit = ScenarioExitCascade::start(0, score_destination());
        assert!(exit.tick(0, true, false).fade_sound_master);
        assert!(!exit.needs_voice_poll(500, true));
        assert!(exit.tick(500, true, false).fade_sound_master);
        assert!(exit.needs_voice_poll(516, false));
        assert!(exit.tick(516, false, false).finished);
    }

    #[test]
    fn gsi_01_04_voice_ceiling_starts_when_delayed_fade_wait_finishes() {
        let mut exit = ScenarioExitCascade::start(15, score_destination());

        assert!(exit.tick(3_015, false, true).fade_sound_master);
        let late_fade_completion = exit.tick(3_015, true, true);
        assert!(!late_fade_completion.fade_sound_master && !late_fade_completion.finished);

        let old_nominal_ceiling = exit.tick(5_815, false, true);
        assert!(!old_nominal_ceiling.finished);

        let before_fresh_ceiling = exit.tick(7_807, false, true);
        assert!(!before_fresh_ceiling.finished);

        let fresh_ceiling = exit.tick(7_808, false, true);
        assert!(fresh_ceiling.clear_sounds && fresh_ceiling.finished);
    }

    #[test]
    fn the_verdict_beat_holds_the_teardown() {
        let mut exit = ScenarioExitCascade::start_holding_banner(0, score_destination(), true);
        assert!(exit.holding_banner());
        for wall_ms in [0, 500, BANNER_HOLD_MS - 1] {
            let tick = exit.tick(wall_ms, false, false);
            assert!(
                !tick.fade_sound_master && !tick.clear_sounds && !tick.finished,
                "{wall_ms} ms must not start the teardown"
            );
            assert!(!tick.clear_sounds);
            assert!(exit.take_destination().is_none());
        }
        let tick = exit.tick(BANNER_HOLD_MS, true, false);
        assert!(
            tick.fade_sound_master,
            "the master fade starts after the verdict's beat"
        );
        assert!(!exit.holding_banner());
        assert!(exit.take_destination().is_none());
    }

    #[test]
    fn a_card_that_played_under_a_clip_has_no_extra_beat() {
        let card_at = 10_000;
        let router_at = card_at + 12_000;
        let mut exit =
            ScenarioExitCascade::start_holding_banner(router_at, score_destination(), true)
                .with_banner_hold_until(card_at + BANNER_HOLD_MS);
        assert!(exit.holding_banner());
        let tick = exit.tick(router_at, false, false);
        assert!(
            tick.fade_sound_master,
            "the card's own beat is spent by the clip under it"
        );
        assert!(!exit.holding_banner());
    }

    #[test]
    fn a_card_with_no_clip_keeps_its_beat_from_the_flag() {
        let card_at = 10_000;
        let mut exit =
            ScenarioExitCascade::start_holding_banner(card_at, score_destination(), true)
                .with_banner_hold_until(card_at + BANNER_HOLD_MS);
        assert!(exit.holding_banner());
        assert!(
            !exit
                .tick(card_at + BANNER_HOLD_MS - 1, false, false)
                .fade_sound_master
        );
        assert!(
            exit.tick(card_at + BANNER_HOLD_MS, false, false)
                .fade_sound_master
        );
    }

    #[test]
    fn an_unheld_exit_starts_the_retail_teardown() {
        let mut exit = ScenarioExitCascade::start_holding_banner(0, score_destination(), false);
        assert!(!exit.holding_banner());
        assert!(exit.tick(0, true, false).fade_sound_master);
    }
}
