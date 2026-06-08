use std::collections::VecDeque;
use std::sync::Arc;

use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::session::SessionMode;
use crate::app::match_runtime::state::MatchState;
use crate::app::movie_playback::{MovieActivity, MoviePlayback};
use crate::app::movie_subtitles::{self, SubtitleTrack};
use crate::app::persistence::PersistenceState;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::assets::asset_manager::AssetManager;
use crate::assets::audio_bag::AudioIndex;
use crate::audio::arbiter::HandleOwner;
use crate::audio::sfx::SpatialGain;
use crate::render::bink_movie::BinkMovieSurface;
use crate::render::radar::anim::RadarMovieCommand;
use crate::rules::sound_ini::{EvaPriority, EvaRegistry, EvaType};
use crate::sim::replay::ScenarioPauseInput;

const INCOMING: &str = "EVA_IncomingTransmission";

const RADAR_SOUND: HandleOwner = HandleOwner::Global(0x00880CA8);

pub(crate) fn end_radar_sound_loop(audio: &mut AppAudioRuntime) {
    if let Some(sfx) = audio.sfx_player.as_mut() {
        end_radar_sound_loop_with(sfx);
    }
}

pub(crate) fn end_radar_sound_loop_with(sfx: &mut crate::audio::sfx::SfxPlayer) {
    sfx.release_animation_sound(RADAR_SOUND);
}

fn play_radar_sound_loop(
    audio: &mut AppAudioRuntime,
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    movie_on: bool,
) {
    end_radar_sound_loop(audio);
    let sound = crate::app::state::active_rules(frontend, match_state).and_then(|rules| {
        if movie_on {
            rules.general.movie_on.clone()
        } else {
            rules.general.movie_off.clone()
        }
    });
    if let (Some(sound), Some(catalog), Some(sfx)) = (
        sound,
        process_assets.audio_catalog(),
        audio.sfx_player.as_mut(),
    ) {
        sfx.play_animation_sound_spatial(
            RADAR_SOUND,
            &sound,
            SpatialGain::CENTRED_FULL,
            catalog.sounds(),
        );
    }
}

fn activity(
    platform: &PlatformState,
    session: SessionMode,
    presentation: &MatchPresentationState,
) -> MovieActivity {
    if presentation.in_game_menu.is_open() {
        MovieActivity::Paused
    } else {
        platform.movie_activity(Some(session))
    }
}

pub(crate) fn sync_activity(
    platform: &PlatformState,
    session: SessionMode,
    presentation: &mut MatchPresentationState,
) {
    let activity = activity(platform, session, presentation);
    if let Some(player) = presentation.radar_movies.playing.as_mut() {
        player.set_activity(activity);
    }
}

struct QueuedMovie {
    surface: Option<BinkMovieSurface>,
    subtitles: Option<SubtitleTrack>,
    pause_simulation: bool,
}

#[derive(Default)]
pub(crate) struct RadarMovies {
    queue: VecDeque<QueuedMovie>,
    playing: Option<MoviePlayback>,

    scenario_hold: bool,
}
impl RadarMovies {
    pub(crate) const fn scenario_hold(&self) -> bool {
        self.scenario_hold
    }

    fn set_scenario_pause(&mut self, paused: bool) -> Option<ScenarioPauseInput> {

        if paused == self.scenario_hold {
            return None;
        }
        self.scenario_hold = paused;
        Some(if paused {
            ScenarioPauseInput::Pause
        } else {
            ScenarioPauseInput::Resume
        })
    }

    fn finish_playing(&mut self) -> (bool, Option<ScenarioPauseInput>) {
        self.playing = None;
        self.queue.pop_front();
        let has_next = !self.queue.is_empty();

        let service = if has_next {
            None
        } else {
            self.set_scenario_pause(false)
        };
        (has_next, service)
    }
}

pub(crate) fn enqueue(
    match_state: &mut MatchState,
    profile: &mut crate::app::persistence::options_profile::RetailOptionsProfile,
    process_assets: &ProcessAssets,
    renderer: &crate::app::renderer_state::RendererState,
    index: i32,
    pause_simulation: bool,
) {
    if match_state
        .sim_runtime
        .runtime()
        .is_none_or(|rt| !rt.simulation.session().uses_campaign_world())
    {
        return;
    }
    let Some(name) = process_assets
        .native_rules()
        .and_then(|rules| rules.movies().name(index))
        .map(str::to_owned)
    else {
        return;
    };
    let stem = crate::app::frontend::fullscreen_movie::movie_stem(&name);
    profile.note_movie_played(
        crate::ui::movies_credits_shell::MovieCatalog::for_launch(),
        stem,
    );
    enqueue_file(
        &mut match_state.match_presentation,
        process_assets,
        renderer,
        stem,
        pause_simulation,
    );
}

pub(crate) fn enqueue_file(
    presentation: &mut MatchPresentationState,
    process_assets: &ProcessAssets,
    renderer: &crate::app::renderer_state::RendererState,
    stem: &str,
    pause_simulation: bool,
) -> bool {
    let file_name = format!("{stem}.BIK");
    let Some((bytes, source)) = process_assets.manager().and_then(|assets| {
        assets
            .get_with_source_ref(&file_name)
            .map(|(bytes, source)| (Arc::<[u8]>::from(bytes), source.to_string()))
    }) else {
        log::info!("Radar movie {file_name} is not installed");
        return false;
    };
    match BinkMovieSurface::from_bytes(
        &renderer.gpu,
        &renderer.batch_renderer,
        bytes,
        source,
        false,
        wgpu::FilterMode::Nearest,
    ) {
        Ok(surface) => {

            let header = &surface.file().header;
            let subtitles = movie_subtitles::cues_for_movie(process_assets.manager(), stem)
                .and_then(|cues| SubtitleTrack::new(cues, header.fps_num, header.fps_den));
            log::info!(
                "Radar movie admitted: {file_name}, source={}, pause={pause_simulation}",
                surface.source_archive()
            );
            presentation.radar_movies.queue.push_back(QueuedMovie {
                surface: Some(surface),
                subtitles,
                pause_simulation,
            });
            true
        }
        Err(error) => {
            log::warn!("Radar movie {file_name} decode unavailable: {error}");
            false
        }
    }
}

pub(crate) fn has_pending(presentation: &MatchPresentationState) -> bool {
    !presentation.radar_movies.queue.is_empty()
}

fn reconcile_pause_clock(
    screen: &crate::ui::game_screen::GameScreen,
    match_state: &mut MatchState,
    wall_ms: u64,
) {
    if match_state.elapsed_clock_paused(screen) {
        match_state.scenario_elapsed_clock.pause(wall_ms);
    } else {
        match_state.scenario_elapsed_clock.resume(wall_ms);
    }
}

pub(crate) fn service(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    wall_ms: u64,
) {
    if frontend.screen != crate::ui::game_screen::GameScreen::InGame {
        return;
    }
    if ai_runs(match_state) {
        radar_ai(audio, frontend, match_state, process_assets, wall_ms);
    }
    if match_state.match_presentation.radar_movies.queue.is_empty() {
        wind_down_retired(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            wall_ms,
        );
        return;
    }
    play_head(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        audio,
        persistence,
        wall_ms,
    );
}

fn radar_ai_runs(
    menu_open: bool,
    mode: crate::app::match_runtime::session::SessionMode,
    scenario_paused: bool,
) -> bool {
    !menu_open
        && !crate::app::match_runtime::scenario_pause::blocks_main_tick(mode, scenario_paused)
}

fn ai_runs(match_state: &MatchState) -> bool {
    radar_ai_runs(
        match_state.match_presentation.in_game_menu.is_open(),
        match_state.session_mode(),
        match_state
            .sim_runtime
            .runtime()
            .is_some_and(|rt| rt.simulation.session().scenario_paused()),
    )
}

fn wind_down_retired(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    wall_ms: u64,
) {
    if !match_state
        .match_presentation
        .radar_anim
        .as_ref()
        .is_some_and(|radar| radar.has_movie())
    {
        return;
    }
    let ai_runs = ai_runs(match_state);
    let eva = process_assets.audio_catalog().map(|catalog| catalog.eva());
    let (selected_done, _) = prelude_inputs(audio, eva);
    let Some(movie_on) = match_state
        .match_presentation
        .radar_anim
        .as_mut()
        .and_then(|radar| radar.wind_down_retired_movie(ai_runs, selected_done))
    else {
        return;
    };
    let pause = match_state
        .match_presentation
        .radar_movies
        .set_scenario_pause(false);
    if movie_on {
        if let Some(sfx) = audio.sfx_player.as_mut() {
            sfx.resume_eva();
        }
        play_radar_sound_loop(audio, frontend, match_state, process_assets, true);
    }
    play_radar_sound_loop(audio, frontend, match_state, process_assets, false);
    set_detail_floor(frontend, match_state, false);
    if let Some(input) = pause {
        crate::app::match_runtime::scenario_pause::apply_pause_service(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            input,
        );
    }
    reconcile_pause_clock(&frontend.screen, match_state, wall_ms);
}

fn radar_ai(
    audio: &mut AppAudioRuntime,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    wall_ms: u64,
) {
    let queued = !match_state.match_presentation.radar_movies.queue.is_empty();
    let prelude = match_state
        .match_presentation
        .radar_anim
        .as_mut()
        .is_some_and(|radar| {
            if queued {
                radar.admit_movie();
            }
            radar.movie_prelude()
        });
    if !prelude {
        resume_eva_outside_prelude(audio);
        return;
    }
    if !queued {

        return;
    }
    let catalog = process_assets.audio_catalog();
    let eva = catalog.map(|catalog| catalog.eva());
    let (selected_done, streams_ready) = prelude_inputs(audio, eva);
    let Some(radar) = match_state.match_presentation.radar_anim.as_mut() else {
        return;
    };
    let command = radar.movie_command(selected_done, streams_ready);
    apply_prelude_audio(
        command,
        audio,
        eva,
        catalog.and_then(|catalog| catalog.index()),
        process_assets.manager(),
        wall_ms,
    );
    if command == RadarMovieCommand::StartPlayback {

        play_radar_sound_loop(audio, frontend, match_state, process_assets, true);
        set_detail_floor(frontend, match_state, true);
    }
}

fn incoming_index(eva: Option<&EvaRegistry>) -> i32 {
    eva.and_then(|registry| registry.index_of(INCOMING))
        .unwrap_or(-1)
}

pub(super) fn prelude_inputs(audio: &AppAudioRuntime, eva: Option<&EvaRegistry>) -> (bool, bool) {
    let selected_done = match (audio.sfx_player.as_ref(), eva) {
        (Some(sfx), Some(registry)) => sfx.eva_entry_done(incoming_index(eva), registry),

        _ => true,
    };
    (selected_done, audio.movie_streams_ready())
}

pub(super) fn apply_prelude_audio(
    command: RadarMovieCommand,
    audio: &mut AppAudioRuntime,
    eva: Option<&EvaRegistry>,
    audio_index: Option<&AudioIndex>,
    assets: Option<&AssetManager>,
    wall_ms: u64,
) {
    match command {
        RadarMovieCommand::Announce => {
            if let Some(sfx) = audio.sfx_player.as_mut() {
                sfx.clear_eva_queues();
                if let (Some(registry), Some(assets)) = (eva, assets) {
                    sfx.queue_eva(
                        incoming_index(eva),
                        Some(EvaType::Standard),
                        Some(EvaPriority::Critical),
                        registry,
                        assets,
                        audio_index,
                    );
                }
                sfx.suspend_eva();
            }
        }
        RadarMovieCommand::PrepareStreams => audio.prepare_movie_streams(wall_ms),
        RadarMovieCommand::StartPlayback => {
            if let Some(sfx) = audio.sfx_player.as_mut() {
                sfx.resume_eva();
            }
            audio.set_movie_audio_held(true, wall_ms);
        }
        RadarMovieCommand::None => {}
    }
}

pub(crate) fn resume_eva_outside_prelude(audio: &mut AppAudioRuntime) {
    if let Some(sfx) = audio.sfx_player.as_mut() {
        sfx.resume_eva_unless_chrono_screen();
    }
}

fn play_head(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    wall_ms: u64,
) {
    let ready = match_state
        .match_presentation
        .radar_anim
        .as_ref()
        .is_some_and(|radar| radar.movie_ready_to_draw());
    if !ready {
        return;
    }
    let pause = match_state
        .match_presentation
        .radar_movies
        .queue
        .front()
        .expect("nonempty admitted FIFO")
        .pause_simulation;
    match_state
        .match_presentation
        .radar_anim
        .as_mut()
        .expect("radar admission")
        .set_movie_pause(pause);
    if let Some(input) = match_state
        .match_presentation
        .radar_movies
        .set_scenario_pause(pause)
    {
        crate::app::match_runtime::scenario_pause::apply_pause_service(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            input,
        );
    }
    reconcile_pause_clock(&frontend.screen, match_state, wall_ms);
    let voice_volume = persistence.options_profile.voice_volume.clamp(0.0, 1.0);
    let activity = activity(
        platform,
        match_state.session_mode(),
        &match_state.match_presentation,
    );
    if match_state
        .match_presentation
        .radar_movies
        .playing
        .is_none()
    {
        let surface = match_state
            .match_presentation
            .radar_movies
            .queue
            .front_mut()
            .expect("FIFO head")
            .surface
            .take()
            .expect("unstarted head owns video");

        let playback =
            MoviePlayback::new(surface, audio.movie_mixer(), voice_volume, None, activity);
        match_state.match_presentation.radar_movies.playing = Some(playback);
    }
    let playback = match_state
        .match_presentation
        .radar_movies
        .playing
        .as_mut()
        .expect("started head");

    playback.set_activity(activity);
    playback.set_voice_volume(voice_volume);
    let completed = match playback.step(&renderer.gpu) {
        Ok(completed) => completed,
        Err(error) => {
            log::warn!("Radar movie playback failed: {error}");
            true
        }
    };
    let surface = playback.surface();
    let movie_frame = surface.next_frame() as u32;
    match_state
        .match_presentation
        .radar_anim
        .as_mut()
        .expect("radar draw owner")
        .paint_movie(
            surface.batch_texture(),
            [surface.width(), surface.height()],
            match_state
                .match_presentation
                .sidebar_layout_spec
                .radar_movie_origin(),
        );
    let mut due = Vec::new();
    if activity.runs()
        && let Some(subtitles) = match_state
            .match_presentation
            .radar_movies
            .queue
            .front_mut()
            .and_then(|movie| movie.subtitles.as_mut())
    {
        subtitles.advance_with(movie_frame, |cue| {
            if let Some(text) = cue.text.as_ref() {
                due.push((text.clone(), cue.duration));
            }
        });
    }
    for (text, duration) in due {
        crate::app::input::messages::post_movie_subtitle(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            &mut audio.sfx_player,
            persistence,
            &text,
            duration,
        );
    }
    if completed {
        let (has_next, service) = match_state.match_presentation.radar_movies.finish_playing();
        match_state
            .match_presentation
            .radar_anim
            .as_mut()
            .expect("radar retirement")
            .finish_movie(has_next);
        if has_next {

            play_radar_sound_loop(audio, frontend, match_state, process_assets, true);
        }
        if let Some(input) = service {
            crate::app::match_runtime::scenario_pause::apply_pause_service(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                audio,
                persistence,
                input,
            );
        }
        if !has_next {

            audio.retire_movie_audio(wall_ms);
            play_radar_sound_loop(audio, frontend, match_state, process_assets, false);
            set_detail_floor(frontend, match_state, false);
            reconcile_pause_clock(&frontend.screen, match_state, wall_ms);
        }
    }
    platform.window.request_redraw();
}

fn set_detail_floor(frontend: &FrontendState, match_state: &MatchState, playing: bool) {
    if let Some(rules) = crate::app::state::active_rules(frontend, match_state) {
        apply_detail_floor(
            &mut match_state.match_presentation.detail.borrow_mut(),
            &rules.general.detail,
            playing,
        );
    }
}

fn apply_detail_floor(
    detail: &mut crate::app::presentation::detail::DetailState,
    rules: &crate::rules::ruleset::DetailRules,
    playing: bool,
) {
    detail.set_min_frame_rate(if playing {
        rules.min_frame_rate_movie
    } else {
        rules.min_frame_rate_normal
    });
}

pub(crate) fn retire_for_load(
    presentation: &mut MatchPresentationState,
    audio: &mut AppAudioRuntime,
    wall_ms: u64,
) {
    let movies = &mut presentation.radar_movies;
    movies.queue.clear();
    movies.playing = None;
    audio.retire_movie_audio(wall_ms);
}

pub(crate) fn retire(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    wall_ms: u64,
) {
    let held = match_state.match_presentation.radar_movies.scenario_hold;

    let presentation = &mut match_state.match_presentation;
    presentation.radar_movies = RadarMovies::default();
    if let Some(radar) = presentation.radar_anim.as_mut() {
        radar.retire_movies();
    }
    if held {
        crate::app::match_runtime::scenario_pause::apply_pause_service(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            ScenarioPauseInput::Resume,
        );
    }
    audio.retire_movie_audio(wall_ms);
    if frontend.screen == crate::ui::game_screen::GameScreen::InGame {
        reconcile_pause_clock(&frontend.screen, match_state, wall_ms);
    }
}

pub(crate) fn release_saved_scenario_hold(
    sim: &mut crate::sim::world::Simulation,
    held: bool,
) -> Vec<crate::sim::trigger_runtime::TriggerEffect> {
    if held {
        sim.resume_scenario().into()
    } else {
        Vec::new()
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use crate::sim::replay::{ReplayHeader, ReplayLog};
    use crate::sim::trigger_runtime::TriggerEffect;
    use crate::sim::world::Simulation;

    #[test]
    fn retail_rules_name_the_transmission_static() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let general = &retail.rules.general;
        assert_eq!(
            (general.movie_on.as_deref(), general.movie_off.as_deref()),
            (Some("MovieOn"), Some("MovieOff"))
        );
    }

    #[test]
    fn radar_movie_raises_the_detail_floor_while_it_plays() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &retail.rules.general.detail;
        let mut detail = crate::app::presentation::detail::DetailState::default();
        detail.configure_normal(rules);
        for _ in 0..18 {
            detail.record_logic_visit();
        }
        detail.throttle_tail(0);
        assert_eq!(detail.frame_rate(), 18);
        assert_eq!(detail.minimum_frame_rate(), 15);
        apply_detail_floor(&mut detail, rules, true);
        assert_eq!(detail.minimum_frame_rate(), 25);
        apply_detail_floor(&mut detail, rules, false);
        assert_eq!(detail.minimum_frame_rate(), 20);
    }

    #[test]
    fn offline_scenario_pause_holds_radar_admission() {
        use crate::app::match_runtime::session::SessionMode;
        assert!(radar_ai_runs(false, SessionMode::Campaign, false));
        assert!(!radar_ai_runs(false, SessionMode::Campaign, true));
        assert!(radar_ai_runs(false, SessionMode::Lan, true));
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn a_transmission_refuses_eva_in_its_prelude_and_holds_it_through_the_clip() {
        let Some((_root, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let Some(mut audio) = AppAudioRuntime::with_sfx_output_for_test() else {
            return;
        };
        let definitions = crate::rules::retail_ini_fixture::retail_audio_definitions()
            .expect("retail audio definitions");
        let loaded_index = crate::rules::retail_ini_fixture::retail_audio_index();
        let index = loaded_index.map(|loaded| &loaded.index);
        let eva = Some(&**definitions.eva());
        let started = crate::util::time::Instant::now();
        let now = || 1_000 + u64::try_from(started.elapsed().as_millis()).unwrap();
        let step = |audio: &mut AppAudioRuntime, command| {
            apply_prelude_audio(command, audio, eva, index, Some(&assets), now());
        };
        let pump = |audio: &mut AppAudioRuntime| {
            let sfx = audio.sfx_player.as_mut().unwrap();
            sfx.set_paused(false, now());
            sfx.advance_voice_queue(definitions.eva(), &assets, index);
        };
        audio.sfx_player.as_mut().unwrap().set_volume(0.0);
        pump(&mut audio);

        step(&mut audio, RadarMovieCommand::Announce);
        let sfx = audio.sfx_player.as_mut().unwrap();
        assert_eq!(sfx.current_eva_event(), Some("EVA_INCOMINGTRANSMISSION"));
        assert!(!sfx.play_eva("EVA_UnitReady", None, definitions.eva(), &assets, index));
        while !prelude_inputs(&audio, eva).0 {
            assert!(
                started.elapsed().as_secs() < 15,
                "IncomingTransmission ends"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
            pump(&mut audio);
        }
        step(&mut audio, RadarMovieCommand::PrepareStreams);
        step(&mut audio, RadarMovieCommand::StartPlayback);
        let sfx = audio.sfx_player.as_mut().unwrap();
        assert!(sfx.play_eva("EVA_UnitReady", None, definitions.eva(), &assets, index));
        pump(&mut audio);
        assert_eq!(audio.sfx_player.as_ref().unwrap().current_eva_event(), None);

        audio.retire_movie_audio(now());
        pump(&mut audio);
        let sfx = audio.sfx_player.as_mut().unwrap();
        assert_eq!(sfx.current_eva_event(), Some("EVA_UNITREADY"));
        sfx.stop_all();
    }

}
