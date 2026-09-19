#[cfg(feature = "telemetry-dashboard")]
use crate::util::time::Instant;
use std::path::Path;

use crate::app::AppState;
use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::input::commands::{preferred_local_owner, preferred_local_owner_name};
use crate::app::match_runtime::session::SessionMode;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;

use crate::app::types::SIM_TICK_MS;
use crate::map::terrain;
use crate::sim::production;
use crate::sim::replay::ReplayLog;
use crate::sim::trigger_runtime::TriggerEffect;
use crate::sim::world::{FrameEffects, LifecycleOutput, SimFrameOutput, TickLane};
use crate::ui::game_screen::GameScreen;

const REPLAYS_DIR: &str = "replays";

pub(crate) fn flush_replay_log(state: &mut AppState) {
    let can_finish_queue = false;
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let can_finish_queue = can_finish_queue && state.frontend.graphics_lost.is_none();
    let active = &mut state.match_state;
    let session_tick = match replay_flush_facts(
        &mut active.sim_runtime,
        active.match_diagnostics.replay_log.as_mut(),
        active.frame_stopped,
        can_finish_queue,
    ) {
        ReplayFlush::Sealed(tick) => tick,
        ReplayFlush::QueueHandoff(pending) => {

            finish_threaded_output(state, pending, None);
            let active = &mut state.match_state;
            seal_replay_log(
                &active.sim_runtime,
                active.match_diagnostics.replay_log.as_mut(),
                active.frame_stopped,
            )
        }
    };
    write_replay_log(&mut state.match_state.match_diagnostics, session_tick);
}

pub(crate) fn preserve_replay_after_panic(match_state: &mut MatchState) {
    let session_tick = match_state
        .sim_runtime
        .runtime()
        .map_or(0, |rt| rt.simulation.session().tick());
    write_replay_log(&mut match_state.match_diagnostics, session_tick);
}

fn write_replay_log(
    match_diagnostics: &mut crate::app::match_diagnostics::MatchDiagnosticsState,
    session_tick: u64,
) {
    match match_diagnostics.flush_to(session_tick, Path::new(REPLAYS_DIR), replay_flush_time()) {
        Ok(Some(flush)) => log::info!(
            "Deterministic diagnostic log flushed: {} ticks -> {}",
            flush.tick_count,
            flush.path.display()
        ),
        Ok(None) => {}
        Err(e) => log::error!("Diagnostic-log flush failed: {e}"),
    }
}

pub(crate) fn prepare_replay_recording(
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
) {
    if let Some(rt) = match_state.sim_runtime.runtime() {
        use crate::sim::replay::ReplayLaunchInput;
        let jol = match_state.jol_match.as_ref().map(|game| game.replay_start());
        let launch = jol
            .map(|(launch, _)| ReplayLaunchInput::Slots(launch))
            .or_else(|| {
                match_state.startup.offline_launch().map(ReplayLaunchInput::Slots)
            });
        let _ = match_state.match_diagnostics.get_or_begin_replay(rt);
        match_state.match_diagnostics.retain_replay_startup(
            rt,
            launch,
            match_state.loaded_map_source.as_ref(),
            match_state.loaded_map_hash,
            jol.map_or(SIM_TICK_MS, |(_, tick_ms)| tick_ms),
            crate::sim::replay::ReplayStartOptions {
                every_frame_network: false,
                quick_coop_starts: false,
                personal_rules: process_assets
                    .native_rules()
                    .map(|owner| owner.personal_rules().clone())
                    .unwrap_or_default(),
                campaign_carry_over: None,
            },
        );
    }
}

pub(crate) fn close_replay_segment_for_new_timeline(state: &mut AppState) {

    finish_threaded_tick(state, None);
    let active = &mut state.match_state;
    let session_tick = seal_replay_log(
        &active.sim_runtime,
        active.match_diagnostics.replay_log.as_mut(),
        active.frame_stopped,
    );
    match state
        .match_state
        .match_diagnostics
        .close_segment_for_new_timeline(session_tick, Path::new(REPLAYS_DIR), replay_flush_time())
    {
        Ok(Some(flush)) => log::info!(
            "Deterministic diagnostic log flushed: {} ticks -> {}",
            flush.tick_count,
            flush.path.display()
        ),
        Ok(None) => {}
        Err(e) => {
            log::error!("Diagnostic-log close failed at timeline boundary; segment discarded: {e}")
        }
    }
}

enum ReplayFlush {
    Sealed(u64),
    QueueHandoff(ThreadedTick),
}

fn replay_flush_facts(
    host: &mut super::sim_host::SimHost,
    mut replay_log: Option<&mut ReplayLog>,
    mut frame_stopped: bool,
    can_finish_queue: bool,
) -> ReplayFlush {

    if let Some(pending) = take_threaded_tick(host, replay_log.as_deref_mut()) {
        if can_finish_queue
            && pending
                .output
                .as_ref()
                .is_ok_and(|output| output.network_waiting)
        {
            return ReplayFlush::QueueHandoff(pending);
        }
        frame_stopped |= pending.output.is_err();
    }
    ReplayFlush::Sealed(seal_replay_log(host, replay_log, frame_stopped))
}

fn seal_replay_log(
    host: &super::sim_host::SimHost,
    replay_log: Option<&mut ReplayLog>,
    frame_stopped: bool,
) -> u64 {
    let Some(rt) = host.home_runtime() else {
        return 0;
    };
    if !frame_stopped && let Some(log) = replay_log {
        log.finish(&rt.simulation);
    }
    rt.simulation.session().tick()
}

fn replay_flush_time() -> u64 {
    crate::util::time::SystemTime::now()
        .duration_since(crate::util::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub(crate) fn drive_local_player_outcome_exit(state: &mut AppState, wall_ms: u64) {
    if !matches!(state.frontend.screen, GameScreen::InGame)
        || state.match_state.scenario_exit.is_some()
    {
        return;
    }
    if state.match_state.jol_match.as_ref().is_some_and(|game| {
        game.end_reason() != Some(jimao_jol_protocol::EndReason::Complete)
    }) {
        return;
    }
    let Some(owner) = state.match_state.local_player_owner().map(str::to_owned) else {
        return;
    };
    let outcome = state
        .match_state
        .sim_runtime
        .runtime()
        .map(|rt| &rt.simulation)
        .filter(|sim| sim.pending_outcome_wait().is_none())
        .and_then(|sim| {
            sim.interner()
                .get(&owner)
                .and_then(|owner| sim.ready_outcome_for_owner(owner))
        });
    let Some(outcome) = outcome.map(|outcome| outcome.kind) else {
        return;
    };

    if state.frontend.external_launch && super::watching::active(&state.match_state) {
        log::info!("The watched match is decided; the watcher leaves it");
        crate::app::App::leave_network_wait_to_main_menu(state);
        return;
    }

    if crate::app::commander_feedback::owe_the_verdict_a_clip(
        &state.frontend,
        &mut state.match_state,
        &state.persistence.options_profile,
        wall_ms,
    ) {
        return;
    }
    log::info!(
        "Match end ready for local player '{owner}': {}",
        crate::app::match_runtime::scenario_exit::outcome_title(outcome)
    );
    crate::app::App::record_match_result(
        &mut state.frontend,
        &state.match_state,
        match outcome {
            crate::sim::house_state::HouseOutcomeKind::Victory => {
                crate::app::cncnet::ExternalMatchResult::Won
            }
            crate::sim::house_state::HouseOutcomeKind::Defeat => {
                crate::app::cncnet::ExternalMatchResult::Lost
            }
        },
    );

    crate::app::radar_movie::retire(
        &state.platform,
        &state.renderer,
        &state.diag,
        &state.frontend,
        &mut state.match_state,
        &state.process_assets,
        &mut state.audio,
        &state.persistence,
        wall_ms,
    );
    crate::app::chrono_screen::retire(
        &state.frontend.screen,
        &mut state.match_state,
        &mut state.audio,
        wall_ms,
    );

    if crate::app::commander_feedback::take_withheld_verdict_line(
        &mut state.match_state.match_presentation,
    ) {
        crate::app::radar_movie::resume_eva_outside_prelude(&mut state.audio);
        play_outcome_eva(
            &state.match_state.sim_runtime,
            &state.process_assets,
            &mut state.audio,
            outcome,
        );
    }
    state.frontend.finished_game_count = state.frontend.finished_game_count.saturating_add(1);
    let elapsed_score_ticks = state
        .match_state
        .scenario_elapsed_clock
        .stop_buckets(wall_ms);
    let elapsed_seconds = elapsed_score_ticks / 60;

    let cooperative = crate::app::cooperative_round::applies(&state.match_state);
    if cooperative {
        crate::app::cooperative_round::mission_ended(
            &state.platform,
            &state.renderer,
            &state.diag,
            &mut state.frontend,
            &mut state.match_state,
            &state.process_assets,
            &mut state.audio.sfx_player,
            &state.persistence,
            elapsed_score_ticks,
        );
    }

    let entry = local_end_game_entry(&state.frontend, &state.match_state, outcome);
    let banner = entry.as_ref().and_then(|entry| entry.banner_art());

    let custom_banner = state.persistence.options_profile.custom_end_game_banner && entry.is_some();
    let visible_skirmish = state.match_state.session_mode() == SessionMode::Skirmish
        && !state.platform.window_hidden
        && crate::app::presentation::outcome_banner::visible_verdict(&state.match_state)
            == Some(outcome);
    let hold_banner = state
        .match_state
        .match_presentation
        .outcome_banner_presentation
        .hold_on_exit(outcome, custom_banner, visible_skirmish);
    log::info!(
        "Match end: verdict entry={} card={} hold_banner={hold_banner}",
        entry.is_some(),
        banner.is_some(),
    );

    start_verdict_theme(
        &state.frontend,
        &state.match_state,
        &state.process_assets,
        &mut state.audio,
        &state.persistence.options_profile,
        outcome,
        wall_ms,
    );
    let title = crate::app::match_runtime::scenario_exit::outcome_title(outcome);
    let detail = crate::app::match_runtime::scenario_exit::outcome_detail(outcome);
    let destination = super::scenario_exit::scenario_exit_destination(
        state.match_state.session_mode(),
        outcome,
        state.match_state.map_basic.skip_score.unwrap_or(false),
        cooperative,
        title,
        detail,
        || {
            build_campaign_score_screen_model(
                &state.match_state,
                &state.process_assets,
                &state.persistence.options_profile,
                elapsed_score_ticks,
            )
        },
        || {
            build_score_screen_model(
                &state.frontend,
                &state.match_state,
                &state.process_assets,
                &state.persistence.options_profile,
                elapsed_seconds,
                false,
            )
        },
    );

    let cascade =
        crate::app::match_runtime::scenario_exit::ScenarioExitCascade::start_holding_banner(
            wall_ms,
            destination,
            hold_banner,
        )

        .with_verdict(outcome);

    let cascade = if custom_banner
        && let Some(card_at) = crate::app::commander_feedback::verdict_card_shown_at_ms(
            &state.match_state.match_presentation,
        ) {
        cascade.with_banner_hold_until(
            card_at.saturating_add(crate::app::match_runtime::scenario_exit::BANNER_HOLD_MS),
        )
    } else {
        cascade
    };
    state.match_state.scenario_exit = Some(cascade);
}

fn local_end_game_entry<'a>(
    frontend: &'a FrontendState,
    match_state: &'a MatchState,
    outcome: crate::sim::house_state::HouseOutcomeKind,
) -> Option<crate::rules::end_game::EndGamePresentation<'a>> {
    let sim = &match_state.sim_runtime.runtime()?.simulation;

    if sim.session().uses_campaign_world() {
        return None;
    }
    let house = sim
        .session()
        .current_house()
        .and_then(|owner| sim.houses().get(&owner))?;
    let kind = match outcome {
        crate::sim::house_state::HouseOutcomeKind::Victory => {
            crate::rules::end_game::EndGameKind::Victory
        }
        crate::sim::house_state::HouseOutcomeKind::Defeat => {
            crate::rules::end_game::EndGameKind::Defeat
        }
    };
    let country = sim.resolve(house.country()?);
    crate::app::state::active_rules(frontend, match_state)?
        .end_game_screens()
        .presentation(country, kind)
}

pub(crate) fn start_verdict_theme(
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    profile: &RetailOptionsProfile,
    outcome: crate::sim::house_state::HouseOutcomeKind,
    wall_ms: u64,
) {
    if !profile.custom_end_game_banner {
        return;
    }
    let theme = local_end_game_entry(frontend, match_state, outcome)
        .and_then(|entry| entry.banner_music().map(str::to_owned));
    let Some(theme) = theme else {
        return;
    };
    let Some(assets) = process_assets.manager() else {
        return;
    };
    audio.play_theme(&theme, assets, wall_ms);
    log::info!("Match end: the battlefield theme switches to '{theme}'");
}

pub(crate) fn play_outcome_eva(
    sim_runtime: &SimHost,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    outcome: crate::sim::house_state::HouseOutcomeKind,
) {
    let campaign = sim_runtime
        .runtime()
        .is_none_or(|runtime| runtime.simulation.session().uses_campaign_world());
    let event = crate::app::match_runtime::sound_dispatch::outcome_eva_event(outcome, campaign);
    let (Some(sfx), Some(catalog), Some(assets)) = (
        audio.sfx_player.as_mut(),
        process_assets.audio_catalog(),
        process_assets.manager(),
    ) else {
        return;
    };
    if sfx.play_eva(event, None, catalog.eva(), assets, catalog.index()) {
        log::info!("Match end: the verdict speaks '{event}'");
    } else {
        log::warn!("Match end: '{event}' was not admitted; the verdict stays silent");
    }
}

fn build_campaign_score_screen_model(
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    profile: &RetailOptionsProfile,
    elapsed_score_ticks: i32,
) -> crate::ui::campaign_score_shell::CampaignScoreScreenModel {
    let difficulty = match_state
        .sim_runtime
        .runtime()
        .and_then(|runtime| {
            runtime
                .simulation
                .session()
                .campaign_house_difficulties()

                .map(|(player, _)| player as i32)
        })
        .unwrap_or(profile.difficulty);
    let houses = match_state.sim_runtime.runtime().map(|runtime| {
        runtime
            .simulation
            .houses()
            .values()
            .map(|house| (house.player_control(), house.stats().kills()))
            .collect::<Vec<_>>()
    });
    let side = match_state
        .sim_runtime
        .runtime()
        .and_then(|runtime| {
            runtime
                .simulation
                .session()
                .current_house()
                .and_then(|owner| runtime.simulation.houses().get(&owner))
                .map(|house| house.side_index())
        })
        .unwrap_or(0);
    let mut model = build_campaign_score_screen_model_from_sources(
        elapsed_score_ticks,
        difficulty,
        &match_state.map_ranking,
        houses.unwrap_or_default(),
        side,
        |key| resolve_campaign_score_label(process_assets, key),
    );
    model.theme = process_assets
        .side_score_theme(
            side,
            crate::rules::ruleset::ScoreTheme::Campaign {
                over_par: model.over_par,
            },
        )
        .map(str::to_owned);
    model
}

fn build_campaign_score_screen_model_from_sources(
    elapsed_score_ticks: i32,
    difficulty: i32,
    ranking: &crate::map::ranking::RankingSection,
    houses: impl IntoIterator<Item = (bool, u32)>,
    side: i32,
    mut resolve_label: impl FnMut(&str) -> String,
) -> crate::ui::campaign_score_shell::CampaignScoreScreenModel {
    let mut model = crate::ui::campaign_score_shell::CampaignScoreScreenModel {
        side,
        ..Default::default()
    };
    let elapsed_score_seconds = elapsed_score_ticks / 60;
    model.your_time = format_campaign_score_time(elapsed_score_seconds);
    let par_score_ticks = ranking.par_time_for_difficulty(difficulty);
    let par_score_seconds = par_score_ticks / 60;
    model.par_time = format_campaign_score_time(par_score_seconds);

    model.over_par = elapsed_score_seconds > par_score_seconds;
    let (rank_key, commendation_key) = if elapsed_score_seconds <= par_score_seconds {
        (&ranking.under_par_title, &ranking.under_par_message)
    } else {
        (&ranking.over_par_title, &ranking.over_par_message)
    };
    model.rank = resolve_label(rank_key);
    model.commendation = resolve_label(commendation_key);

    let enemies_destroyed = houses
        .into_iter()
        .fold(0u32, |sum, (player_control, kills)| {
            if player_control {
                sum.wrapping_add(kills)
            } else {
                sum
            }
        });
    model.enemies_destroyed = enemies_destroyed.to_string();
    model
}

fn resolve_campaign_score_label(process_assets: &ProcessAssets, native_key: &str) -> String {
    process_assets.csf_text(native_key)
}

fn format_campaign_score_time(total_seconds: i32) -> String {
    let hours = total_seconds / 3_600;
    let minutes = (total_seconds % 3_600) / 60;
    let seconds = total_seconds % 60;
    format!("{hours:02}:{minutes:02}:{seconds:02}")
}

#[cfg(all(test, tests_app_match))]
mod campaign_score_model_tests {
    use super::build_campaign_score_screen_model_from_sources;
    use crate::assets::csf_file::test_csf;
    use crate::map::ranking::parse_ranking_section;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::house_state::MatchStatistics;

    #[test]
    fn campaign_score_model_uses_ranking_difficulty_native_buckets_csf_and_player_control_kills() {
        let ranking = parse_ranking_section(&IniFile::from_str(
            "[Ranking]\nParTimeEasy=00:00:01\nParTimeMedium=00:00:02\nParTimeHard=00:00:15\nUnderParTitle=GUI:FastRank\nUnderParMessage=GUI:FastMessage\nOverParTitle=GUI:SlowRank\nOverParMessage=GUI:SlowMessage\n",
        ));
        let csf = test_csf(&[
            ("GUI:FastRank", "Gold"),
            ("GUI:FastMessage", "Under par"),
            ("GUI:SlowRank", "Silver"),
            ("GUI:SlowMessage", "Over par"),
        ]);

        let player_a = MatchStatistics::from_totals_for_test(3, 2, 0, 0, 0);
        let player_b = MatchStatistics::from_totals_for_test(4, 1, 0, 0, 0);
        let computer = MatchStatistics::from_totals_for_test(90, 10, 0, 0, 0);
        let houses = [
            (true, player_a.kills()),
            (true, player_b.kills()),
            (false, computer.kills()),
        ];
        let resolve = |key: &str| csf.text(key).into_owned();

        let equal_bucket =
            build_campaign_score_screen_model_from_sources(959, 2, &ranking, houses, 0, resolve);
        assert_eq!(equal_bucket.par_time, "00:00:15");
        assert_eq!(equal_bucket.your_time, "00:00:15");
        assert_eq!(equal_bucket.rank, "Gold");
        assert_eq!(equal_bucket.commendation, "Under par");
        assert_eq!(equal_bucket.enemies_destroyed, "10");

        let over_bucket =
            build_campaign_score_screen_model_from_sources(960, 2, &ranking, houses, 0, |key| {
                csf.text(key).into_owned()
            });
        assert_eq!(over_bucket.your_time, "00:00:16");
        assert_eq!(over_bucket.rank, "Silver");
        assert_eq!(over_bucket.commendation, "Over par");
        assert_eq!(over_bucket.enemies_destroyed, "10");
    }
}

fn resolve_score_rows(
    sim: &crate::sim::world::Simulation,
    snapshot: &crate::sim::score::TerminalScoreSnapshot,
    sources: &crate::app::presentation::house_ui::HouseUiSources<'_>,
    country_name: impl Fn(crate::sim::intern::InternedId) -> Option<String>,
) -> Vec<crate::ui::score_shell::ScoreRow> {
    let mut rows: Vec<_> = snapshot
        .rows
        .iter()
        .map(|raw| crate::ui::score_shell::ScoreRow {
            name: sources.ui_name(sim, raw.owner, raw.country, &country_name),
            rgb: sources.text_rgb(sim, raw.owner),
            kills: raw.kills,
            losses: raw.losses,
            built: raw.built,
            score: raw.score,
        })
        .collect();
    crate::ui::score_shell::sort_rows(&mut rows);
    rows
}

fn score_title_key(mode: SessionMode) -> &'static str {
    if mode == SessionMode::Skirmish {
        "GUI:SkirmishScore"
    } else {
        "GUI:MultiplayerScore"
    }
}

fn build_score_screen_model(
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    options_profile: &RetailOptionsProfile,
    elapsed_seconds: i32,
    aborted: bool,
) -> crate::ui::score_shell::ScoreScreenModel {
    use crate::ui::score_shell::ScoreScreenModel;

    let Some(sim) = match_state.sim_runtime.runtime().map(|rt| &rt.simulation) else {
        return ScoreScreenModel::default();
    };

    let snapshot = if aborted {
        sim.live_score_snapshot()
    } else {
        let Some(snapshot) = sim.terminal_score_snapshot() else {
            log::error!("Natural match exit reached the score screen without a sim snapshot");
            return ScoreScreenModel::default();
        };
        snapshot.clone()
    };
    let raw_snapshot = &snapshot;
    let computer = process_assets.csf_text("TXT_COMPUTER");
    let rows = resolve_score_rows(
        sim,
        raw_snapshot,
        &crate::app::presentation::house_ui::HouseUiSources::from_state(
            frontend,
            match_state,
            &process_assets.csf,
            &computer,
        ),
        |country| {
            crate::app::presentation::house_ui::country_display_name(
                frontend,
                match_state,
                &process_assets.csf,
                sim,
                country,
            )
        },
    );

    let local_owner = crate::app::input::commands::preferred_local_owner_name(match_state)
        .as_deref()
        .and_then(|owner| sim.interner().get(owner));
    let local_house = local_owner.and_then(|owner| sim.houses().get(&owner));
    let side = local_house.map_or(0, |house| house.side_index());

    let defeated = aborted || local_house.is_some_and(|house| house.is_defeated());

    let observing = local_owner.is_some_and(|owner| sim.session().is_observer_house(owner));
    let theme = (!observing)
        .then(|| {
            process_assets.side_score_theme(
                side,
                crate::rules::ruleset::ScoreTheme::Multiplayer { defeated },
            )
        })
        .flatten()
        .map(str::to_owned);

    let country_music = (!observing && options_profile.custom_end_game_score)
        .then(|| {
            let house = local_house?;
            let kind = if defeated {
                crate::rules::end_game::EndGameKind::Defeat
            } else {
                crate::rules::end_game::EndGameKind::Victory
            };
            let country = sim.resolve(house.country()?);
            crate::app::state::active_rules(frontend, match_state)?
                .end_game_screens()
                .presentation(country, kind)?
                .score_music()
                .map(str::to_owned)
        })
        .flatten();

    ScoreScreenModel {
        title_key: score_title_key(match_state.session_mode()),
        game_number: frontend.finished_game_count,

        elapsed_seconds: elapsed_seconds as u32,
        side,

        theme: country_music.or(theme),
        rows,
    }
}

pub(crate) fn build_aborted_score_screen_model(
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    options_profile: &RetailOptionsProfile,
    elapsed_seconds: i32,
) -> crate::ui::score_shell::ScoreScreenModel {
    build_score_screen_model(
        frontend,
        match_state,
        process_assets,
        options_profile,
        elapsed_seconds,
        true,
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RuntimeAdvanceMode {
    WallClock { now_ms: u64 },
    ExactOneStep,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct ExactStepReceipt {
    pub tick_before: u64,
    pub tick_after: u64,
    pub binary_frame_before: u32,
    pub binary_frame_after: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ExactStepError {
    #[error(
        "exact tactical step requires an accepted match, installed campaign or committed saved world"
    )]
    MissingAdmittedWorld,
    #[error("exact tactical step requires the InGame screen")]
    ScreenNotInGame,
    #[error("exact tactical step requires a live simulation")]
    SimulationMissing,
    #[error("exact tactical step advanced {actual} ticks instead of exactly one")]
    TickDelta { actual: u64 },
    #[error("exact tactical step advanced gameplay frame by {actual} instead of exactly one")]
    FrameDelta { actual: u32 },
}

pub(crate) fn pump_audio_service(
    platform: &crate::app::PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &crate::app::persistence::PersistenceState,
    now_ms: u64,
) {

    if frontend.fullscreen_movie.is_some() {
        service_audio_outputs(&frontend.screen, match_state, audio, now_ms);
        return;
    }
    crate::app::presentation::building_anim::refresh_coordinate_sound_gains(
        platform,
        renderer,
        &frontend.screen,
        match_state,
        process_assets,
        &mut audio.sfx_player,
        persistence,
    );

    let paused = match_state.presentation_paused(&frontend.screen);
    let assets = crate::app::loading::pump::audio_service_asset_manager(
        process_assets,
        frontend.loading_session.as_ref(),
    );
    let mut main = crate::app::state::process_main_draws(&frontend.frontend_main_rng);
    audio.service_audio(
        now_ms,
        paused,
        assets,
        process_assets.audio_catalog(),
        &mut main,
    );
}

pub(crate) fn service_audio_outputs(
    screen: &GameScreen,
    match_state: &MatchState,
    audio: &mut AppAudioRuntime,
    now_ms: u64,
) {
    let paused = match_state.presentation_paused(screen);
    audio.service_audio_outputs(now_ms, paused);
}

pub(crate) fn main_tick_owns_audio_pump(
    screen: &GameScreen,
    match_state: &MatchState,
    simulation_allowed: bool,
) -> bool {
    audio_pump_follows_main_tick(
        match_state.session_mode(),
        *screen == GameScreen::InGame
            && simulation_allowed
            && match_state.startup.admits_ordinary_tick(),
        match_state.match_presentation.in_game_menu.is_open()
            || match_state.debug_pause
            || match_state.scenario_exit.is_some()
            || match_state.scenario_outcome.is_some()
            || crate::app::App::local_outcome_exit_ready(match_state),
    )
}

fn audio_pump_follows_main_tick(mode: SessionMode, match_admitted: bool, own_loop: bool) -> bool {
    mode.is_single_player() && match_admitted && !own_loop
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct WallClockServiceAdmission {
    simulation: bool,
    tactical_mutation: bool,
}

fn wall_clock_service_admission(
    paused: bool,
    modal_open: bool,
    mode: SessionMode,
) -> WallClockServiceAdmission {
    let tactical_mutation = !modal_open || mode.is_network();
    WallClockServiceAdmission {
        simulation: if modal_open {
            tactical_mutation
        } else {
            !paused
        },
        tactical_mutation,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RuntimePassInputs {
    pub(crate) exact_step: bool,

    pub(crate) window_active: bool,

    pub(crate) focus_frozen: bool,
    pub(crate) startup_admitted: bool,
    pub(crate) frame_stepping: bool,
    pub(crate) paused: bool,
    pub(crate) scenario_paused: bool,
    pub(crate) menu_open: bool,
    pub(crate) session_mode: SessionMode,

    pub(crate) pacer_timing_admits: bool,

    pub(crate) network_wait: bool,

    pub(crate) network_dialog_open: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RuntimePassDecision {
    pub(crate) run_sim: bool,
    pub(crate) tick_lane: TickLane,
    pub(crate) admitted_by_pacer: bool,
    pub(crate) tactical_mutation: bool,

    pub(crate) scroll_input: bool,

    pub(crate) camera_scroll: bool,

    pub(crate) frames_running: bool,

    pub(crate) sidebar_action: bool,
}

pub(crate) fn decide_runtime_pass(inputs: RuntimePassInputs) -> RuntimePassDecision {
    if inputs.exact_step && !inputs.network_wait {

        return RuntimePassDecision {
            run_sim: true,
            tick_lane: TickLane::Ordinary,
            admitted_by_pacer: false,
            tactical_mutation: true,
            scroll_input: true,
            camera_scroll: true,
            frames_running: true,
            sidebar_action: true,
        };
    }
    let service =
        wall_clock_service_admission(inputs.paused, inputs.menu_open, inputs.session_mode);
    let pacer_admitted = service.simulation && inputs.pacer_timing_admits;
    let scenario_blocks =
        super::scenario_pause::blocks_main_tick(inputs.session_mode, inputs.scenario_paused);
    let frame_gate =
        !inputs.focus_frozen && !scenario_blocks && inputs.startup_admitted && !inputs.network_wait;
    let run_sim = frame_gate && (inputs.frame_stepping || pacer_admitted);
    let tick_lane = if inputs.paused && inputs.session_mode.is_network() {
        TickLane::NetworkModal
    } else {
        TickLane::Ordinary
    };
    let input_gate = inputs.window_active
        && inputs.startup_admitted
        && service.tactical_mutation
        && !inputs.network_dialog_open;

    let input_between_frames =
        (inputs.paused && !inputs.menu_open) || inputs.session_mode.is_network();
    let scroll_input = input_gate && (run_sim || input_between_frames);
    RuntimePassDecision {
        run_sim,
        tick_lane,
        admitted_by_pacer: run_sim && !inputs.frame_stepping && pacer_admitted,
        tactical_mutation: service.tactical_mutation && !inputs.network_dialog_open,

        scroll_input,

        camera_scroll: input_gate && (!scenario_blocks || input_between_frames),
        frames_running: frame_gate && !inputs.paused,

        sidebar_action: !inputs.focus_frozen
            && inputs.startup_admitted
            && !inputs.menu_open
            && !inputs.network_dialog_open
            && !scenario_blocks,
    }
}

pub(crate) fn advance_in_game_runtime(
    state: &mut AppState,
    now_ms: u64,
    main_tick_pumps_audio: bool,
) -> bool {
    let startup_admitted = state.match_state.startup.admits_ordinary_tick();
    if !startup_admitted {
        log::error!("Accepted match tick blocked: matching Rust L0 receipt is absent");

        return false;
    }

    advance_in_game_runtime_mode(
        state,
        RuntimeAdvanceMode::WallClock { now_ms },
        startup_admitted,
        main_tick_pumps_audio,
    )
}

pub(crate) fn advance_in_game_runtime_exact_step(
    state: &mut AppState,
) -> Result<ExactStepReceipt, ExactStepError> {
    let admitted = state.match_state.startup.admits_exact_step();
    if !admitted {
        return Err(ExactStepError::MissingAdmittedWorld);
    }
    if state.frontend.screen != GameScreen::InGame {
        return Err(ExactStepError::ScreenNotInGame);
    }

    finish_threaded_frame(state);
    let (tick_before, binary_frame_before) = state
        .match_state
        .sim_runtime
        .runtime()
        .map(|rt| &rt.simulation)
        .map(|sim| (sim.session().tick(), sim.session().binary_frame()))
        .ok_or(ExactStepError::SimulationMissing)?;

    advance_in_game_runtime_mode(state, RuntimeAdvanceMode::ExactOneStep, admitted, false);
    let now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    state.platform.frame_pacer.reanchor(now_ms);

    let (tick_after, binary_frame_after) = state
        .match_state
        .sim_runtime
        .runtime()
        .map(|rt| &rt.simulation)
        .map(|sim| (sim.session().tick(), sim.session().binary_frame()))
        .ok_or(ExactStepError::SimulationMissing)?;
    let receipt = ExactStepReceipt {
        tick_before,
        tick_after,
        binary_frame_before,
        binary_frame_after,
    };
    validate_exact_step_receipt(receipt)?;
    Ok(receipt)
}

fn validate_exact_step_receipt(receipt: ExactStepReceipt) -> Result<(), ExactStepError> {
    let tick_delta = receipt.tick_after.saturating_sub(receipt.tick_before);
    if tick_delta != 1 {
        return Err(ExactStepError::TickDelta { actual: tick_delta });
    }
    let frame_delta = receipt
        .binary_frame_after
        .wrapping_sub(receipt.binary_frame_before);
    if frame_delta != 1 {
        return Err(ExactStepError::FrameDelta {
            actual: frame_delta,
        });
    }
    Ok(())
}

fn advance_in_game_runtime_mode(
    state: &mut AppState,
    mode: RuntimeAdvanceMode,
    startup_admitted: bool,
    main_tick_pumps_audio: bool,
) -> bool {
    if state.match_state.jol_match.is_some() {
        return advance_one_simulation_frame(state, TickLane::Ordinary, None, FrameResume::None, true);
    }
    let replaying = state.match_state.match_diagnostics.is_replay_playback();

    if super::network_failure::pending(&state.frontend.screen, &state.match_state) {
        super::network_failure::show(
            &state.platform,
            &mut state.frontend.shell_controller,
            &mut state.match_state,
        );
        return false;
    }
    if crate::app::App::house_outcome_wait_pending(&state.match_state.sim_runtime) {

        let completed = advance_one_simulation_frame(
            state,
            TickLane::Ordinary,
            None,
            FrameResume::OutcomeWait,
            false,
        );
        return completed;
    }
    crate::app::input::commands::reconcile_paid_super_weapon_cursor(&mut state.match_state);

    if !replaying {
        crate::app::input::build_repeat::top_up(
            &state.platform,
            &state.renderer,
            &state.diag,
            &state.frontend,
            &mut state.match_state,
            &state.process_assets,
            &mut state.audio.sfx_player,
            &state.persistence,
        );
    }
    let frame_stepping = matches!(mode, RuntimeAdvanceMode::WallClock { .. })
        && state.diag.debug_frame_step_requested;
    let resume_wait = state
        .match_state
        .sim_runtime
        .runtime()
        .is_some_and(|rt| rt.simulation.pending_network_wait());

    let mut paced_frame_start_ms = None;
    let pacer_timing_admits = match mode {
        RuntimeAdvanceMode::WallClock { now_ms }
            if let Some(tick_ms) = state.match_state.match_diagnostics.jol_playback_tick_ms() =>
        {
            state
                .platform
                .frame_pacer
                .until_fixed_frame(now_ms, tick_ms)
                .is_none_or(|left| left.is_zero())
        }
        RuntimeAdvanceMode::WallClock { now_ms } => {

            let (game_speed, network_fps) = local_pacing_inputs(&state.match_state);
            let pacer = &state.platform.frame_pacer;
            paced_frame_start_ms =
                Some(pacer.admitted_frame_start_ms(now_ms, game_speed, network_fps));
            pacer.should_admit(now_ms, game_speed, network_fps, false)
        }
        RuntimeAdvanceMode::ExactOneStep => false,
    };
    let wall_ms = match mode {
        RuntimeAdvanceMode::WallClock { now_ms } => now_ms,
        RuntimeAdvanceMode::ExactOneStep => crate::app::match_runtime::frame_pacer::wall_clock_ms(),
    };
    let frame_start_ms = paced_frame_start_ms.unwrap_or(wall_ms);
    let service_live = matches!(mode, RuntimeAdvanceMode::WallClock { .. })
        && !replaying
        && !state.match_state.match_presentation.in_game_menu.is_open()
        && !state.match_state.debug_pause
        && !crate::app::state::focus_freeze_active(&state.platform, &state.match_state);
    if service_live {
        super::scenario_pause::poll(
            &state.platform,
            &state.renderer,
            &state.diag,
            &state.frontend,
            &mut state.match_state,
            &state.process_assets,
            &mut state.audio,
            &state.persistence,
            wall_ms,
        );
    }
    let scenario_paused = state
        .match_state
        .sim_runtime
        .runtime()
        .is_some_and(|rt| rt.simulation.session().scenario_paused());
    if service_live
        && super::scenario_pause::blocks_main_tick(
            state.match_state.session_mode(),
            scenario_paused,
        )
        && pacer_timing_admits
    {

        if main_tick_pumps_audio {
            pump_audio_service(
                &state.platform,
                &state.renderer,
                &state.frontend,
                &state.match_state,
                &state.process_assets,
                &mut state.audio,
                &state.persistence,
                wall_ms,
            );
        }
        super::scenario_pause::apply_chrono_screen_step(state);
        state
            .platform
            .frame_pacer
            .record_admitted_frame(frame_start_ms);

        state
            .match_state
            .match_presentation
            .tactical_composite
            .note_main_tick();
    }
    let mut decision = decide_runtime_pass(RuntimePassInputs {
        exact_step: matches!(mode, RuntimeAdvanceMode::ExactOneStep),
        window_active: state.platform.window_active,
        focus_frozen: crate::app::state::focus_freeze_active(&state.platform, &state.match_state),
        startup_admitted,
        frame_stepping,
        paused: state.match_state.paused(),
        scenario_paused: scenario_paused && !replaying,
        menu_open: state.match_state.match_presentation.in_game_menu.is_open(),
        session_mode: state.match_state.session_mode(),
        pacer_timing_admits,
        network_wait: false,
        network_dialog_open: false,
    });
    if resume_wait {

        {
            decision.run_sim = true;
        }
        decision.tick_lane = TickLane::Ordinary;
        decision.admitted_by_pacer = matches!(mode, RuntimeAdvanceMode::WallClock { .. });
    }
    if replaying {
        let can_advance = state.match_state.match_diagnostics.playback_can_advance();
        decision.run_sim &= can_advance;
        decision.frames_running &= can_advance;
        decision.tactical_mutation = false;

        decision.scroll_input = state.platform.window_active
            && !crate::app::state::focus_freeze_active(&state.platform, &state.match_state);
        decision.camera_scroll = decision.scroll_input;
    }
    if frame_stepping {
        state.diag.debug_frame_step_requested = false;
        if let RuntimeAdvanceMode::WallClock { now_ms } = mode {
            state.platform.frame_pacer.reanchor(now_ms);
        }
    }

    let scroll_steps = match mode {
        RuntimeAdvanceMode::WallClock { .. } => crate::app::input::camera::take_scroll_steps(
            &mut state.match_state.input,
            decision.camera_scroll,
            decision.frames_running,
            decision.run_sim,
        ),
        RuntimeAdvanceMode::ExactOneStep if decision.scroll_input => {
            crate::app::input::camera::ScrollSteps::Whole
        }
        RuntimeAdvanceMode::ExactOneStep => crate::app::input::camera::ScrollSteps::None,
    };

    let mouse_scroll = crate::app::input::camera::sample_mouse_scroll(
        &state.platform,
        &state.renderer,
        &state.frontend,
        &mut state.match_state,
        &state.persistence,
        decision.scroll_input,
        scroll_steps,
    );
    if decision.run_sim {
        let tick_lane = decision.tick_lane;
        let resume = if resume_wait {
            FrameResume::NetworkWait
        } else {
            FrameResume::None
        };
        if decision.admitted_by_pacer && !resume_wait {

            state
                .platform
                .frame_pacer
                .record_admitted_frame(frame_start_ms);
        }

        let (game_speed, network_fps) = local_pacing_inputs(&state.match_state);
        let pacer = &state.platform.frame_pacer;
        let hashes_state = !replaying
            && state
                .match_state
                .sim_runtime
                .runtime()
                .is_some_and(|rt| rt.simulation.next_frame_hashes_state());
        let now = crate::util::time::Instant::now();

        let another_pass_follows = pacer.another_pass_follows(
            now,
            crate::app::match_runtime::frame_pacer::wall_clock_ms(),
            game_speed,
            network_fps,
        );
        let inline = frame_ticks_inline(
            frame_stepping || matches!(mode, RuntimeAdvanceMode::ExactOneStep),
            super::sim_host::sim_thread_always(),
            hashes_state,
            another_pass_follows,
            state.match_state.sim_runtime.lend_cost(),
            pacer.expected_frame_cost(),
        );
        let debug_frames =
            if !frame_stepping && !replaying && debug_speed_allowed(&state.match_state) {
                state.platform.frame_pacer.debug_speed().saturating_sub(1)
            } else {
                0
            };
        let mut frame_committed = advance_one_simulation_frame(
            state,
            tick_lane,
            mouse_scroll,
            resume,
            inline || debug_frames > 0,
        );

        for frame in 1..=debug_frames {

            if state.match_state.frame_stopped
                || state.match_state.scenario_outcome.is_some()
                || state.match_state.scenario_exit.is_some()
                || crate::app::App::local_outcome_exit_ready(&state.match_state)
                || crate::app::App::house_outcome_wait_pending(&state.match_state.sim_runtime)
            {
                break;
            }
            frame_committed |= advance_one_simulation_frame(
                state,
                tick_lane,
                None,
                FrameResume::None,
                inline || frame < debug_frames,
            );
        }

        if !state.match_state.sim_runtime.is_lent() {
            state
                .match_state
                .match_presentation
                .tactical_composite
                .note_main_tick();
        }
        if crate::app::App::house_outcome_wait_pending(&state.match_state.sim_runtime) {
            return false;
        }
        if super::network_failure::pending(&state.frontend.screen, &state.match_state) {
            super::network_failure::show(
                &state.platform,
                &mut state.frontend.shell_controller,
                &mut state.match_state,
            );
            return false;
        }

        if frame_committed || !state.match_state.sim_runtime.is_lent() {
            after_frame(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                &mut state.match_state,
                &state.process_assets,
                &mut state.audio,
                &state.persistence,
                frame_committed,
            );
        }
    } else if let Some(request) = mouse_scroll {
        crate::app::input::camera::commit_camera_scroll(
            &state.platform,
            &state.renderer,
            &state.frontend.screen,
            &mut state.match_state,
            &state.persistence,
            request,
        );
    }
    after_simulation_pass(
        &state.platform,
        &state.renderer,
        &state.diag,
        &state.frontend,
        &mut state.match_state,
        &state.process_assets,
        &mut state.audio,
        &state.persistence,
        decision,
        main_tick_pumps_audio,
        scroll_steps,
        replaying,
    )
}

fn after_frame(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    frame_committed: bool,
) {
    #[cfg(feature = "telemetry-dashboard")]
    if frame_committed && diag.telemetry_active() {
        match_state.telemetry_tick_rate.record(Instant::now());
    }
    if frame_committed {

        let recheck = match_state
            .match_presentation
            .sidebar_projection
            .model
            .cameo_recheck_pending();

        let flashing = match_state.sim_runtime.runtime().is_some_and(|runtime| {
            match_state
                .match_presentation
                .sidebar_projection
                .model
                .cameo_redraw_requested(runtime.simulation.session().binary_frame() as i32)
        });

        if recheck || flashing {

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
        } else {
            crate::app::presentation::sidebar_render::refresh_sidebar_cameo_draw_state(match_state);
        }
        #[cfg(feature = "phobos")]
        crate::app::presentation::sw_sidebar::refresh_draw_state(match_state);
    }
}

pub(crate) fn finish_threaded_frame(state: &mut AppState) {
    let Some(frame_committed) = finish_threaded_tick(state, None) else {
        return;
    };

    if crate::app::App::house_outcome_wait_pending(&state.match_state.sim_runtime)
        || super::network_failure::pending(&state.frontend.screen, &state.match_state)
    {
        return;
    }
    after_frame(
        &state.platform,
        &state.renderer,
        &state.diag,
        &state.frontend,
        &mut state.match_state,
        &state.process_assets,
        &mut state.audio,
        &state.persistence,
        frame_committed,
    );

    state
        .match_state
        .match_presentation
        .tactical_composite
        .note_main_tick();
    crate::app::presentation::building_anim::drain_sound_events(
        &state.platform,
        &state.renderer,
        &state.frontend.screen,
        &mut state.match_state,
        &state.process_assets,
        &mut state.audio.sfx_player,
        &state.persistence,
    );
    if main_tick_owns_audio_pump(&state.frontend.screen, &state.match_state, true) {
        pump_audio_service(
            &state.platform,
            &state.renderer,
            &state.frontend,
            &state.match_state,
            &state.process_assets,
            &mut state.audio,
            &state.persistence,
            super::frame_pacer::wall_clock_ms(),
        );
    }
}

pub(crate) fn service_beside_tick(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
) {
    if frontend.screen != GameScreen::InGame {
        return;
    }
    let replaying = match_state.match_diagnostics.is_replay_playback();
    let scenario_paused = match_state
        .sim_runtime
        .runtime()
        .is_some_and(|rt| rt.simulation.session().scenario_paused());
    let decision = decide_runtime_pass(RuntimePassInputs {
        exact_step: false,
        window_active: platform.window_active,
        focus_frozen: crate::app::state::focus_freeze_active(platform, match_state),
        startup_admitted: match_state.startup.admits_ordinary_tick(),
        frame_stepping: false,
        paused: match_state.paused(),
        scenario_paused: scenario_paused && !replaying,
        menu_open: match_state.match_presentation.in_game_menu.is_open(),
        session_mode: match_state.session_mode(),
        pacer_timing_admits: false,
        network_wait: false,
        network_dialog_open: false,
    });
    let scroll_steps = crate::app::input::camera::take_scroll_steps(
        &mut match_state.input,
        decision.camera_scroll,
        decision.frames_running,
        false,
    );
    if let Some(request) = crate::app::input::camera::sample_mouse_scroll(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
        decision.scroll_input,
        scroll_steps,
    ) {
        crate::app::input::camera::commit_camera_scroll(
            platform,
            renderer,
            &frontend.screen,
            match_state,
            persistence,
            request,
        );
    }

    let keyboard_steps = if platform.window_events_held {
        crate::app::input::camera::ScrollSteps::None
    } else {
        scroll_steps
    };
    after_simulation_pass(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        audio,
        persistence,
        decision,
        false,
        keyboard_steps,
        replaying,
    );
}

pub(crate) fn drain_radar_terrain_marks(match_state: &mut super::state::MatchState) {
    let Some(minimap) = match_state.match_presentation.minimap.as_mut() else {
        return;
    };
    if let Some(cells) = match_state.sim_runtime.take_radar_terrain_marks() {
        minimap.queue_radar_terrain_cells(cells);
    }
}

fn after_simulation_pass(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    decision: RuntimePassDecision,
    main_tick_pumps_audio: bool,
    scroll_steps: crate::app::input::camera::ScrollSteps,
    replaying: bool,
) -> bool {

    let wall_ms = crate::app::diagnostics::state::radar_presentation_ms(diag, match_state);
    match_state
        .match_presentation
        .detail
        .borrow_mut()
        .throttle_tail(wall_ms);

    refresh_cell_lighting(match_state);

    let sidebar_visits = crate::app::presentation::sidebar_gadgets::current_sidebar_action_visits(
        match_state,
        decision.sidebar_action,
    );
    crate::app::presentation::building_anim::update_power_bar_anim(
        platform,
        renderer,
        &frontend.screen,
        match_state,
        persistence,
        wall_ms,
        sidebar_visits,
    );
    crate::app::presentation::sidebar_render::advance_sidebar_credits(
        frontend,
        match_state,
        sidebar_visits,
    );
    crate::app::presentation::sidebar_gadgets::update_sidebar_gadget_state(
        frontend,
        match_state,
        sidebar_visits,
    );

    if match_state
        .match_presentation
        .sidebar_projection
        .view()
        .is_some()
        && !crate::app::input::campaign_input::is_locked(match_state)
    {
        crate::app::presentation::sidebar_render::republish_sidebar_projection(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
        );
        crate::app::input::chrome_input::refresh_pointer(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            persistence,
        );
    }

    let music_now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    crate::app::presentation::building_anim::drain_sound_events(
        platform,
        renderer,
        &frontend.screen,
        match_state,
        process_assets,
        &mut audio.sfx_player,
        persistence,
    );
    let in_game_music = persistence.options_profile.in_game_music;
    audio.main_tick_theme(in_game_music, music_now_ms);

    if decision.run_sim && main_tick_pumps_audio && !match_state.sim_runtime.is_lent() {
        pump_audio_service(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            music_now_ms,
        );
    }
    crate::app::input::camera::queue_keyboard_scroll(match_state, scroll_steps);
    if decision.tactical_mutation || replaying {
        crate::app::input::camera::animate_zoom(
            platform,
            renderer,
            &frontend.screen,
            match_state,
            persistence,
        );
    }
    if decision.tactical_mutation {
        update_building_placement_preview(
            platform,
            renderer,
            frontend,
            match_state,
            persistence,
            FoundationCentre::Tactical,
        );
    }
    decision.run_sim
}

fn frame_ticks_inline(
    must_tick_inline: bool,
    always_lend: bool,
    hashes_state: bool,
    another_pass_follows: bool,
    lend_cost: Option<std::time::Duration>,
    expected_cost: std::time::Duration,
) -> bool {
    let lending_is_cheaper = lend_cost.is_some_and(|lent| expected_cost > lent);
    let worth_lending = always_lend || hashes_state || lend_cost.is_none() || lending_is_cheaper;
    must_tick_inline
        || !worth_lending
        || (another_pass_follows && !(lending_is_cheaper || hashes_state))
}

const OFFLINE_REPLAY_HASH_INTERVAL: std::num::NonZeroU64 = std::num::NonZeroU64::new(300).unwrap();

fn play_hash_interval(network: bool) -> std::num::NonZeroU64 {
    if network {
        crate::sim::replay::PLAY_HASH_INTERVAL
    } else {
        OFFLINE_REPLAY_HASH_INTERVAL
    }
}

pub(crate) fn local_pacing_inputs(match_state: &MatchState) -> (u8, Option<u16>) {
    let game_speed = match_state
        .sim_runtime
        .runtime()
        .map(|rt| &rt.simulation)
        .map_or_else(
            || {
                crate::sim::game_options::clamp_game_speed(
                    match_state.match_presentation.in_game_options.game_speed as i32,
                )
            },
            |sim| {
                crate::sim::game_options::clamp_game_speed(sim.session().game_options().game_speed)
            },
        );
    (game_speed, super::network_match::frame_budget(match_state))
}


pub(crate) fn debug_speed_allowed(match_state: &MatchState) -> bool {
    match_state.session_mode() == super::session::SessionMode::Skirmish
}

fn should_record_replay_tick(tick_result: &crate::sim::world::TickResult) -> bool {

    tick_result.frame_committed || tick_result.state_hash.is_some()
}

fn record_replay_frame(log: Option<&mut ReplayLog>, output: &mut SimFrameOutput) {
    if let Some(log) = log
        && should_record_replay_tick(&output.tick)
    {
        log.record_tick(
            output.tick.tick,
            output.take_admitted_commands(),
            output.tick.state_hash,
        );
    }
}

pub(crate) fn resume_after_network_failure(state: &mut AppState) -> bool {
    advance_one_simulation_frame(
        state,
        TickLane::Ordinary,
        None,
        FrameResume::ChecksumModal,
        false,
    )
}

pub(crate) fn leave_network_wait(state: &mut AppState) -> bool {
    advance_one_simulation_frame(
        state,
        TickLane::Ordinary,
        None,
        FrameResume::NetworkLeave,
        false,
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FrameResume {
    None,
    ChecksumModal,
    NetworkWait,
    NetworkLeave,
    OutcomeWait,

    QueueHandoff,
}

impl FrameResume {

    fn run(
        self,
        rt: &mut crate::sim::runtime::SimRuntime,
        due_commands: Vec<crate::sim::command::CommandEnvelope>,
        tick_lane: TickLane,
        effects: &mut FrameEffects<'_>,
    ) -> Result<SimFrameOutput, crate::sim::world::FrameAdvanceError> {
        match self {
            Self::ChecksumModal => rt.resume_after_network_failure(effects),
            Self::NetworkWait | Self::QueueHandoff => rt.resume_network_wait(effects),
            Self::NetworkLeave => rt.leave_network_wait(effects),
            Self::OutcomeWait => rt.resume_outcome_wait(effects),
            Self::None => rt.advance_frame_owned(due_commands, SIM_TICK_MS, tick_lane, effects),
        }
    }
}

fn house_rgb(
    runtime: Option<&crate::sim::runtime::SimRuntime>,
    colors: &crate::map::houses::HouseColorMap,
    owner: crate::sim::intern::InternedId,
) -> [u8; 3] {
    let Some(runtime) = runtime else {
        return [0; 3];
    };
    let name = runtime.simulation.interner().resolve(owner);
    let index = colors
        .get(name)
        .copied()
        .unwrap_or(crate::rules::house_colors::NO_REMAP);
    crate::render::palette_light::house_color_rgb(&runtime.resources.rules.house_color_ramps, index)
}

fn house_laser_rgb(
    runtime: Option<&crate::sim::runtime::SimRuntime>,
    colors: &crate::map::houses::HouseColorMap,
    owner: crate::sim::intern::InternedId,
) -> [u8; 3] {
    let Some(runtime) = runtime else {
        return [0; 3];
    };
    let name = runtime.simulation.interner().resolve(owner);

    if !runtime.simulation.session().uses_campaign_world()
        && (name.eq_ignore_ascii_case("Neutral") || name.eq_ignore_ascii_case("Special"))
    {
        return [0xFF; 3];
    }
    let index = colors.get(name).copied().or_else(|| {
        colors
            .iter()
            .find(|(candidate, _)| candidate.eq_ignore_ascii_case(name))
            .map(|(_, &color)| color)
    });
    index.map_or([0; 3], |index| {
        crate::render::palette_light::house_laser_rgb(
            &runtime.resources.rules.house_color_ramps,
            index,
        )
    })
}

fn advance_one_simulation_frame(
    state: &mut AppState,
    tick_lane: TickLane,
    mouse_scroll: Option<(f32, f32)>,
    resume: FrameResume,

    inline: bool,
) -> bool {

    let threaded_finished = finish_threaded_tick(state, mouse_scroll);
    let mouse_scroll = if threaded_finished.is_some() {
        None
    } else {
        mouse_scroll
    };
    if threaded_finished.is_some()
        && (crate::app::App::house_outcome_wait_pending(&state.match_state.sim_runtime)
            || super::network_failure::pending(&state.frontend.screen, &state.match_state)
            || state.match_state.frame_stopped
            || pending_network_wait(&state.match_state.sim_runtime))
    {

        return threaded_finished.unwrap_or(false);
    }
    let jol_frame = if state.match_state.jol_match.is_some() {
        match poll_native_jol_frame(state) {
            Ok(Some(frame)) => Some(frame),
            Ok(None) => return threaded_finished.unwrap_or(false),
            Err(error) => {
                stop_native_jol_match(state, &error);
                return false;
            }
        }
    } else {
        None
    };
    let replaying = state.match_state.match_diagnostics.is_replay_playback();
    let resuming = resume != FrameResume::None;


    let defer_verdict_to_clip = crate::app::commander_feedback::withholds_verdict_line(
        &state.frontend,
        &mut state.match_state,
        &state.persistence.options_profile,
    );

    let runtime_active = state.match_state.sim_runtime.is_installed();
    if !runtime_active {
        return threaded_finished.unwrap_or(false);
    }

    if !resuming {
        crate::app::presentation::building_anim::drain_pending_sound_events(
            &state.platform,
            &state.renderer,
            &state.frontend.screen,
            &mut state.match_state,
            &state.process_assets,
            &mut state.audio.sfx_player,
            &state.persistence,
        );
    }

    prepare_replay_recording(&mut state.match_state, &state.process_assets);

    let unit_voice_owners = state
        .audio
        .sfx_player
        .as_ref()
        .map(|sfx| sfx.pending_unit_voice_owners())
        .unwrap_or_default();

    let local_owner_for_fog = preferred_local_owner_name(&state.match_state);

    let local_owner_name =
        crate::app::input::commands::preferred_local_owner_name(&state.match_state);
    let sound_listener = crate::app::presentation::building_anim::sound_listener(
        &state.platform,
        &state.renderer,
        &state.frontend.screen,
        &state.match_state,
        &state.persistence,
    );
    let session_mode = state.match_state.session_mode();
    let other_local_pause = state.match_state.local_paused();
    let rules_owner = state.process_assets.native_rules();
    let initial_save = if !resuming && tick_lane == TickLane::Ordinary {
        crate::app::persistence::commands::prepare_initial_campaign_save(
            &state.platform,
            &state.renderer,
            &state.frontend.screen,
            &state.match_state,
            &state.persistence,
            &state.audio,
            &state.diag,
            rules_owner,
        )
    } else {
        None
    };

    let detailed_eva_text = state.persistence.options_profile.detailed_eva_text;
    let prefix_eva_text = Vec::new();
    let fps_panel_shown = state.renderer.performance_overlay.is_visible();
    let observing_commands = state.match_state.match_diagnostics.observes_commands();


    let queue_handoff = false;

    let deferred = (jol_frame.is_none() && (queue_handoff
        || super::deferred_effects::DeferredClientEffects::applies(
            &state.match_state,
            replaying,
            observing_commands,
            initial_save.is_some(),
        )))
    .then(|| {
        super::deferred_effects::DeferredClientEffects::take(
            state.match_state.input.planning.active(),
            state.audio.sfx_player.as_mut(),
            &state.process_assets,
            &state.match_state.scenario_outcome,
            defer_verdict_to_clip,
            queue_handoff,
        )
    });

    let threaded = deferred.is_some()
        && !inline
        && resume == FrameResume::None
        && tick_lane == TickLane::Ordinary
        && state.match_state.sim_runtime.thread_enabled();
    if threaded {

        drain_radar_terrain_marks(&mut state.match_state);
    }
    let hash_interval = play_hash_interval(false);
    let slow = crate::app::cncnet::SpawnSlowPc::of(&state.frontend);

    let inline_cost = crate::app::spawn_frame_cost::begin(&state.frontend.external_progress);

    let parts = if threaded {
        state.match_state.sim_runtime.lend_parts()
    } else {
        state.match_state.sim_runtime.tick_parts()
    };
    let Some((rt, frame_checksums)) = parts else {
        return threaded_finished.unwrap_or(false);
    };
    let sim = &mut rt.simulation;
    let native_frame = sim.session().binary_frame();
    if !resuming {
        sim.prepare_unit_voice_visits(unit_voice_owners);
    }

    sim.hash_state_every(if replaying {
        std::num::NonZeroU64::MIN
    } else {
        hash_interval
    });

    sim.set_frame_profiling(
        cfg!(feature = "telemetry-dashboard") || cfg!(feature = "perf") || fps_panel_shown,
    );

    let due_commands = if !threaded && !replaying && !resuming && tick_lane == TickLane::Ordinary {
        sim.take_due_commands()
    } else {
        Vec::new()
    };

    if !threaded {
        crate::app::cncnet::SpawnSlowPc::spend(slow.unreported);
    }
    let advance_started = crate::util::time::Instant::now();
    if !threaded {
        crate::app::cncnet::SpawnSlowPc::spend(slow.tick);
    }
    let production_visits = state
        .match_state
        .match_presentation
        .sidebar_projection
        .model
        .production_factory_visits(&rt.simulation);
    let mut finish = FrameFinish {
        native_frame,
        local_owner_for_fog,
        local_owner_name,
        defer_verdict_to_clip,
        detailed_eva_text,
        prefix_eva_text,
        deferred,
    };
    if threaded {
        let job = move |rt: &mut crate::sim::runtime::SimRuntime| -> super::sim_host::SimJobResult {
            crate::app::cncnet::SpawnSlowPc::spend(slow.unreported);
            let started = crate::util::time::Instant::now();
            crate::app::cncnet::SpawnSlowPc::spend(slow.tick);
            let logic_started_ms = super::frame_pacer::wall_clock_ms();
            let deferred = finish
                .deferred
                .as_mut()
                .expect("a threaded tick defers its client effects");
            let due_commands = rt.simulation.take_due_commands();
            let output = run_deferred_tick(
                rt,
                deferred,
                &production_visits,
                due_commands,
                tick_lane,
                FrameResume::None,
            );
            Box::new(ThreadedTick {
                finish,
                output,
                tick_cost: started.elapsed(),
                logic_ms: (logic_started_ms, super::frame_pacer::wall_clock_ms()),
            })
        };

        update_building_placement_preview(
            &state.platform,
            &state.renderer,
            &state.frontend,
            &mut state.match_state,
            &state.persistence,
            FoundationCentre::Tactical,
        );
        crate::app::input::cursor::answer_kept_questions(
            &state.platform,
            &state.renderer,
            &state.frontend,
            &state.match_state,
            &state.process_assets,
            &state.persistence,
        );
        state
            .match_state
            .match_presentation
            .electric_bolts
            .capture_owner_sources(&state.match_state.sim_runtime);
        state.match_state.sim_runtime.lend(Box::new(job));
        if let Some(request) = mouse_scroll {
            crate::app::input::camera::commit_camera_scroll(
                &state.platform,
                &state.renderer,
                &state.frontend.screen,
                &mut state.match_state,
                &state.persistence,
                request,
            );
        }
        return threaded_finished.unwrap_or(false);
    }

    let mut output = if let Some(deferred) = &mut finish.deferred {
        match run_deferred_tick(
            rt,
            deferred,
            &production_visits,
            due_commands,
            tick_lane,
            resume,
        ) {
            Ok(output) => output,
            Err(error) => {
                stop_failed_frame(&mut state.match_state.frame_stopped, false, &error);
                return threaded_finished.unwrap_or(false);
            }
        }
    } else {
        let (replay_playback, observations) = state
            .match_state
            .match_diagnostics
            .playback_and_observations_mut();
        let mut observations = observations;
        let observing_commands = observations.is_some();
        let mut command_applied = |sim: &crate::sim::world::Simulation,
                                   record: &crate::sim::command::CommandRecord,
                                   applied: bool| {
            if let Some(log) = observations.as_deref_mut() {
                log.record(sim, record, applied);
            }
        };
        let active_tab = crate::app::persistence::commands::saved_active_tab(
            state.match_state.match_presentation.active_sidebar_tab,
        );
        let mut prepared = initial_save;
        let persistence = &mut state.persistence;
        let mut campaign_save =
            |sim: &crate::sim::world::Simulation,
             sidebar: &mut crate::app::sidebar_projection::SidebarModel,
             elapsed_clock: &mut super::frame_pacer::ScenarioElapsedClock| {
                if let Some(Ok(prepared)) = prepared.as_mut() {

                    if let Some(owner) = sim.session().current_house() {
                        sidebar.reconcile_factory_links(sim, owner);
                    }
                    let order = sidebar
                        .saved_order()
                        .map(|order| order.with_active_tab(active_tab));
                    prepared.refresh_sidebar_order(order);
                }
                crate::app::persistence::commands::initial_campaign_save(
                    prepared.take(),
                    sim,
                    persistence,
                    elapsed_clock,
                );
            };
        let playback = match (
            state.audio.sfx_player.as_mut(),
            state.process_assets.manager(),
            state.process_assets.audio_catalog(),
        ) {
            (Some(sfx), Some(assets), Some(catalog)) => Some((
                sfx,
                crate::app::presentation::building_anim::SoundPlaybackInputs {
                    assets,
                    catalog,
                    listener: sound_listener,
                },
            )),
            _ => None,
        };
        let minimap = &mut state.match_state.match_presentation.minimap;
        let mut admit_radar = |request, tick, rules: &crate::rules::ruleset::RuleSet| {
            minimap
                .as_mut()
                .is_some_and(|minimap| minimap.admit_radar_event(request, tick, Some(rules)))
        };
        let has_radar = &mut state.match_state.match_presentation.has_radar;
        let radar_anim = &mut state.match_state.match_presentation.radar_anim;
        let mut set_tactical_radar =
            |available: bool,
             sfx: Option<&mut crate::audio::sfx::SfxPlayer>,
             rules: &crate::rules::ruleset::RuleSet| {
                crate::app::presentation::building_anim::set_tactical_radar(
                    has_radar,
                    radar_anim.as_mut(),
                    sfx,
                    rules,
                    available,
                )
            };

        let flying_credits = &state.match_state.match_presentation.flying_credits;
        let mut queue_bounty =
            |sim: crate::sim::world::ClientWorld<'_>,
             rules: &crate::rules::ruleset::RuleSet,
             text: crate::sim::bounty::BountyText| {
                flying_credits.borrow_mut().admit(sim, rules, text);
            };
        let mut boundary = super::frame_effects::FrameClientBoundary::new(
            playback,
            finish.local_owner_name.as_deref(),
            &mut state.match_state.match_audio.sound_events,
            &mut admit_radar,
        )
        .with_tactical_radar(&mut set_tactical_radar)
        .with_planning(
            &mut state.match_state.input.planning,
            &mut state.match_state.input.selection_state,
        )
        .with_frame_checksums(frame_checksums)
        .with_scenario_pause(
            &mut state.match_state.match_presentation.scenario_pause,
            &mut state.match_state.scenario_elapsed_clock,
            session_mode,
            other_local_pause,
        )
        .with_sidebar(
            &mut state
                .match_state
                .match_presentation
                .sidebar_projection
                .model,
            Some(&mut campaign_save),
        )
        .with_replay_playback(replaying)
        .with_deferred_verdict(defer_verdict_to_clip)
        .with_eva_text(detailed_eva_text.then_some(&mut finish.prefix_eva_text))
        .with_quiet_sounds(&mut state.match_state.match_audio.quiet);
        if jol_frame.is_none() {
            boundary = boundary.with_outcome_wait(&mut state.match_state.scenario_outcome);
        }
        let effects = FrameEffects::for_client(&mut boundary)
            .with_production_strip(&production_visits)
            .with_bounty_text(&mut queue_bounty);
        let mut effects = if observing_commands {
            effects.with_command_applied(&mut command_applied)
        } else {
            effects
        };
        let jol_output = jol_frame.map(|frame| {
            state.match_state.jol_match.as_mut().expect("JOL frame belongs to the bound game")
                .advance(rt, frame, &due_commands, &mut effects)
        });
        if let Some(output) = jol_output {
            match output {
                Ok(output) => output,
                Err(error) => {
                    stop_native_jol_match(state, &error);
                    return false;
                }
            }
        } else if let Some(playback) = replay_playback {
            match playback.advance(rt, &mut effects) {
                Ok(Some(output)) => output,
                Ok(None) => return false,
                Err(error) => {
                    let message = format!("Replay failed: {error:#}");
                    log::error!("{message}");
                    state.frontend.external_launch_error = Some(message);
                    return false;
                }
            }
        } else {
            let network = rt.simulation.session().game_mode().is_network();
            match resume.run(rt, due_commands, tick_lane, &mut effects) {
                Ok(advanced) => advanced,
                Err(error) => {
                    stop_failed_frame(&mut state.match_state.frame_stopped, network, &error);
                    return false;
                }
            }
        }
    };

    let tick_cost = (resume != FrameResume::QueueHandoff).then(|| advance_started.elapsed());
    crate::app::spawn_frame_cost::end_inline_tick(
        &mut state.frontend.external_progress,
        inline_cost,
    );
    if let Some(tick_cost) = tick_cost {
        state
            .platform
            .frame_pacer
            .record_frame_cost(tick_cost, false);
        crate::app::spawn_frame_cost::tick(&mut state.frontend.external_progress, tick_cost, false);
    }
    record_replay_frame(
        state.match_state.match_diagnostics.replay_log.as_mut(),
        &mut output,
    );
    let committed = finish_simulation_frame(state, finish, output, tick_cost, mouse_scroll);
    threaded_finished.unwrap_or(false) | committed
}

fn poll_native_jol_frame(state: &mut AppState) -> anyhow::Result<Option<jimao_jol_protocol::Frame>> {
    use anyhow::Context as _;
    use jimao_jol_protocol::EndReason;
    let active = &mut state.match_state;
    let Some(game) = active.jol_match.as_mut() else { return Ok(None); };
    let source = active.loaded_map_source.as_ref().context("JOL map source is missing")?;
    let Some((runtime, _)) = active.sim_runtime.tick_parts() else { return Ok(None); };
    let frame = game.poll_frame(runtime, source, crate::util::time::Instant::now())?;
    if let Some(reason) = game.end_reason() {
        let key = match reason {
            EndReason::Complete => {
                let local = runtime.simulation.session().current_house();
                if local
                    .and_then(|owner| runtime.simulation.ready_outcome_for_owner(owner))
                    .is_some()
                {
                    return Ok(None);
                }
                let outcome = local
                    .and_then(|owner| runtime.simulation.houses().get(&owner))
                    .and_then(|house| house.outcome());
                match outcome.map(|outcome| outcome.kind) {
                    Some(crate::sim::house_state::HouseOutcomeKind::Victory) => "JIM:YouAreVictorious",
                    Some(crate::sim::house_state::HouseOutcomeKind::Defeat) => "JIM:YouHaveLost",
                    None => "JIM:JolEndComplete",
                }
            }
            EndReason::Left => "JIM:JolEndLeft",
            EndReason::Timeout => "JIM:JolEndTimeout",
            EndReason::Disconnected => "JIM:JolEndDisconnected",
            EndReason::Desynchronized => "JIM:JolEndDesynchronized",
            EndReason::HostClosed => "JIM:JolEndHostClosed",
            EndReason::StartAborted => {
                let reason = game.take_start_failure().unwrap_or(jimao_jol_protocol::StartFailure::Unavailable);
                crate::app::jol_game::abort_start(state, reason, false);
                return Ok(None);
            }
        };
        show_jol_end(state, crate::i18n::tr(key));
        return Ok(None);
    }
    Ok(frame)
}

fn stop_native_jol_match(state: &mut AppState, error: &anyhow::Error) {
    log::error!("JOL match closed: {error:#}");
    if state.match_state.jol_match.as_ref().is_some_and(|game| !game.has_started()) {
        crate::app::jol_game::abort_start(state, jimao_jol_protocol::StartFailure::Unavailable, true);
        return;
    }
    show_jol_end(state, crate::i18n::tr("JIM:JolEndDisconnected"));
}

fn show_jol_end(state: &mut AppState, text: String) {
    crate::app::App::return_to_main_menu(state);
    crate::app::App::open_shell_notice(
        &state.platform.window,
        &state.renderer,
        &mut state.frontend,
        &state.process_assets,
        &state.persistence.options_profile,
        text,
    );
}

struct FrameFinish {
    native_frame: u32,
    local_owner_for_fog: Option<String>,
    local_owner_name: Option<String>,
    defer_verdict_to_clip: bool,
    detailed_eva_text: bool,

    prefix_eva_text: Vec<crate::app::input::messages::HudMessage>,
    deferred: Option<super::deferred_effects::DeferredClientEffects>,
}

struct ThreadedTick {
    finish: FrameFinish,
    output: Result<SimFrameOutput, crate::sim::world::FrameAdvanceError>,
    tick_cost: crate::util::time::Duration,

    logic_ms: (u64, u64),
}

fn take_threaded_tick(
    host: &mut super::sim_host::SimHost,
    replay_log: Option<&mut ReplayLog>,
) -> Option<ThreadedTick> {
    let result = host.take_job_result()?;
    let mut tick = *result
        .downcast::<ThreadedTick>()
        .expect("the simulation thread runs only frame ticks");
    if let Ok(output) = &mut tick.output {
        record_replay_frame(replay_log, output);
    }
    Some(tick)
}

fn stop_failed_frame(frame_stopped: &mut bool, network: bool, error: &dyn std::fmt::Display) {
    if network {
        log::error!("Network match stopped by an error, not a desync: {error}");
    } else {
        log::error!("Match stopped by a simulation error: {error}");
    }
    *frame_stopped = true;
}

fn finish_threaded_tick(state: &mut AppState, mouse_scroll: Option<(f32, f32)>) -> Option<bool> {
    let active = &mut state.match_state;
    let tick = take_threaded_tick(
        &mut active.sim_runtime,
        active.match_diagnostics.replay_log.as_mut(),
    )?;
    Some(finish_threaded_output(state, tick, mouse_scroll))
}

fn finish_threaded_output(
    state: &mut AppState,
    tick: ThreadedTick,
    mouse_scroll: Option<(f32, f32)>,
) -> bool {
    let ThreadedTick {
        finish,
        output,
        tick_cost,
        logic_ms: _logic_ms,
    } = tick;
    let network = finish
        .deferred
        .as_ref()
        .is_some_and(|deferred| deferred.hands_off_queue());
    let output = match output {
        Ok(output) => output,
        Err(error) => {
            stop_failed_frame(&mut state.match_state.frame_stopped, network, &error);
            return false;
        }
    };

    state
        .platform
        .frame_pacer
        .record_frame_cost(tick_cost, true);
    crate::app::spawn_frame_cost::tick(&mut state.frontend.external_progress, tick_cost, true);
    let committed = finish_simulation_frame(state, finish, output, Some(tick_cost), mouse_scroll);

    drain_radar_terrain_marks(&mut state.match_state);

    if !pending_network_wait(&state.match_state.sim_runtime) {
        return committed;
    }
    advance_one_simulation_frame(
        state,
        TickLane::Ordinary,
        None,
        FrameResume::QueueHandoff,
        true,
    ) | committed
}

fn pending_network_wait(sim_runtime: &SimHost) -> bool {
    sim_runtime
        .runtime()
        .is_some_and(|rt| rt.simulation.pending_network_wait())
}

fn run_deferred_tick(
    rt: &mut crate::sim::runtime::SimRuntime,
    deferred: &mut super::deferred_effects::DeferredClientEffects,
    production_visits: &[production::ProductionFactoryVisit],
    due_commands: Vec<crate::sim::command::CommandEnvelope>,
    tick_lane: TickLane,
    resume: FrameResume,
) -> Result<SimFrameOutput, crate::sim::world::FrameAdvanceError> {

    let mut effects = FrameEffects::for_client(deferred).with_production_strip(production_visits);
    resume.run(rt, due_commands, tick_lane, &mut effects)
}

fn frame_hud_messages(
    output: &SimFrameOutput,
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    local_owner: Option<&str>,
) -> Vec<crate::app::input::messages::HudMessage> {
    let events = &output.sound_events;
    let mut messages = super::sound_dispatch::hud_messages(events, sim.interner(), local_owner);
    if rules.ares_form() {
        messages.extend(super::sound_dispatch::ares_superweapon_messages(
            events,
            sim,
            rules,
            local_owner,
        ));
    }

    messages.extend(super::sound_dispatch::ares_tech_capture_messages(
        events,
        sim,
        local_owner,
    ));
    messages
}

fn finish_simulation_frame(
    state: &mut AppState,
    finish: FrameFinish,
    mut output: SimFrameOutput,
    tick_cost: Option<crate::util::time::Duration>,
    mouse_scroll: Option<(f32, f32)>,
) -> bool {
    let FrameFinish {
        native_frame,
        local_owner_for_fog,
        local_owner_name,
        defer_verdict_to_clip,
        detailed_eva_text,
        mut prefix_eva_text,
        deferred,
    } = finish;
    let mut frame_committed = false;
    let mut drained_lifecycle_outputs: Vec<LifecycleOutput> = Vec::new();
    let mut drained_combat_lights = Vec::new();
    let mut frame_overlay_updates = Vec::new();
    let mut frame_overlay_removals: Vec<(u16, u16)> = Vec::new();
    let mut trigger_effects: Vec<TriggerEffect> = Vec::new();
    let mut camera_logic_frame: Option<u32> = None;
    let mut hud_messages = Vec::new();

    let mut census_tick: Option<u64> = None;

    #[cfg(feature = "telemetry-dashboard")]
    let telemetry_budget_ms =
        super::network_match::game_frame_ms(&state.platform, &state.match_state);
    {
        if let Some((rt, _)) = state.match_state.sim_runtime.tick_parts() {
            state
                .match_state
                .match_presentation
                .screen_shake
                .apply_updates(&output.screen_shake_updates);
            hud_messages = frame_hud_messages(
                &output,
                &rt.simulation,
                &rt.resources.rules,
                local_owner_name.as_deref(),
            );
            if output.outcome_waiting {

                hud_messages.extend(prefix_eva_text.drain(..));
                if let Some(deferred) = deferred {

                    let sim = &rt.simulation;
                    let rules = &rt.resources.rules;
                    let radar_frame = sim.session().tick();
                    let minimap = &mut state.match_state.match_presentation.minimap;
                    let mut admit_radar = |request: crate::sim::radar::RadarEventRequest| {
                        minimap.as_mut().is_some_and(|minimap| {
                            minimap.admit_radar_event(request, radar_frame, Some(rules))
                        })
                    };
                    let delivered = output.sound_events_delivered;
                    let quiet = &mut state.match_state.match_audio.quiet;
                    super::sound_dispatch::dispatch_sim_sound_events(
                        std::mem::take(&mut output.sound_events)
                            .into_iter()
                            .skip(delivered)
                            .filter(|event| {
                                !(defer_verdict_to_clip
                                    && matches!(
                                        event,
                                        crate::sim::world::SimSoundEvent::MatchOutcome { .. }
                                    ))
                                    && quiet.admit(event, radar_frame)
                            }),
                        sim.client_world(),
                        rules,
                        local_owner_name.as_deref(),
                        &mut admit_radar,
                        &mut state.match_state.match_audio.sound_events,
                        detailed_eva_text.then_some(&mut hud_messages),
                    );

                    deferred.apply(&mut state.match_state, &mut state.audio.sfx_player);
                }
                for message in hud_messages {
                    crate::app::input::messages::post_hud_message(
                        &state.platform,
                        &state.renderer,
                        &state.diag,
                        &state.frontend,
                        &mut state.match_state,
                        &state.process_assets,
                        &mut state.audio.sfx_player,
                        &state.persistence,
                        message,
                    );
                }
                return false;
            }

            if let Some(tick_cost) = tick_cost {
                #[cfg(any(test, feature = "telemetry-dashboard"))]
                let tick_ms = tick_cost.as_secs_f32() * 1000.0;

                #[cfg(feature = "perf")]
                {
                    use crate::app::diagnostics::perf_recorder::PerfTickSnapshot;
                    let sim = rt.simulation.frame_profile().last_frame();
                    let path = rt.simulation.path_batch_stats();
                    state.diag.perf_last_tick = Some(PerfTickSnapshot {
                        tick: rt.simulation.session().tick(),
                        binary_frame: rt.simulation.session().binary_frame(),
                        objects: rt.simulation.entities().len(),
                        houses: rt.simulation.houses().len(),
                        sim,
                        path,
                    });
                }

                #[cfg(feature = "telemetry-dashboard")]
                {
                    let tick = rt.simulation.session().tick();
                    let entities = rt.simulation.entities().len();
                    let houses = rt.simulation.houses().len();
                    let batch = rt.simulation.path_batch_stats();
                    state.match_state.telemetry_timing.push(tick_ms);
                    state
                        .match_state
                        .telemetry_history
                        .record_tick(tick, tick_ms, entities, houses, batch);

                    if crate::app::match_runtime::telemetry::ReportHistory::due(tick) {
                        let mut timing = state
                            .match_state
                            .telemetry_timing
                            .summarize(telemetry_budget_ms);
                        timing.fps = state.diag.frame_timer.fps();
                        timing.tick_hz = state
                            .match_state
                            .telemetry_tick_rate
                            .rate(crate::util::time::Instant::now());
                        let mut point = rt.simulation.report_point();
                        point.timing = Some(timing);
                        point.render = state.diag.render_timing.report();
                        if let Some(report) = point.render {
                            state.diag.render_report_cache = Some(report);
                        }
                        state.match_state.report_history.push(point);
                        rt.simulation.reset_frame_profile();
                        state.diag.render_timing = Default::default();
                    }
                }
            }
            let SimFrameOutput {
                tick: tick_result,
                trigger_effects: frame_trigger_effects,
                lifecycle_outputs: frame_lifecycle_outputs,
                overlay_updates,
                overlay_removals,
                sound_events: frame_sound_events,
                sound_events_delivered,
                combat_lights,
                lighting_events,
                multiplayer_checksum,
                ..
            } = output;

            let _ = multiplayer_checksum;
            camera_logic_frame = frame_lifecycle_outputs
                .iter()
                .any(|output| matches!(output, LifecycleOutput::LogicVisit))
                .then_some(native_frame);
            let resources = &rt.resources;
            if let Some(terrain) = resources.terrain_template.as_ref() {
                state
                    .match_state
                    .match_presentation
                    .lighting
                    .apply_events(terrain, &lighting_events);
            }
            let sim = &mut rt.simulation;

            state
                .match_state
                .match_presentation
                .atlas_check
                .note(sim.take_looks());
            trigger_effects = frame_trigger_effects;
            frame_overlay_updates = overlay_updates;
            frame_overlay_removals = overlay_removals;
            frame_committed = tick_result.frame_committed;
            if tick_result.frame_committed {
                drained_combat_lights =
                    crate::app::presentation::combat_lights::materialize_combat_lights(
                        combat_lights,
                        Some(&resources.rules),
                        sim.interner(),
                        state
                            .match_state
                            .match_presentation
                            .in_game_options
                            .detail_level,
                        &mut state.match_state.match_presentation.detail.borrow_mut(),
                    );
            }

            if tick_result.frame_committed
                && let Some(sink) = state.diag.parity_digest_sink.as_mut()
            {
                let digest = sim.parity_digest();
                if let Err(error) = sink.write(&digest) {

                    log::error!("parity digest write failed, disabling capture: {error}");
                    state.diag.parity_digest_sink = None;
                }
            }
            census_tick = tick_result.frame_committed.then_some(tick_result.tick);
            drained_lifecycle_outputs = frame_lifecycle_outputs;

            if let Some(owner) = &local_owner_for_fog {
                if sim.session().tick() == 1 {
                    log::info!("Fog view prepared for local owner: '{}'", owner);
                }
                sim.prepare_fog_view_for(owner);
            }

            let radar_frame = sim.session().tick();
            super::super_selection::follow_selection_writes(
                &mut state.match_state.input.targeting_mode,
                &frame_sound_events,
                sim,
                &resources.rules,
                local_owner_name.as_deref(),
            );
            assert!(
                sound_events_delivered <= frame_sound_events.len(),
                "frame delivered more sound facts than it produced"
            );
            let minimap = &mut state.match_state.match_presentation.minimap;
            let mut admit_radar = |request: crate::sim::radar::RadarEventRequest| {
                minimap.as_mut().is_some_and(|minimap| {
                    minimap.admit_radar_event(request, radar_frame, Some(&resources.rules))
                })
            };

            let mut eva_text_messages = Vec::new();
            let quiet = &mut state.match_state.match_audio.quiet;
            super::sound_dispatch::dispatch_sim_sound_events(
                frame_sound_events
                    .into_iter()
                    .skip(sound_events_delivered)

                    .filter(|event| {
                        !(defer_verdict_to_clip
                            && matches!(
                                event,
                                crate::sim::world::SimSoundEvent::MatchOutcome { .. }
                            ))
                            && quiet.admit(event, radar_frame)
                    }),
                sim.client_world(),
                &resources.rules,
                local_owner_name.as_deref(),
                &mut admit_radar,
                &mut state.match_state.match_audio.sound_events,
                detailed_eva_text.then_some(&mut eva_text_messages),
            );

            hud_messages.extend(prefix_eva_text.drain(..));
            hud_messages.extend(eva_text_messages);
            super::super_selection::hide_placement_anims(
                &mut state.match_state.match_presentation.hidden_super_anims,
                sim,
                super::super_selection::chrono_warp_selected(
                    state.match_state.input.targeting_mode.as_ref(),
                    &resources.rules,
                ),
                local_owner_name.as_deref(),
                &mut state.match_state.match_audio.sound_events,
            );
        }

        if let Some(deferred) = deferred {
            deferred.apply(&mut state.match_state, &mut state.audio.sfx_player);
        }
        if frame_committed {
            state
                .match_state
                .match_presentation
                .combat_lights
                .commit_frame(drained_combat_lights);
        }
        crate::app::input::dispatch::reconcile_selection_order_after_sim(
            &mut state.match_state,
            &drained_lifecycle_outputs,
        );

        apply_trigger_effects(state, &trigger_effects);

        if let Some(frame) = camera_logic_frame {
            crate::app::input::camera::advance_camera_ai(
                &state.platform,
                &state.renderer,
                &state.frontend.screen,
                &mut state.match_state,
                &state.persistence,
                mouse_scroll.unwrap_or((0.0, 0.0)),
                frame,
            );
        } else if let Some(request) = mouse_scroll {
            crate::app::input::camera::commit_camera_scroll(
                &state.platform,
                &state.renderer,
                &state.frontend.screen,
                &mut state.match_state,
                &state.persistence,
                request,
            );
        }

        crate::app::input::camera::update_follow_camera(
            &state.platform,
            &state.renderer,
            &state.frontend.screen,
            &mut state.match_state,
            &state.persistence,
            &drained_lifecycle_outputs,
        );

        let local_house = preferred_local_owner_name(&state.match_state).and_then(|owner| {
            state
                .match_state
                .sim_runtime
                .runtime()?
                .simulation
                .interner()
                .get(&owner)
        });

        let placement_armed = state.match_state.input.armed_building_type().is_some();
        if let Some(rt) = state.match_state.sim_runtime.runtime() {
            crate::app::presentation::sidebar_gadgets::exit_sell_mode_without_buildings(
                &mut state.match_state.match_presentation.sidebar_gadget_state,
                &rt.simulation,
                local_house,
                placement_armed,
            );
        }
        let ares = crate::app::state::active_rules(&state.frontend, &state.match_state)
            .is_some_and(crate::rules::ruleset::RuleSet::ares);
        for output in drained_lifecycle_outputs {
            if let Some(cursor_clear) = state
                .match_state
                .match_presentation
                .sidebar_projection
                .model
                .apply_lifecycle_output(&output, local_house, ares)
            {
                state
                    .match_state
                    .input
                    .apply_lifecycle_output(&cursor_clear, local_house);
            }
            if state
                .match_state
                .input
                .apply_lifecycle_output(&output, local_house)
            {
                update_building_placement_preview(
                    &state.platform,
                    &state.renderer,
                    &state.frontend,
                    &mut state.match_state,
                    &state.persistence,
                    FoundationCentre::Cursor,
                );
            }
            match output {
                LifecycleOutput::OptionsRequested => {
                    crate::app::App::enter_in_game_menu_state(
                        &mut state.platform,
                        &state.renderer,
                        &mut state.frontend,
                        &mut state.match_state,
                        &state.process_assets,
                        &mut state.audio,
                        &mut state.persistence,
                        crate::ui::pause_menu::InGameMenuState::Menu,
                    );
                }
                LifecycleOutput::LatencyFudgeChanged { value, .. } => {
                    state.match_state.session.set_latency_fudge(value);
                }
                LifecycleOutput::PlanningNodeDeleted {
                    owner,
                    node_id,
                    next_node,
                } => {
                    state.match_state.input.planning.node_deleted(
                        node_id,
                        if Some(owner) == local_house {
                            next_node
                        } else {
                            None
                        },
                    );
                }
                LifecycleOutput::PlanningAppendRefused { owner, message } => {
                    crate::app::input::planning_mode::append_output(
                        &state.platform,
                        &state.renderer,
                        &state.diag,
                        &state.frontend,
                        &mut state.match_state,
                        &state.process_assets,
                        &state.persistence,
                        Some(owner) == local_house,
                        message,
                        false,
                    );
                }
                LifecycleOutput::PlanningFramePassQueued { owner, message } => {
                    crate::app::input::planning_mode::append_output(
                        &state.platform,
                        &state.renderer,
                        &state.diag,
                        &state.frontend,
                        &mut state.match_state,
                        &state.process_assets,
                        &state.persistence,
                        Some(owner) == local_house,
                        message,
                        true,
                    );
                }

                LifecycleOutput::MultiplayerHouseDefeated {
                    owner,
                    match_decided,
                } => {
                    if Some(owner) == local_house {
                        super::beacons::local_player_defeated(
                            &state.platform,
                            &state.renderer,
                            &state.diag,
                            &state.frontend,
                            &mut state.match_state,
                            &state.process_assets,
                            &mut state.audio.sfx_player,
                            &state.persistence,
                        );
                        let presentation = &mut state.match_state.match_presentation;
                        presentation
                            .sidebar_gadget_state
                            .close_command_bar_at_local_defeat();
                        presentation.chat.local_player_defeated();
                    }
                    state
                        .match_state
                        .match_presentation
                        .sidebar_gadget_state
                        .reopen_command_bar_at_match_end(match_decided);
                }
                LifecycleOutput::SidebarConstructionOption { .. }
                | LifecycleOutput::SidebarRecalculated { .. }
                | LifecycleOutput::ProductionBeginAttempted { .. }
                | LifecycleOutput::ProductionFactoryLinked { .. }
                | LifecycleOutput::ProductionBuildingReady { .. }
                | LifecycleOutput::ProductionFactoryAbandoning { .. }
                | LifecycleOutput::ProductionFactoryUnlinked { .. }
                | LifecycleOutput::BuildingPlacementRetry { .. }
                | LifecycleOutput::BuildingPlacementSucceeded { .. }
                | LifecycleOutput::BuildingProductionAbandoned { .. }
                | LifecycleOutput::ConstructionYardCaptured { .. }
                | LifecycleOutput::FollowReleased { .. }
                | LifecycleOutput::ObjectSelected { .. } => {}
                LifecycleOutput::ObjectPointerExpired { stable_id } => {
                    state
                        .match_state
                        .input
                        .category_navigation
                        .pointer_expired(stable_id);
                }
                LifecycleOutput::LogicVisit => {
                    state
                        .match_state
                        .match_presentation
                        .detail
                        .borrow_mut()
                        .record_logic_visit();
                }
                LifecycleOutput::LaserUpdate { frame } => {
                    state.match_state.match_presentation.lasers.update(frame);
                }
                LifecycleOutput::LaserCreated(birth) => {
                    let runtime = state.match_state.sim_runtime.runtime();
                    let presentation = &mut state.match_state.match_presentation;
                    let colors = &presentation.house_color_map;
                    presentation
                        .lasers
                        .create(birth, |owner| house_laser_rgb(runtime, colors, owner));
                }
                LifecycleOutput::ElectricBoltCreated(birth) => {
                    state
                        .match_state
                        .match_presentation
                        .electric_bolts
                        .create(birth);
                }
                LifecycleOutput::RadiationBeamCreated(birth) => {
                    let runtime = state.match_state.sim_runtime.runtime();
                    let presentation = &mut state.match_state.match_presentation;
                    let colors = &presentation.house_color_map;
                    presentation
                        .radiation_beams
                        .create(birth, |owner, kind| match kind {

                            crate::sim::combat::radiation_beam::BeamHouseColor::House => {
                                house_rgb(runtime, colors, owner)
                            }
                            _ => house_laser_rgb(runtime, colors, owner),
                        });
                }
                LifecycleOutput::LineTrailConstructed { stable_id, style } => {
                    let presentation = &mut state.match_state.match_presentation;
                    presentation.line_trails.attach(
                        stable_id,
                        style.color,
                        style.decrement,
                        presentation.in_game_options.detail_level as i32,
                    );
                }
                LifecycleOutput::LineTrailDetached { stable_id } => {
                    state
                        .match_state
                        .match_presentation
                        .line_trails
                        .detach(stable_id);
                }

                LifecycleOutput::DetachAttachedAnims { .. } => {}
                LifecycleOutput::DirtyTacticalRect { .. }
                | LifecycleOutput::ClearDrawnState { .. }
                | LifecycleOutput::ClearRedraw { .. } => {}
            }
        }

        let asked = state
            .match_state
            .match_presentation
            .sidebar_projection
            .model
            .asked_types(&[]);
        state.match_state.sim_runtime.ask_sidebar_types(&asked);

        if frame_committed {
            crate::app::input::planning_mode::frame_pass(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                &mut state.match_state,
                &state.process_assets,
                &mut state.audio.sfx_player,
                &state.persistence,
            );

            crate::app::input::ferry::frame_pass(&mut state.match_state);

            crate::app::input::guard_zone::frame_pass(&mut state.match_state);

            crate::app::input::auto_repair::frame_pass(
                &mut state.match_state,
                &state.persistence.options_profile,
            );

            crate::app::input::primary_rotation::frame_pass(&mut state.match_state);
        }

        if census_tick.is_some_and(|tick| tick == 150 || (tick > 150 && tick % 900 == 0)) {
            crate::app::input::dispatch::report_black_cell_causes(&state.match_state);
        }

        for message in hud_messages {
            crate::app::input::messages::post_hud_message(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                &mut state.match_state,
                &state.process_assets,
                &mut state.audio.sfx_player,
                &state.persistence,
                message,
            );
        }

        if !frame_overlay_removals.is_empty() {
            let dropped = state
                .match_state
                .match_presentation
                .overlays
                .remove_cells(&frame_overlay_removals);
            if dropped != 0 {
                log::trace!("Dropped {dropped} erased overlay cells from state.overlays");
            }
        }
        if !frame_overlay_updates.is_empty() {
            upsert_occupied_overlay_render_entries(
                &mut state.match_state.match_presentation,
                frame_overlay_updates,
            );
        }
    }

    if frame_committed && state.persistence.options_profile.render_interpolation {
        let (speed, network_fps) = local_pacing_inputs(&state.match_state);
        let sequenced = false;
        state.platform.frame_pacer.commit_motion_frame(
            native_frame,
            speed,
            network_fps,
            state.match_state.match_diagnostics.jol_playback_tick_ms(),
            sequenced,
            state.platform.redraw_gate.picture_interval(),
            crate::util::time::Instant::now(),
            super::frame_pacer::wall_clock_ms(),
        );
    }

    if frame_committed
        && (state.match_state.match_presentation.relation_colors
            || state.match_state.match_presentation.team_colors)
    {
        state.match_state.refresh_relation_colors();
    }

    if state.match_state.match_presentation.atlas_refresh_owed
        || atlas_check_finds_miss(&mut state.match_state)
    {
        refresh_entity_atlases(
            &state.renderer,
            &mut state.match_state,
            &state.process_assets,
        );
    }
    frame_committed
}

fn atlas_check_finds_miss(match_state: &mut MatchState) -> bool {
    if match_state.sim_runtime.is_lent() {
        return false;
    }
    let Some(runtime) = match_state.sim_runtime.runtime() else {
        return false;
    };
    let presentation = &mut match_state.match_presentation;
    let house_colors = presentation
        .relation_color_map
        .as_ref()
        .unwrap_or(&presentation.house_color_map);
    let miss = presentation.atlas_check.finds_miss(
        &runtime.simulation,
        Some(&runtime.resources.rules),
        presentation.sprite_atlas.as_ref(),
        presentation.unit_atlas.as_ref(),
        house_colors,
    );
    if !miss {
        presentation
            .atlas_check
            .checked(&runtime.simulation, house_colors);
    }
    miss
}

fn refresh_cell_lighting(match_state: &mut MatchState) {
    let Some(runtime) = match_state.sim_runtime.runtime() else {
        return;
    };
    let Some(terrain) = runtime.resources.terrain_template.as_ref() else {
        return;
    };
    let presentation = &mut match_state.match_presentation;
    presentation.lighting.after_pass(
        terrain,
        &runtime.simulation,
        presentation.in_game_options.detail_level,
    );
}

pub(crate) fn apply_trigger_effects(state: &mut AppState, effects: &[TriggerEffect]) {
    let mut refresh_sidebar = false;
    for effect in effects {
        match effect {
            TriggerEffect::ScenarioPause {
                duration,
                outermost,
            } => {
                let now = crate::app::match_runtime::frame_pacer::wall_clock_ms();
                super::scenario_pause::enter(
                    &mut state.match_state,
                    &mut state.audio,
                    *duration,
                    *outermost,
                    now,
                );
            }
            TriggerEffect::ScenarioResume => {
                let now = crate::app::match_runtime::frame_pacer::wall_clock_ms();
                super::scenario_pause::resume(
                    &state.frontend.screen,
                    &mut state.match_state,
                    &mut state.audio,
                    now,
                );
            }
            TriggerEffect::TalkBubble {
                actor,
                value,
                duration,
            } => {
                let now = crate::app::match_runtime::frame_pacer::wall_clock_ms();
                state
                    .match_state
                    .match_presentation
                    .talk_bubble
                    .set(*actor, *value, *duration, now);
            }
            TriggerEffect::MusicTheme { request } => {
                let wall_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
                state.audio.queue_theme(request, wall_ms);
            }
            TriggerEffect::ChronoScreen { command } => {
                crate::app::chrono_screen::apply(
                    &state.frontend.screen,
                    &mut state.match_state,
                    &state.process_assets,
                    &mut state.audio,
                    *command,
                );
            }
            TriggerEffect::RadarMovie {
                index,
                pause_simulation,
            } => {
                let queued_for_network = false;
                if !queued_for_network {
                    crate::app::radar_movie::enqueue(
                        &mut state.match_state,
                        &mut state.persistence.options_profile,
                        &state.process_assets,
                        &state.renderer,
                        *index,
                        *pause_simulation,
                    );
                }
            }
            TriggerEffect::FullscreenMovie { index } => {
                let name = state
                    .process_assets
                    .native_rules()
                    .and_then(|rules| rules.movies().name(*index))
                    .map(str::to_owned);
                if let Some(name) = name {
                    crate::app::App::start_fullscreen_movie(
                        state,
                        &name,
                        crate::app::frontend::fullscreen_movie::MovieReturn::RunningScenario,
                    );
                }
            }

            TriggerEffect::BridgeStateChanged => {}
            TriggerEffect::EvaVoice { index } => {
                if let (Some(sfx), Some(catalog)) = (
                    state.audio.sfx_player.as_mut(),
                    state.process_assets.audio_catalog(),
                ) {
                    sfx.set_trigger_eva_voice(*index, catalog.eva());
                }
            }
            TriggerEffect::HomeCamera { coord } => {
                crate::app::input::camera::apply_home_camera(
                    &state.platform,
                    &mut state.renderer,
                    &state.frontend,
                    &mut state.match_state,
                    &state.persistence,
                    *coord,
                );
            }
            TriggerEffect::CameraAtCoord { coord, velocity } => {
                crate::app::input::camera::apply_trigger_camera(
                    &state.platform,
                    &state.renderer,
                    &state.frontend.screen,
                    &mut state.match_state,
                    &state.persistence,
                    *coord,
                    *velocity,
                );
            }
            TriggerEffect::InputLockChanged { locked, was_locked } => {
                crate::app::input::campaign_input::apply_lock_effect(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    &mut state.match_state,
                    &state.process_assets,
                    &mut state.audio,
                    &state.persistence,
                    *locked,
                    *was_locked,
                );
            }
            TriggerEffect::CancelPlacementModes => {

                crate::app::input::campaign_input::cancel_placement_modes(
                    &mut state.match_state.input,
                    &mut state.match_state.match_presentation.sidebar_gadget_state,
                );
            }
            TriggerEffect::RecentEventCell { cell } => {
                if let Some(minimap) = state.match_state.match_presentation.minimap.as_mut() {
                    minimap.remember_event_cell(*cell);
                }
            }
            TriggerEffect::LocalizedMessage { csf_label } => {
                crate::app::input::messages::post_trigger_message(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    &mut state.match_state,
                    &state.process_assets,
                    &mut state.audio.sfx_player,
                    &state.persistence,
                    csf_label,
                );
            }
            TriggerEffect::SelectSidebarTab { index } => {
                refresh_sidebar = true;
                let presentation = &mut state.match_state.match_presentation;
                if let Some(tab) = presentation.sidebar_projection.model.selectable_tab(*index) {

                    presentation.active_sidebar_tab = tab;
                }
            }
            TriggerEffect::FlashSidebarCameo {
                category,
                type_index,
                duration,
                frame,
            } => {
                refresh_sidebar = true;
                if let Some(runtime) = state.match_state.sim_runtime.runtime() {
                    state
                        .match_state
                        .match_presentation
                        .sidebar_projection
                        .model
                        .flash_cameo(
                            *category,
                            *type_index,
                            *duration,
                            *frame,
                            runtime.simulation.interner(),
                            &runtime.resources.rules,
                        );
                }
            }
        }
    }

    if refresh_sidebar {
        crate::app::presentation::sidebar_render::refresh_sidebar_projection(
            &state.platform,
            &state.renderer,
            &state.diag,
            &state.frontend,
            &mut state.match_state,
            &state.process_assets,
            &mut state.audio,
            &state.persistence,
        );
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FoundationCentre {

    Cursor,

    Tactical,

    Cell((u16, u16)),
}

impl FoundationCentre {

    fn cell(
        self,
        has_centre: bool,
        over_battlefield: bool,
        cursor: impl FnOnce() -> (u16, u16),
    ) -> Option<(u16, u16)> {
        match self {
            Self::Cell(cell) => Some(cell),
            Self::Tactical if has_centre && !over_battlefield => None,
            Self::Cursor | Self::Tactical => Some(cursor()),
        }
    }
}

pub(crate) fn update_building_placement_preview(
    platform: &crate::app::PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &crate::app::persistence::PersistenceState,
    centre: FoundationCentre,
) {
    let cursor_cell = |match_state: &MatchState| {
        screen_point_to_world_cell(
            match_state,
            match_state.input.cursor_x,
            match_state.input.cursor_y,
        )
    };
    let Some(type_id) = match_state.input.armed_building_type() else {
        match_state.input.building_placement_preview = None;

        if !match_state.sim_runtime.is_lent()
            && let Some(cell) = centre.cell(
                match_state.input.foundation_latch.origin().is_some(),
                crate::app::input::camera::cursor_over_battlefield(
                    platform,
                    renderer,
                    &frontend.screen,
                    match_state,
                    persistence,
                ),
                || cursor_cell(match_state),
            )
        {
            match_state.input.foundation_latch.follow(cell);
        }
        return;
    };
    if match_state.input.building_placement_issuer().is_none() {

        return;
    }

    if match_state.sim_runtime.is_lent() {
        return;
    }
    let owner = preferred_local_owner(match_state);
    let (Some(owner), Some(sim), Some(rules)) = (
        owner,
        match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
        crate::app::state::active_rules(frontend, match_state),
    ) else {
        match_state.input.building_placement_preview = None;
        return;
    };
    let (fw, fh, foundation_str) = rules
        .object(type_id)
        .map(|obj| {
            let (w, h) = obj.foundation.dimensions();
            (w, h, obj.foundation.clone())
        })
        .unwrap_or((1, 1, crate::rules::foundation::Foundation::default()));

    static LAST_LOG: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let hash: u64 = type_id
        .as_bytes()
        .iter()
        .fold(0u64, |acc, &b| acc.wrapping_mul(31).wrapping_add(b as u64));
    if LAST_LOG.swap(hash, std::sync::atomic::Ordering::Relaxed) != hash {
        log::info!(
            "Placement preview: type={} foundation=\"{}\" → {}x{}",
            type_id,
            foundation_str,
            fw,
            fh,
        );
    }
    let mut latch = match_state.input.foundation_latch;

    let origin = centre
        .cell(
            latch.origin().is_some(),
            crate::app::input::camera::cursor_over_battlefield(
                platform,
                renderer,
                &frontend.screen,
                match_state,
                persistence,
            ),
            || cursor_cell(match_state),
        )
        .map(|cell| foundation_str.placement_origin_at_cursor(cell));
    let overlays = crate::app::state::active_overlay_registry(frontend, match_state);
    let preview = latch.place(origin, |(rx, ry)| {
        production::placement_preview_for_owner_with_overlays(
            sim, rules, &owner, type_id, rx, ry, overlays,
        )
    });
    match_state.input.foundation_latch = latch;
    match_state.input.building_placement_preview = preview;
}

pub(crate) fn refresh_entity_atlases(
    renderer: &RendererState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
) {

    let lent = match_state.sim_runtime.is_lent();
    match_state.match_presentation.atlas_refresh_owed = lent;
    if lent {
        return;
    }
    let Some(rt) = match_state.sim_runtime.runtime() else {
        return;
    };
    let Some(asset_manager) = process_assets.manager() else {
        log::warn!("Atlas refresh skipped: no asset manager available");
        return;
    };
    let presentation = &mut match_state.match_presentation;
    crate::render::unit_atlas::admit_world_models(
        &mut presentation.unit_atlas,
        rt.simulation.entities(),
        asset_manager,
        Some(&rt.resources.rules),
        Some(rt.simulation.interner()),
        renderer.gpu.device.limits().max_texture_dimension_2d,
    );
    let house_colors = presentation
        .relation_color_map
        .as_ref()
        .unwrap_or(&presentation.house_color_map);
    presentation.atlas_growth.start(
        &crate::render::entity_atlas_growth::GrowthSource {
            sim: &rt.simulation,
            rules: Some(&rt.resources.rules),
            asset_manager,
            house_colors,
            theater_name: &presentation.theater_name,
            theater_ext: &presentation.theater_ext,
            max_texture_dimension_2d: renderer.gpu.device.limits().max_texture_dimension_2d,
        },
        presentation.sprite_atlas.as_ref(),
    );

    presentation
        .atlas_check
        .checked(&rt.simulation, house_colors);
}

pub(crate) fn publish_entity_atlas_growth(
    renderer: &RendererState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    wait: bool,
) {
    loop {
        let gpu = &renderer.gpu;
        let presentation = &mut match_state.match_presentation;
        if !presentation.atlas_growth.publish(
            &gpu.device,
            &gpu.queue,
            &renderer.batch_renderer,
            &mut presentation.sprite_atlas,
            wait,
        ) {
            return;
        }
        refresh_entity_atlases(renderer, match_state, process_assets);
        if !wait {
            return;
        }
    }
}

pub(crate) fn upsert_occupied_overlay_render_entries(
    presentation: &mut MatchPresentationState,
    candidates: Vec<crate::map::overlay::OverlayEntry>,
) {
    let synced = presentation.overlays.upsert_occupied(candidates);
    if synced != 0 {
        log::trace!(
            "Synced {} occupied cells from OverlayGrid to state.overlays",
            synced
        );
    }
}

#[cfg(test)]
fn upsert_overlay_entries(
    existing: &mut Vec<crate::map::overlay::OverlayEntry>,
    candidates: Vec<crate::map::overlay::OverlayEntry>,
) -> usize {
    let mut index = crate::app::presentation::overlay_index::OverlayRenderIndex::default();
    index.replace_from_source(std::mem::take(existing));
    let synced = index.upsert_occupied(candidates);
    *existing = index.as_slice().to_vec();
    synced
}

pub(crate) fn screen_point_to_world(
    input: &crate::app::input::state::MatchInputState,
    screen_x: f32,
    screen_y: f32,
) -> (f32, f32) {
    screen_point_to_world_with_camera(
        (screen_x, screen_y),
        (input.camera_x, input.camera_y),
        input.zoom_level,
    )
}

pub(crate) fn screen_point_to_world_with_camera(
    screen: (f32, f32),
    camera: (f32, f32),
    zoom: f32,
) -> (f32, f32) {

    (screen.0 / zoom + camera.0, screen.1 / zoom + camera.1)
}

pub(crate) fn tactical_cells(
    sim: &crate::sim::world::Simulation,
) -> Option<&dyn terrain::TacticalCellLookup> {
    sim.resolved_terrain()
        .map(|terrain| terrain as &dyn terrain::TacticalCellLookup)
}

pub(crate) fn world_point_to_cell(
    world_x: f32,
    world_y: f32,
    cells: Option<&dyn terrain::TacticalCellLookup>,
) -> (u16, u16) {
    let inverse = terrain::screen_to_cell_tactical_inverse(
        world_x,
        world_y,
        terrain::TacticalInverseContext {
            cells,
            viewport_offset_x: 0.0,
            viewport_offset_y: 0.0,
        },
    );
    let (iso_rx, iso_ry) = match inverse {
        terrain::TacticalInverseResult::Cell { rx, ry }
        | terrain::TacticalInverseResult::Fallback { rx, ry } => (rx, ry),
    };
    (

        iso_rx.round().max(0.0) as u16,
        iso_ry.round().max(0.0) as u16,
    )
}

pub(crate) fn screen_point_to_world_cell(
    match_state: &MatchState,
    screen_x: f32,
    screen_y: f32,
) -> (u16, u16) {
    let (world_x, world_y) = screen_point_to_world(&match_state.input, screen_x, screen_y);
    world_point_to_cell(
        world_x,
        world_y,
        match_state
            .sim_view()
            .and_then(|view| tactical_cells(view.simulation())),
    )
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::{
        ExactStepError, ExactStepReceipt, frame_ticks_inline, upsert_overlay_entries,
        validate_exact_step_receipt, world_point_to_cell,
    };
    use crate::map::overlay::OverlayEntry;
    use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid, zone_class};
    use crate::rules::terrain_rules::{LandType, SpeedCostProfile};
    use crate::sim::intern::StringInterner;
    use crate::sim::terrain_object::{
        TerrainObjectState, mark_terrain_occupation, unmark_terrain_occupation,
    };
    use std::collections::BTreeMap;

    fn entry(rx: u16, ry: u16, overlay_id: u8, frame: u8) -> OverlayEntry {
        OverlayEntry {
            rx,
            ry,
            overlay_id,
            frame,
        }
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn large_skirmish_outcome_wait_keeps_defeat_notices() {
        use crate::app::input::messages::HudMessage;
        use crate::rules::ini_parser::IniFile;
        use crate::sim::house_state::{HouseOutcomeKind, HouseState};
        use crate::sim::intern::InternedId;
        use crate::sim::runtime::SimRuntime;
        use crate::sim::scenario_session::ScenarioGameMode;
        use crate::sim::world::{FrameEffects, OutcomeWaitBoundary, Simulation, TickLane};

        struct HoldVoice;
        impl OutcomeWaitBoundary for HoldVoice {
            fn wait_complete(&mut self, _: InternedId, _: HouseOutcomeKind) -> bool {
                false
            }
        }

        let patch = IniFile::from_str("[AudioVisual]\nSavourDelay=0\n");
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
            "Hills.mmx",
            &patch,
        ) else {
            return;
        };
        let rules = retail.rules;
        assert_eq!(rules.general.savour_delay_minutes, 0.0);
        let mut sim = Simulation::with_seed(0x004F_C34F);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        let last_slot = crate::skirmish_launch::SKIRMISH_MAX_SLOT_COUNT - 1;
        let owners: Vec<_> = (0..last_slot)
            .map(|slot| {
                let owner = sim.intern(&format!("Computer{}", slot + 1));
                sim.houses_mut_for_test()
                    .register(HouseState::new(owner, 0, None, false, 0, 10));
                owner
            })
            .collect();
        let local = sim.intern("Player");
        sim.houses_mut_for_test()
            .register(HouseState::new(local, 0, None, true, 0, 10));
        let session = sim.session_mut_for_test();
        session.set_game_mode(ScenarioGameMode::Skirmish);
        session.set_current_house_for_test(Some(local));
        session.set_tick_for_test(20_000);
        session.set_binary_frame_for_test(20_000);
        sim.spawn_object("GACNST", "Player", 10, 10, 0, &rules)
            .expect("the player holds a construction yard");

        let mut runtime = SimRuntime::from_simulation(sim);
        runtime.resources_mut().rules = rules;
        let first = runtime
            .advance_frame(
                &[],
                67,
                TickLane::Ordinary,
                &mut FrameEffects::empty().with_outcome_wait(&mut HoldVoice),
            )
            .unwrap();
        assert!(first.outcome_waiting);
        let messages = |output, runtime: &SimRuntime| {
            super::frame_hud_messages(
                output,
                &runtime.simulation,
                &runtime.resources.rules,
                Some("Player"),
            )
        };
        let defeats: Vec<_> = messages(&first, &runtime)
            .into_iter()
            .filter_map(|message| match message {
                HudMessage::PlayerDefeated(house) => Some(house),
                _ => None,
            })
            .collect();
        let last = runtime
            .resume_outcome_wait(&mut FrameEffects::empty())
            .unwrap();
        assert!(
            messages(&last, &runtime)
                .into_iter()
                .all(|message| !matches!(message, HudMessage::PlayerDefeated(_)))
        );
        let verdict = runtime
            .simulation
            .ready_outcome_for_owner(local)
            .unwrap()
            .kind;
        assert_eq!(verdict, HouseOutcomeKind::Victory);
        let mut banner =
            crate::app::presentation::outcome_banner::OutcomeBannerPresentation::default();
        assert_eq!(
            (defeats.len(), banner.hold_on_exit(verdict, false, true)),
            (owners.len(), true),
            "each defeat notice survives, and a verdict that had no draw gets a hold",
        );
        assert_eq!(defeats, owners);
        banner.record_presented(Some(verdict));
        assert!(!banner.hold_on_exit(verdict, false, true));
    }

    #[test]
    fn neutral_and_special_lasers_stay_white_online() {
        let mut sim = crate::sim::world::Simulation::with_seed(1);
        sim.session_mut_for_test().set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        let neutral = sim.interner_mut_for_test().intern("Neutral");
        let runtime = crate::sim::runtime::SimRuntime {
            simulation: sim,
            resources: std::sync::Arc::new(crate::sim::runtime::SimResources::empty()),
        };
        let colors = crate::map::houses::HouseColorMap::default();
        assert_eq!(
            super::house_laser_rgb(Some(&runtime), &colors, neutral),
            [0xFF; 3]
        );
    }

    #[test]
    fn costly_frames_go_to_the_simulation_thread() {
        let ms = |n| Some(std::time::Duration::from_millis(n));

        let inline = |hashes, follows, lent, expected: Option<_>| {
            frame_ticks_inline(false, false, hashes, follows, lent, expected.unwrap())
        };

        assert!(!inline(false, true, ms(1), ms(4)));
        assert!(inline(false, true, ms(4), ms(1)));

        assert!(!inline(true, true, ms(4), ms(1)));

        assert!(inline(false, false, ms(4), ms(1)));

        assert!(frame_ticks_inline(
            true,
            false,
            true,
            false,
            None,
            ms(1).unwrap()
        ));
    }

    #[test]
    fn gsi_04_10_dynamic_navigation_rebuild_refreshes_the_path_grid() {
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n",
            ))
            .unwrap();
        let speed_costs = SpeedCostProfile {
            foot: Some(crate::util::native_x87::NativeF32Bits::ONE),
            track: Some(crate::util::native_x87::NativeF32Bits::ONE),
            wheel: Some(crate::util::native_x87::NativeF32Bits::ONE),
            float: Some(crate::util::native_x87::NativeF32Bits::ONE),
            amphibious: Some(crate::util::native_x87::NativeF32Bits::ONE),
            float_beach: Some(crate::util::native_x87::NativeF32Bits::ONE),
            hover: Some(crate::util::native_x87::NativeF32Bits::ONE),
            winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
        };
        let terrain = ResolvedTerrainGrid::from_cells(
            1,
            1,
            vec![ResolvedTerrainCell {
                tileset_index: None,
                land_type: LandType::Clear.as_index(),
                speed_costs,
                zone_type: zone_class::GROUND,
                base_land_type: LandType::Clear.as_index(),
                base_speed_costs: speed_costs,
                ..crate::map::resolved_terrain::test_flat_cell(0, 0)
            }],
        );
        let mut sim = crate::sim::world::Simulation::new();
        *sim.resolved_terrain_mut_for_test() = Some(terrain);
        let mut interner = StringInterner::default();
        let tree = {
            let mut terrain = TerrainObjectState::for_test(1, interner.intern("TREE01"), 0, 0);
            terrain.set_health_for_test(10);
            terrain.set_max_health_for_test(10);
            terrain.set_occupation_bits_for_test(7);
            terrain
        };
        mark_terrain_occupation(&tree, sim.resolved_terrain_mut_for_test().as_mut());

        assert!(sim.rebuild_dynamic_navigation(&rules));
        assert!(!sim.path_grid().expect("terrain").is_walkable(0, 0));

        unmark_terrain_occupation(&tree, sim.resolved_terrain_mut_for_test().as_mut());
        assert!(sim.rebuild_dynamic_navigation(&rules));

        assert!(sim.path_grid().expect("terrain").is_walkable(0, 0));
    }

    #[test]
    fn upsert_updates_existing_and_inserts_absent_coordinates() {
        let mut existing = vec![entry(5, 5, 2, 0)];
        let candidates = vec![entry(5, 5, 2, 3), entry(6, 6, 2, 0)];
        assert_eq!(upsert_overlay_entries(&mut existing, candidates), 2);
        assert_eq!(existing.len(), 2);
        assert_eq!(existing[0].frame, 3);
        assert_eq!((existing[1].rx, existing[1].ry), (6, 6));
    }

    #[test]
    fn upsert_reuses_coordinate_within_candidate_list() {
        let mut existing: Vec<OverlayEntry> = Vec::new();
        let candidates = vec![entry(7, 7, 2, 0), entry(7, 7, 2, 5), entry(8, 8, 2, 0)];
        assert_eq!(upsert_overlay_entries(&mut existing, candidates), 3);
        assert_eq!(existing.len(), 2);
        assert_eq!((existing[0].rx, existing[0].ry), (7, 7));
        assert_eq!(existing[0].frame, 5);
        assert_eq!((existing[1].rx, existing[1].ry), (8, 8));
    }

    #[test]
    fn upsert_empty_inputs() {
        let mut existing: Vec<OverlayEntry> = Vec::new();
        let candidates: Vec<OverlayEntry> = Vec::new();
        assert_eq!(upsert_overlay_entries(&mut existing, candidates), 0);
        assert!(existing.is_empty());
    }

    #[test]
    fn upsert_identical_existing_entries_is_a_noop() {
        let mut existing = vec![entry(1, 1, 2, 0), entry(2, 2, 3, 5)];
        let candidates = existing.clone();
        assert_eq!(upsert_overlay_entries(&mut existing, candidates), 0);
    }

    #[test]
    fn gsi_04_09_render_handoff_replaces_regerminated_overlay_variant() {
        let old_variant = entry(4, 4, 2, 7);
        let untouched = entry(5, 4, 99, 3);
        let mut render_entries = vec![old_variant.clone(), untouched.clone()];
        let authoritative = vec![entry(4, 4, 3, 1)];

        assert_eq!(
            upsert_overlay_entries(&mut render_entries, authoritative),
            1
        );
        assert_eq!(render_entries.len(), 2);
        assert_eq!((render_entries[0].rx, render_entries[0].ry), (4, 4));
        assert_eq!(render_entries[0].overlay_id, 3);
        assert_eq!(render_entries[0].frame, 1);
        assert_eq!(render_entries[1].overlay_id, untouched.overlay_id);
        assert_eq!(render_entries[1].frame, untouched.frame);
    }

    #[test]
    fn exact_receipt_accepts_one_wrapping_gameplay_frame() {
        let receipt = ExactStepReceipt {
            tick_before: 9,
            tick_after: 10,
            binary_frame_before: u32::MAX,
            binary_frame_after: 0,
        };
        assert_eq!(validate_exact_step_receipt(receipt), Ok(()));
    }

    #[test]
    fn exact_receipt_rejects_zero_or_multiple_frame_advances() {
        let receipt = |tick_after, binary_frame_after| ExactStepReceipt {
            tick_before: 10,
            tick_after,
            binary_frame_before: 20,
            binary_frame_after,
        };

        assert_eq!(
            validate_exact_step_receipt(receipt(10, 21)),
            Err(ExactStepError::TickDelta { actual: 0 })
        );
        assert_eq!(
            validate_exact_step_receipt(receipt(11, 20)),
            Err(ExactStepError::FrameDelta { actual: 0 })
        );
        assert_eq!(
            validate_exact_step_receipt(receipt(11, 22)),
            Err(ExactStepError::FrameDelta { actual: 2 })
        );
    }

    #[test]
    fn world_point_to_cell_round_trips_ground_iso_anchor() {
        let (rx, ry, z) = (10_u16, 5_u16, 4_u8);
        let (world_x, world_y) = (150.0, 180.0);
        let mut height_map = BTreeMap::new();
        for hx in 8..=12 {
            for hy in 3..=7 {
                height_map.insert((hx, hy), z);
            }
        }

        assert_eq!(
            world_point_to_cell(
                world_x,
                world_y,
                Some(&crate::map::terrain::TacticalCellFixture {
                    levels: &height_map,
                    bridges: None
                })
            ),
            (rx, ry)
        );
    }

    #[test]
    fn high_terrain_picking_round_trips_camera_and_zoom() {
        let cells = (0..32)
            .flat_map(|ry| {
                (0..32).map(move |rx| {
                    let mut cell = ResolvedTerrainCell::clear_for_test(rx, ry);
                    cell.level = 16;
                    cell
                })
            })
            .collect();
        let terrain = ResolvedTerrainGrid::from_cells(32, 32, cells);
        let camera = (-93.5, 80.25);
        let zoom = 1.5;
        let (x, y) = crate::map::terrain::iso_to_screen(16, 16, 16);
        let screen = ((x + 30.0 - camera.0) * zoom, (y + 15.0 - camera.1) * zoom);
        let world = super::screen_point_to_world_with_camera(screen, camera, zoom);
        assert_eq!(
            world_point_to_cell(world.0, world.1, Some(&terrain)),
            (16, 16)
        );
    }

    #[test]
    fn world_point_to_cell_forwards_bridge_lookup() {
        let (world_x, world_y) = (150.0, 180.0);
        let height_map = BTreeMap::new();
        let bridge_cells = BTreeMap::from([(
            (10, 5),
            crate::map::terrain::TacticalBridgeCell {
                structural: true,
                direction_zero: true,
            },
        )]);
        let expected = crate::map::terrain::screen_to_cell_tactical_inverse(
            world_x,
            world_y,
            crate::map::terrain::TacticalInverseContext {
                cells: Some(&crate::map::terrain::TacticalCellFixture {
                    levels: &height_map,
                    bridges: Some(&bridge_cells),
                }),
                viewport_offset_x: 0.0,
                viewport_offset_y: 0.0,
            },
        );
        let (expected_rx, expected_ry) = match expected {
            crate::map::terrain::TacticalInverseResult::Cell { rx, ry }
            | crate::map::terrain::TacticalInverseResult::Fallback { rx, ry } => (rx, ry),
        };

        assert_eq!(
            world_point_to_cell(
                world_x,
                world_y,
                Some(&crate::map::terrain::TacticalCellFixture {
                    levels: &height_map,
                    bridges: Some(&bridge_cells)
                })
            ),
            (
                expected_rx.round().max(0.0) as u16,
                expected_ry.round().max(0.0) as u16,
            )
        );
    }

    #[test]
    fn world_point_to_cell_clamps_negative_results_to_zero() {
        let height_map = BTreeMap::new();
        assert_eq!(
            world_point_to_cell(
                -500.0,
                -500.0,
                Some(&crate::map::terrain::TacticalCellFixture {
                    levels: &height_map,
                    bridges: None
                })
            ),
            (0, 0)
        );
    }
}

#[cfg(all(test, tests_app_match))]
#[path = "camera_cadence_tests.rs"]
mod camera_cadence_tests;

#[cfg(all(test, tests_app_match))]
#[path = "modal_pump_tests.rs"]
mod modal_pump_tests;
