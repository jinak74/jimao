use crate::assets::asset_manager::AssetManager;
use crate::audio::arbiter::{AudioServiceClock, VolumeInterp};
use crate::audio::music::MusicPlayer;
use crate::audio::sfx::SfxPlayer;
use crate::audio::theme::{
    MusicOutputState, PreparedTrack, ThemeAction, ThemeAllowContext, ThemeGates, ThemeRuntime,
};
use crate::sim::trigger_runtime::ThemeRequest;

pub(crate) const fn derive_launcher_audio_available(
    audio_requested: bool,
    music_output_ready: bool,
    sfx_output_ready: bool,
) -> bool {
    audio_requested && (music_output_ready || sfx_output_ready)
}

trait ThemeMusicOutput {
    fn fade_stream_out(&mut self, wall_ms: u64);
    fn stop(&mut self);
    fn submit(&mut self, prepared: PreparedTrack) -> bool;
}

impl ThemeMusicOutput for MusicPlayer {
    fn fade_stream_out(&mut self, wall_ms: u64) {
        MusicPlayer::fade_stream_out(self, wall_ms);
    }

    fn stop(&mut self) {
        MusicPlayer::stop(self);
    }

    fn submit(&mut self, prepared: PreparedTrack) -> bool {
        MusicPlayer::submit(self, prepared)
    }
}

fn apply_theme_action_to_output(
    mut output: Option<&mut impl ThemeMusicOutput>,
    action: ThemeAction,
    wall_ms: u64,
) {
    if action.stop_output
        && let Some(output) = output.as_deref_mut()
    {
        output.stop();
    }
    if let Some(prepared) = action.start
        && let Some(output) = output.as_deref_mut()
        && !output.submit(prepared)
    {

        log::warn!("Physical music submission failed after Theme admission");
    }
    if action.fade_out
        && let Some(output) = output
    {
        output.fade_stream_out(wall_ms);
    }
}

pub(crate) struct AppAudioRuntime {
    pub(crate) master_groups: AudioMasterGroups,

    pub(crate) restore_muted: bool,

    pub(crate) theme: ThemeRuntime,

    pub(crate) service_clock: AudioServiceClock,

    pub(crate) music_player: Option<MusicPlayer>,

    pub(crate) sfx_player: Option<SfxPlayer>,

    pub(crate) launcher_audio_available: bool,

    pub(crate) theme_startup_suppressed: bool,
}

pub(crate) struct AudioMasterGroups {
    held: bool,

    modal_saved_target: i32,

    sounds_suspended: bool,
    sound_master: VolumeInterp,
    eva_master: VolumeInterp,
}
impl Default for AudioMasterGroups {
    fn default() -> Self {
        Self {
            held: false,
            modal_saved_target: 0x4000,
            sounds_suspended: false,
            sound_master: VolumeInterp::new(0x4000, 0),
            eva_master: VolumeInterp::new(0x4000, 0),
        }
    }
}

impl AppAudioRuntime {
    pub(crate) fn movie_mixer(&self) -> Option<&rodio::mixer::Mixer> {
        self.music_player
            .as_ref()
            .map(MusicPlayer::mixer)
            .or_else(|| self.sfx_player.as_ref().map(SfxPlayer::mixer))
    }

    pub(crate) fn prepare_movie_streams(&mut self, wall_ms: u64) {
        if let Some(music) = self.music_player.as_mut() {
            music.fade_stream_out(wall_ms);
        }
        if let Some(sfx) = self.sfx_player.as_mut() {
            sfx.fade_streams_out(wall_ms);
        }
    }

    pub(crate) fn movie_streams_ready(&self) -> bool {
        self.music_player
            .as_ref()
            .is_none_or(|music| music.state() != MusicOutputState::Ramping)
            && self
                .sfx_player
                .as_ref()
                .is_none_or(SfxPlayer::streams_settled)
    }

    pub(crate) fn set_movie_audio_held(&mut self, held: bool, wall_ms: u64) {
        if held == self.master_groups.held {
            return;
        }
        self.master_groups.held = held;
        let target = if held { 0x2000 } else { 0x4000 };
        self.master_groups.sound_master.set_target(target, wall_ms);
        self.master_groups.eva_master.set_target(target, wall_ms);
        if let Some(sfx) = self.sfx_player.as_mut() {
            sfx.set_movie_held(held, wall_ms);
        }
        if let Some(music) = self.music_player.as_mut() {
            music.set_movie_hold(held);
            if !held {
                music.restore_stream_volume(wall_ms);
            }
        }
        if !held && let Some(sfx) = self.sfx_player.as_mut() {
            sfx.restore_stream_volumes(wall_ms);
        }
    }

    pub(crate) fn set_movie_sounds_suspended(&mut self, suspended: bool, wall_ms: u64) {
        self.master_groups.sounds_suspended = suspended;
        if let Some(sfx) = self.sfx_player.as_mut() {
            sfx.set_movie_sounds_suspended(suspended, wall_ms);
        }
    }

    pub(crate) fn retire_movie_audio(&mut self, wall_ms: u64) {
        if self.master_groups.sounds_suspended {
            self.set_movie_sounds_suspended(false, wall_ms);
        }
        self.set_movie_audio_held(false, wall_ms);
    }

    pub(crate) fn movie_audio_released(&self) -> bool {
        !self.master_groups.held && !self.master_groups.sounds_suspended
    }

    pub(crate) fn enter_state_machine_pause(&mut self) {
        let groups = &mut self.master_groups;
        groups.modal_saved_target = groups.sound_master.target_value();
        groups.sound_master.set_target_immediate(0x4000);
    }

    pub(crate) fn exit_state_machine_pause(&mut self) {
        let groups = &mut self.master_groups;
        let saved = std::mem::replace(&mut groups.modal_saved_target, 0x4000);
        groups.sound_master.set_target_immediate(saved);
    }
    fn service_master_groups(&mut self, wall_ms: u64) {
        if let Some(music) = self.music_player.as_mut() {
            music.tick_stream_volume(wall_ms);
        }
        self.master_groups.sound_master.tick(wall_ms);
        self.master_groups.eva_master.tick(wall_ms);
        self.apply_output_scales();
    }
    fn apply_output_scales(&mut self) {
        let groups = &self.master_groups;
        if let Some(player) = self.sfx_player.as_mut() {
            player.set_master_groups(groups.sound_master.value(), groups.eva_master.value());
        }
    }

    pub(crate) fn set_sound_volume(&mut self, volume: f64) {
        if let Some(player) = self.sfx_player.as_mut() {
            player.set_sound_volume(volume);
        }
    }

    pub(crate) fn set_voice_volume(&mut self, volume: f64) {
        if let Some(player) = self.sfx_player.as_mut() {
            player.set_voice_volume(volume);
        }
    }

    pub(crate) fn mute_for_restore(&mut self, muted: bool, sound_volume: f64, voice_volume: f64) {
        if std::mem::replace(&mut self.restore_muted, muted) == muted {
            return;
        }
        self.set_sound_volume(if muted { 0.0 } else { sound_volume });
        self.set_voice_volume(if muted { 0.0 } else { voice_volume });
    }

    pub(crate) fn set_score_volume(&mut self, value: f32) {
        if let Some(player) = self.music_player.as_mut() {
            player.set_volume(f64::from(value));
        }
        self.theme.set_score_volume(value);
    }

    pub(crate) fn set_output_device(&mut self, saved: &str) {
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        {
            let choice = crate::audio::output_health::parse_choice(saved);
            if let Some(player) = self.music_player.as_mut() {
                player.set_output_choice(choice.clone());
            }
            if let Some(player) = self.sfx_player.as_mut() {
                player.set_output_choice(choice);
            }
        }
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let _ = saved;
    }
    fn theme_gates(&self) -> ThemeGates {
        ThemeGates {
            launcher_audio_available: self.launcher_audio_available,
            startup_suppressed: self.theme_startup_suppressed,
        }
    }

    fn music_output_state(&self) -> MusicOutputState {
        self.music_player
            .as_ref()
            .map_or(MusicOutputState::Unavailable, MusicPlayer::state)
    }

    fn apply_theme_action(&mut self, action: ThemeAction, wall_ms: u64) {
        apply_theme_action_to_output(self.music_player.as_mut(), action, wall_ms);
    }

    pub(crate) fn initialize_theme(&mut self, assets: &AssetManager) {
        let gates = self.theme_gates();
        self.theme.initialize_catalog(assets, gates);
    }

    pub(crate) fn maintain_main_menu_theme(&mut self, assets: &AssetManager, wall_ms: u64) {

        let gates = self.theme_gates();
        let physical = self.music_output_state();
        let action = self.theme.play_menu_theme(assets, gates, physical);
        self.apply_theme_action(action, wall_ms);
    }

    pub(crate) fn service_audio(
        &mut self,
        wall_ms: u64,
        paused: bool,
        assets: Option<&AssetManager>,
        catalog: Option<&crate::app::process_assets::ProcessAudioCatalog>,
        main: &mut crate::sim::rng::MainRngDraws,
    ) {
        self.service_audio_outputs(wall_ms, paused);
        let retained = main.clone();
        let mut draw_main =
            crate::audio::sfx::PlaybackDraws::new(move |low, high| retained.ranged(low, high));
        if !self.service_clock.admit(wall_ms) {
            return;
        }
        let Some(assets) = assets else {
            return;
        };
        if let (Some(sfx), Some(catalog)) = (self.sfx_player.as_mut(), catalog) {
            sfx.service_events(
                wall_ms,
                catalog.sounds(),
                catalog.eva(),
                assets,
                catalog.index(),
                &mut draw_main,
            );
        }
        self.service_theme(assets, wall_ms, &mut |low, high| main.ranged(low, high));
    }

    pub(crate) fn service_audio_outputs(&mut self, wall_ms: u64, paused: bool) {
        self.service_master_groups(wall_ms);
        if let Some(sfx) = self.sfx_player.as_mut() {
            sfx.set_paused(paused, wall_ms);
            sfx.service_device_outputs(wall_ms);
        }
    }

    fn service_theme(
        &mut self,
        assets: &AssetManager,
        wall_ms: u64,
        draw_main: &mut impl FnMut(i32, i32) -> i32,
    ) {
        let gates = self.theme_gates();
        let physical = self.music_output_state();
        if physical == MusicOutputState::Finished
            && let Some(output) = self.music_player.as_mut()
        {
            output.discard_finished();
        }
        let action = self.theme.update(assets, gates, physical, draw_main);
        self.apply_theme_action(action, wall_ms);
    }

    pub(crate) fn play_theme(&mut self, track: &str, assets: &AssetManager, wall_ms: u64) -> bool {
        let gates = self.theme_gates();
        let physical = self.music_output_state();
        let action = self.theme.play_track(track, assets, gates, physical);
        let logical_started = action.start.is_some();
        self.apply_theme_action(action, wall_ms);
        logical_started
    }

    pub(crate) fn play_ares_loading_theme<'a>(
        &mut self,
        names: impl IntoIterator<Item = Option<&'a str>>,
        assets: &AssetManager,
        wall_ms: u64,
    ) {
        let gates = self.theme_gates();
        let physical = self.music_output_state();
        let action = self
            .theme
            .play_ares_loading_theme(names, assets, gates, physical);
        self.apply_theme_action(action, wall_ms);
    }

    pub(crate) fn request_scenario_theme(
        &mut self,
        requested_section: Option<&str>,
        assets: &AssetManager,
        wall_ms: u64,
    ) {
        let gates = self.theme_gates();
        self.theme.initialize_catalog(assets, gates);
        let physical = self.music_output_state();
        let action = self
            .theme
            .request_scenario_theme(requested_section, assets, gates, physical);
        self.apply_theme_action(action, wall_ms);
    }

    pub(crate) fn restore_saved_theme(
        &mut self,
        saved: [i32; 2],
        in_game_music: bool,
        assets: &AssetManager,
        wall_ms: u64,
    ) {
        let gates = self.theme_gates();
        let physical = self.music_output_state();
        let output = &mut self.music_player;
        self.theme
            .restore_saved_slots(saved, in_game_music, assets, gates, physical, |action| {
                apply_theme_action_to_output(output.as_mut(), action, wall_ms);
                output
                    .as_ref()
                    .map_or(MusicOutputState::Unavailable, MusicPlayer::state)
            });
    }

    pub(crate) fn main_tick_theme(&mut self, in_game_music: bool, wall_ms: u64) {
        let gates = self.theme_gates();
        let physical = self.music_output_state();
        let action = self.theme.main_tick(in_game_music, gates, physical);
        self.apply_theme_action(action, wall_ms);
    }

    pub(crate) fn cancel_scenario_theme_request(&mut self) {
        self.theme.cancel_scenario_theme_request();
    }

    pub(crate) fn queue_theme(&mut self, request: &ThemeRequest, wall_ms: u64) {
        let index = match request {
            ThemeRequest::Name(track) => self.theme.from_name(track),
            ThemeRequest::Index(index) => *index,
        };
        let gates = self.theme_gates();
        let physical = self.music_output_state();
        let action = self.theme.queue_song(index, gates, physical);
        self.apply_theme_action(action, wall_ms);
    }

    pub(crate) fn enter_jol_lobby_music(&mut self, lobby_music: bool, wall_ms: u64) -> bool {
        let gates = self.theme_gates();
        let physical = self.music_output_state();
        let (action, saved_shuffle) = self.theme.enter_jol_lobby(lobby_music, gates, physical);
        self.apply_theme_action(action, wall_ms);
        saved_shuffle
    }

    pub(crate) fn apply_jol_lobby_music_rule(&mut self, lobby_music: bool, wall_ms: u64) {
        let gates = self.theme_gates();
        let physical = self.music_output_state();
        let action = self
            .theme
            .jol_lobby_music_rule(lobby_music, gates, physical);
        self.apply_theme_action(action, wall_ms);
    }

    pub(crate) fn leave_jol_lobby_music(&mut self, saved_shuffle: bool) {
        self.theme.leave_jol_lobby(saved_shuffle);
    }

    pub(crate) fn stop_theme(&mut self) {
        let gates = self.theme_gates();
        let physical = self.music_output_state();
        let action = self.theme.stop(gates, false, physical);

        debug_assert!(!action.fade_out && action.start.is_none());
        self.apply_theme_action(action, 0);
    }

    pub(crate) fn apply_scenario_exit_tick(
        &mut self,
        tick: &crate::app::match_runtime::scenario_exit::ScenarioExitTick,
        assets: Option<&AssetManager>,
        wall_ms: u64,
    ) {
        if tick.fade_sound_master {
            self.master_groups.sound_master.set_target(0, wall_ms);
            self.service_master_groups(wall_ms);
        }
        if tick.clear_sounds {
            if let Some(player) = self.sfx_player.as_mut() {
                player.stop_all();
            }
            self.restore_sound_master();
        }

        if let Some(crate::app::match_runtime::scenario_exit::ScenarioExitAudioAction::PlayTheme(
            theme,
        )) = &tick.after_cleanup
            && let Some(assets) = assets
        {
            let _ = self.play_theme(&theme, assets, wall_ms);
        }
    }

    pub(crate) fn fade_out_theme(&mut self, wall_ms: u64) {
        let gates = self.theme_gates();
        let physical = self.music_output_state();
        let action = self.theme.stop(gates, true, physical);
        self.apply_theme_action(action, wall_ms);
    }

    pub(crate) fn theme_still_playing(&mut self) -> bool {
        let (playing, action) = self.theme.still_playing(self.music_output_state());

        self.apply_theme_action(action, 0);
        playing
    }

    pub(crate) fn sound_master_moving(&self) -> bool {
        self.master_groups.sound_master.moving()
    }

    pub(crate) fn restore_sound_master(&mut self) {

        self.master_groups.modal_saved_target = 0x4000;
        self.master_groups.sound_master.set_target_immediate(0x4000);
        self.master_groups.sound_master.tick(0);
        self.apply_output_scales();
    }

    pub(crate) fn play_sound_selection(&mut self, index: i32, wall_ms: u64) {
        let gates = self.theme_gates();
        let physical = self.music_output_state();
        let action = self.theme.play_selection(index, gates, physical);
        self.apply_theme_action(action, wall_ms);
    }
    pub(crate) fn stop_sound_selection(&mut self, wall_ms: u64) {
        let gates = self.theme_gates();
        let physical = self.music_output_state();
        let action = self.theme.stop_selection(gates, physical);
        self.apply_theme_action(action, wall_ms);
    }

    pub(crate) fn queue_then_stop_score_zero(&mut self, wall_ms: u64) {
        let gates = self.theme_gates();
        let physical = self.music_output_state();
        let action = self.theme.queue_then_stop_score_zero(gates, physical);
        self.apply_theme_action(action, wall_ms);
    }
}

pub(crate) fn bind_match_eva_context(
    sim_runtime: &crate::app::match_runtime::sim_host::SimHost,
    audio: &mut AppAudioRuntime,
) {
    if let (Some(runtime), Some(sfx)) = (sim_runtime.runtime(), audio.sfx_player.as_mut()) {
        sfx.set_eva_side(
            runtime.simulation.session().scenario_side(),
            &runtime.resources.rules,
        );
    }
}

pub(crate) fn bind_match_theme_context(
    match_state: &crate::app::match_runtime::state::MatchState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    audio: &mut AppAudioRuntime,
) {
    if let Some(assets) = process_assets.manager() {
        audio.initialize_theme(assets);
    }
    let Some(runtime) = match_state.sim_runtime.runtime() else {
        return;
    };
    let simulation = &runtime.simulation;
    let local_side = match_state.local_player_owner().and_then(|owner| {
        crate::sim::house_state::house_state_for_owner(
            simulation.houses(),
            owner,
            simulation.interner(),
        )
        .map(|house| i32::from(house.side_index()))
    });
    audio.theme.begin_scenario(
        ThemeAllowContext {
            local_side,
            campaign_scenario: simulation.session().campaign_mission_counter(),
        },
        |name| {
            runtime
                .resources
                .rules
                .side_index(name)
                .map(|index| i32::from(index.0))
        },
    );
}

#[cfg(test)]
impl AppAudioRuntime {

    pub(crate) fn with_sfx_output_for_test() -> Option<Self> {
        let Some(sfx_player) = SfxPlayer::new() else {
            eprintln!("SKIPPED: no audio output device");
            return None;
        };
        Some(Self {
            theme: ThemeRuntime::default(),
            service_clock: AudioServiceClock::default(),
            music_player: None,
            sfx_player: Some(sfx_player),
            launcher_audio_available: true,
            theme_startup_suppressed: false,
            master_groups: Default::default(),
            restore_muted: false,
        })
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[derive(Debug, PartialEq)]
    enum OutputCall {
        FadeOut(u64),
        Stop,
        Submit(String),
    }

    struct FakeOutput {
        calls: Vec<OutputCall>,
        submit_succeeds: bool,
    }

    impl ThemeMusicOutput for FakeOutput {
        fn fade_stream_out(&mut self, wall_ms: u64) {
            self.calls.push(OutputCall::FadeOut(wall_ms));
        }

        fn stop(&mut self) {
            self.calls.push(OutputCall::Stop);
        }

        fn submit(&mut self, prepared: PreparedTrack) -> bool {
            self.calls.push(OutputCall::Submit(prepared.stem));
            self.submit_succeeds
        }
    }

    fn empty_assets(label: &str) -> AssetManager {
        let dir = std::env::temp_dir().join(format!(
            "jimao-audio-runtime-{}-{label}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).expect("test asset dir");
        AssetManager::from_loose_root_for_test(&dir)
    }

    #[test]
    fn common_audio_service_owns_the_gate_without_an_output_device() {
        let assets = empty_assets("poll-gate");
        let mut runtime = AppAudioRuntime {
            theme: ThemeRuntime::default(),
            service_clock: AudioServiceClock::default(),
            music_player: None,
            sfx_player: None,
            launcher_audio_available: true,
            theme_startup_suppressed: false,
            master_groups: Default::default(),
            restore_muted: false,
        };
        let frontend = crate::sim::rng::MainRng::new(1);
        let mut main = crate::app::state::process_main_draws(&frontend);
        runtime.service_audio(100, false, Some(&assets), None, &mut main);
        assert!(!runtime.service_clock.admit(100));
        runtime.service_audio(133, false, Some(&assets), None, &mut main);
        assert!(
            runtime.service_clock.admit(134),
            "the denied call did not reset the gate"
        );
    }

    #[test]
    fn defeat_audio_cleanup_preserves_theme_until_the_next_destination_requests_one() {
        use crate::app::match_runtime::scenario_exit::{
            ScenarioExitCascade, ScenarioExitDestination,
        };
        let root =
            std::env::temp_dir().join(format!("jimao-defeat-theme-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("thememd.ini"),
            "[Themes]\n0=Battle\n1=INTRO\n2=SCORE\n[Battle]\nSound=Battle\n[INTRO]\nSound=Drok\nNormal=no\n[SCORE]\nSound=ScoreX\nNormal=no\n",
        )
        .unwrap();

        std::fs::write(
            root.join("Battle.wav"),
            b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0\x22\x56\0\0\x88\x58\x01\0\x04\0\x10\0data\x04\0\0\0\0\0\0\0",
        )
        .unwrap();
        let assets = AssetManager::from_loose_root_for_test(&root);
        let mut runtime = AppAudioRuntime {
            theme: ThemeRuntime::default(),
            service_clock: AudioServiceClock::default(),
            music_player: None,
            sfx_player: None,
            launcher_audio_available: true,
            theme_startup_suppressed: false,
            master_groups: Default::default(),
            restore_muted: false,
        };
        runtime.initialize_theme(&assets);

        let gates = runtime.theme_gates();
        runtime.theme.restore_saved_slots(
            [0, -1],
            true,
            &assets,
            gates,
            MusicOutputState::Idle,
            |_| MusicOutputState::Playing,
        );
        assert_eq!(runtime.theme.slots().active, 0);
        let before = runtime.theme.saved_slots();
        assert_eq!(before, [0, -1]);
        let mut exit = ScenarioExitCascade::start(0, ScenarioExitDestination::CampaignDefeat);
        runtime.apply_scenario_exit_tick(&exit.tick(0, false, false), Some(&assets), 0);
        let moving = runtime.sound_master_moving();
        runtime.apply_scenario_exit_tick(&exit.tick(500, moving, false), Some(&assets), 500);

        assert_eq!(runtime.master_groups.sound_master.value(), 0x2000);
        assert_eq!(runtime.theme.saved_slots(), before);
        let moving = runtime.sound_master_moving();
        runtime.apply_scenario_exit_tick(&exit.tick(1_000, moving, false), Some(&assets), 1_000);
        assert_eq!(runtime.master_groups.sound_master.value(), 0x4000);
        assert_eq!(
            runtime.theme.saved_slots(),
            before,
            "GameExit cleanup preserves Theme"
        );
        runtime.maintain_main_menu_theme(&assets, 1_001);
        assert_eq!(
            runtime.theme.current_song(),
            1,
            "PrepareSession selects INTRO on shell return"
        );
        let mut score = ScenarioExitCascade::start(
            2_000,
            ScenarioExitDestination::Score {
                title: String::new(),
                detail: String::new(),
                model: crate::ui::score_shell::ScoreScreenModel::default(),
            },
        );
        runtime.apply_scenario_exit_tick(&score.tick(3_000, false, false), Some(&assets), 3_000);
        runtime.apply_scenario_exit_tick(&score.tick(3_000, false, false), Some(&assets), 3_000);
        assert_eq!(
            runtime.theme.current_song(),
            2,
            "score explicitly selects SCORE"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_quit_fade_lasts_the_theme_ramp_at_a_low_score_volume() {
        let (mut music, _output) = MusicPlayer::offline_for_test();
        assert!(music.submit(PreparedTrack::decoded(
            "Silence".into(),
            vec![0.0; 22_050 * 2 * 10],
            22_050,
        )));
        let root = std::env::temp_dir().join(format!("jimao-quit-fade-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("thememd.ini"),
            "[Themes]\n0=Battle\n[Battle]\nSound=Battle\n",
        )
        .unwrap();

        std::fs::write(
            root.join("Battle.wav"),
            b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0\x22\x56\0\0\x88\x58\x01\0\x04\0\x10\0data\x04\0\0\0\0\0\0\0",
        )
        .unwrap();
        let assets = AssetManager::from_loose_root_for_test(&root);
        let mut runtime = AppAudioRuntime {
            theme: ThemeRuntime::default(),
            service_clock: AudioServiceClock::default(),
            music_player: Some(music),
            sfx_player: None,
            launcher_audio_available: true,
            theme_startup_suppressed: false,
            master_groups: Default::default(),
            restore_muted: false,
        };
        runtime.initialize_theme(&assets);
        let gates = runtime.theme_gates();
        runtime.theme.restore_saved_slots(
            [0, -1],
            true,
            &assets,
            gates,
            MusicOutputState::Idle,
            |_| MusicOutputState::Playing,
        );
        assert_eq!(runtime.theme.slots().active, 0);
        runtime.set_score_volume(0.4);
        runtime.fade_out_theme(0);
        runtime.service_master_groups(500);
        assert!(runtime.theme_still_playing(), "the ramp is half done");
        runtime.service_master_groups(1_001);
        assert!(!runtime.theme_still_playing());
        assert_eq!(runtime.music_output_state(), MusicOutputState::Idle);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn movie_hold_halves_both_masters_and_only_a_taken_hold_restores_streams() {
        let (music, _output) = MusicPlayer::offline_for_test();
        let mut runtime = AppAudioRuntime {
            theme: ThemeRuntime::default(),
            service_clock: AudioServiceClock::default(),
            music_player: Some(music),
            sfx_player: None,
            launcher_audio_available: false,
            theme_startup_suppressed: false,
            master_groups: Default::default(),
            restore_muted: false,
        };
        let stream_target = |runtime: &AppAudioRuntime| {
            runtime
                .music_player
                .as_ref()
                .expect("offline music output")
                .stream_volume_target()
        };
        runtime.prepare_movie_streams(0);
        assert!(runtime.movie_streams_ready(), "no stream is playing");
        runtime.retire_movie_audio(50);
        assert_eq!(stream_target(&runtime), 0);
        runtime.set_movie_audio_held(true, 100);
        let groups = &runtime.master_groups;
        assert_eq!(groups.sound_master.target_value(), 0x2000);
        assert_eq!(groups.eva_master.target_value(), 0x2000);
        assert_eq!(stream_target(&runtime), 0);
        runtime.retire_movie_audio(300);
        let groups = &runtime.master_groups;
        assert_eq!(groups.sound_master.target_value(), 0x4000);
        assert_eq!(groups.eva_master.target_value(), 0x4000);
        assert_eq!(stream_target(&runtime), 0x4000);
    }

    #[test]
    fn in_game_modal_restores_full_effects_volume_until_it_closes() {
        let mut runtime = AppAudioRuntime {
            theme: ThemeRuntime::default(),
            service_clock: AudioServiceClock::default(),
            music_player: None,
            sfx_player: None,
            launcher_audio_available: false,
            theme_startup_suppressed: false,
            master_groups: Default::default(),
            restore_muted: false,
        };
        runtime.set_movie_audio_held(true, 0);
        runtime.service_master_groups(100);
        assert!(runtime.sound_master_moving());
        runtime.enter_state_machine_pause();
        runtime.service_master_groups(110);
        assert_eq!(runtime.master_groups.sound_master.value(), 0x4000);
        runtime.exit_state_machine_pause();
        runtime.service_master_groups(120);
        assert_eq!(runtime.master_groups.sound_master.value(), 0x2000);
        assert_eq!(runtime.master_groups.modal_saved_target, 0x4000);

        runtime.enter_state_machine_pause();
        runtime.retire_movie_audio(130);
        runtime.restore_sound_master();
        runtime.exit_state_machine_pause();
        runtime.service_master_groups(140);
        assert_eq!(runtime.master_groups.sound_master.value(), 0x4000);
    }

    #[test]
    fn post_admission_output_failure_cannot_rewrite_theme_state() {
        let theme = ThemeRuntime::default();
        let before = format!("{:?}", theme);
        let action = ThemeAction {
            stop_output: true,
            fade_out: true,
            start: Some(PreparedTrack::decoded(
                "Drok".into(),
                vec![0.0, 0.0],
                22_050,
            )),
        };
        let mut output = FakeOutput {
            calls: Vec::new(),
            submit_succeeds: false,
        };

        apply_theme_action_to_output(Some(&mut output), action, 7);

        assert_eq!(
            output.calls,
            vec![
                OutputCall::Stop,
                OutputCall::Submit("Drok".into()),
                OutputCall::FadeOut(7),
            ]
        );
        assert_eq!(format!("{:?}", theme), before);
    }
}
