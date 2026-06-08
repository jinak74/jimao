use crate::map::basic::BasicSection;

pub(crate) struct MatchState {
    pub(crate) startup: super::startup::MatchStartup,

    pub(crate) session: super::session::MatchSession,


    pub(crate) network_failure: Option<super::network_failure::NetworkFailureModal>,

    pub(crate) frame_stopped: bool,

    pub(crate) jol_match: Option<crate::app::jol_game::Match>,
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub(crate) direct_jol: crate::app::jol_quic::DirectLaunch,
    #[cfg(all(feature = "wasm-net", target_arch = "wasm32", target_os = "unknown"))]
    pub(crate) direct_jol_web: crate::app::jol_web::DirectLaunch,


    pub(crate) sim_runtime: super::sim_host::SimHost,

    pub(crate) input: crate::app::input::state::MatchInputState,

    pub(crate) match_presentation: crate::app::presentation::state::MatchPresentationState,

    pub(crate) match_audio: crate::app::match_audio::MatchAudioState,

    pub(crate) match_diagnostics: crate::app::match_diagnostics::MatchDiagnosticsState,


    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) telemetry_timing: super::telemetry::TickTimingRing,

    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) telemetry_history: super::telemetry::MatchHistory,

    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) report_history: super::telemetry::ReportHistory,
    #[cfg(feature = "telemetry-dashboard")]
    pub(crate) telemetry_tick_rate: super::telemetry::TickRateMeter,
    pub(crate) map_basic: BasicSection,

    pub(crate) campaign_names: crate::rules::campaign_loading::CampaignScenarioNames,

    pub(crate) map_ranking: crate::map::ranking::RankingSection,

    pub(crate) loaded_map_source: Option<crate::map::source::LoadedMapSource>,

    pub(crate) loaded_map_hash: Option<u64>,

    pub(crate) scenario_outcome:
        Option<crate::app::match_runtime::scenario_exit::ScenarioOutcomeVoiceWait>,

    pub(crate) scenario_exit: Option<crate::app::match_runtime::scenario_exit::ScenarioExitCascade>,

    pub(crate) scenario_restart_requested: bool,

    pub(crate) scenario_elapsed_clock: crate::app::match_runtime::frame_pacer::ScenarioElapsedClock,

    pub(crate) configured_input_delay_ticks: u64,

    pub(crate) sandbox_full_visibility: bool,

    pub(crate) debug_pause: bool,
}

impl MatchState {

    pub(crate) fn presentation_paused(&self, screen: &crate::ui::game_screen::GameScreen) -> bool {
        presentation_pause_for_screen(
            screen,
            self.paused(),
            self.sim_runtime.runtime().map(|rt| rt.simulation.session()),
        )
    }

    pub(crate) fn elapsed_clock_paused(&self, screen: &crate::ui::game_screen::GameScreen) -> bool {
        elapsed_clock_pause_for_screen(
                screen,
                self.session_mode(),
                self.match_presentation.in_game_menu.is_open(),
                self.match_presentation
                    .radar_anim
                    .as_ref()
                    .is_some_and(|radar| radar.movie_pause()),
                self.sim_runtime
                    .runtime()
                    .is_some_and(|runtime| runtime.simulation.session().scenario_paused()),
                self.match_presentation.commander_feedback.result_waits(),
            )
    }

    pub(crate) fn paused(&self) -> bool {
        self.local_paused()
    }

    pub(crate) fn local_paused(&self) -> bool {
        self.match_presentation.in_game_menu.is_open()
            || self.debug_pause
            || self
                .match_presentation
                .radar_anim
                .as_ref()
                .is_some_and(|radar| radar.movie_pause())
    }








    pub(crate) fn main_tick_frozen(&self) -> bool {
        self.sim_runtime
            .runtime()
            .is_some_and(|rt| rt.simulation.pending_network_failure().is_some())
            || self.debug_pause
           
            || super::scenario_pause::blocks_main_tick(
                self.session_mode(),
                self.sim_runtime
                    .runtime()
                    .is_some_and(|rt| rt.simulation.session().scenario_paused()),
            )
            || (self.match_presentation.in_game_menu.is_open() && !self.session_mode().is_network())
    }

    pub(crate) fn session_mode(&self) -> super::session::SessionMode {
        held_session_mode(
            &self.session,
            self.sim_runtime.runtime().map(|rt| rt.simulation.session()),
        )
    }

    pub(crate) fn local_player_owner(&self) -> Option<&str> {
        self.sim_runtime
            .runtime()
            .and_then(|runtime| scenario_local_owner(&runtime.simulation))
    }

    pub(crate) fn sim_view(&self) -> Option<crate::sim::runtime::SimView<'_>> {
        self.sim_runtime.runtime().map(|rt| rt.view())
    }

    pub(crate) fn resolved_terrain(
        &self,
    ) -> Option<&crate::map::resolved_terrain::ResolvedTerrainGrid> {
        self.sim_runtime.runtime()?.simulation.resolved_terrain()
    }

    pub(crate) fn terrain_template(
        &self,
    ) -> Option<&crate::map::resolved_terrain::ResolvedTerrainGrid> {
        self.sim_runtime
            .runtime()
            .and_then(|rt| rt.resources.terrain_template.as_ref())
    }

    pub(crate) fn refresh_relation_colors(&mut self) {

        if self.match_presentation.team_colors && self.match_presentation.team_by_owner.is_none() {
            let teams = self.launch_teams_by_owner();
            self.match_presentation.team_by_owner = Some(teams);
        }
        let Some(runtime) = self.sim_runtime.runtime() else {
            return;
        };
        let sim = &runtime.simulation;
        let map = self.match_presentation.colour_override(
            sim,
            scenario_local_owner(sim),
            self.match_presentation.team_by_owner.as_ref(),
            &runtime.resources.rules.enemy_team_palette,
        );
        self.match_presentation.set_colour_override(map);
    }

    fn launch_teams_by_owner(&self) -> std::collections::HashMap<String, Option<u8>> {
        let launch = self.startup.offline_launch();
        let mut teams = std::collections::HashMap::new();
        let Some(launch) = launch else {
            return teams;
        };
        for slot in crate::sim::scenario_bootstrap::normalized_launch_slots(launch) {
            let team = match slot.team() {
                crate::skirmish_launch::LaunchTeam::Team(team) => Some(team),
                crate::skirmish_launch::LaunchTeam::None => None,
            };
            teams.insert(
                slot.owner_name.to_ascii_uppercase(),
                if slot.observer { None } else { team },
            );
        }
        teams
    }
}


fn elapsed_clock_pause_for_screen(
    screen: &crate::ui::game_screen::GameScreen,
    mode: super::session::SessionMode,
    menu_open: bool,
    movie_paused: bool,
    scenario_paused: bool,
    result_waits: bool,
) -> bool {
    matches!(screen, crate::ui::game_screen::GameScreen::InGame)
        && (movie_paused
            || result_waits
            || (menu_open && !mode.is_network())
            || super::scenario_pause::blocks_main_tick(mode, scenario_paused))
}

fn presentation_pause_for_screen(
    screen: &crate::ui::game_screen::GameScreen,
    local_pause: bool,
    scenario: Option<&crate::sim::scenario_session::ScenarioSession>,
) -> bool {
    matches!(screen, crate::ui::game_screen::GameScreen::InGame)
        && (local_pause || scenario.is_some_and(|session| session.scenario_paused()))
}

fn held_session_mode(
    session: &super::session::MatchSession,
    world: Option<&crate::sim::scenario_session::ScenarioSession>,
) -> super::session::SessionMode {
    session.shell_mode().unwrap_or_else(|| {
        world
            .expect("only an installed world holds GameMode")
            .game_mode()
    })
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::{
        elapsed_clock_pause_for_screen, held_session_mode, presentation_pause_for_screen,
    };
    use crate::app::match_runtime::session::{MatchSession, SessionMode};
    use crate::sim::world::Simulation;
    use crate::ui::game_screen::GameScreen;


    #[test]
    fn game_mode_reads_from_its_one_holder() {
        let mut session = MatchSession::default();
        let mut world = Simulation::with_seed(0);
        world.install_session_mode(SessionMode::Skirmish);

        assert_eq!(held_session_mode(&session, None), SessionMode::Campaign);
        assert_eq!(
            held_session_mode(&session, Some(world.session())),
            SessionMode::Campaign
        );
        session.begin_offline(SessionMode::Skirmish, None);
        session.hand_mode_to_world(world.session().game_mode());
        assert_eq!(
            held_session_mode(&session, Some(world.session())),
            SessionMode::Skirmish
        );

        session.begin_direct_jol("Commander".to_owned());
        assert_eq!(
            held_session_mode(&session, Some(world.session())),
            SessionMode::Jol
        );
    }

    #[test]
    fn a_result_waiting_for_a_clip_keeps_the_score_clock_stopped() {
        let paused = |result_waits| {
            elapsed_clock_pause_for_screen(
                &GameScreen::InGame,
                SessionMode::Skirmish,
                false,
                false,
                false,
                result_waits,
            )
        };
        assert!(!paused(false));
        assert!(paused(true));
    }

    #[test]
    fn retained_pause_does_not_leak_into_result_or_shell_audio() {
        assert!(elapsed_clock_pause_for_screen(
            &GameScreen::InGame,
            SessionMode::Skirmish,
            true,
            false,
            false,
            false
        ));
        assert!(!elapsed_clock_pause_for_screen(
            &GameScreen::InGame,
            SessionMode::Jol,
            true,
            false,
            true,
            false
        ));
        assert!(elapsed_clock_pause_for_screen(
            &GameScreen::InGame,
            SessionMode::Jol,
            true,
            true,
            false,
            false
        ));
        let mut sim = Simulation::with_seed(0);
        sim.publish_scenario_started();
        sim.pause_scenario_for_test(2);
        assert!(presentation_pause_for_screen(
            &GameScreen::InGame,
            false,
            Some(sim.session())
        ));

        for screen in [
            GameScreen::MissionResult {
                title: String::new(),
                detail: String::new(),
            },
            GameScreen::MainMenu,
            GameScreen::Loading,
        ] {
            assert!(
                !presentation_pause_for_screen(&screen, false, Some(sim.session())),
                "{screen:?}"
            );
        }

        assert!(sim.session().scenario_pause_timed());
        assert!(presentation_pause_for_screen(
            &GameScreen::InGame,
            false,
            Some(sim.session())
        ));
        sim.expire_scenario_pause_for_test();
        assert!(!presentation_pause_for_screen(
            &GameScreen::InGame,
            false,
            Some(sim.session())
        ));
        assert!(presentation_pause_for_screen(
            &GameScreen::InGame,
            true,
            Some(sim.session())
        ));
    }
}

pub(crate) fn scenario_local_owner(simulation: &crate::sim::world::Simulation) -> Option<&str> {
    simulation
        .session()
        .current_house()
        .map(|owner| simulation.interner().resolve(owner))
}
