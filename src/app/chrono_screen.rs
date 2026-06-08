use crate::audio::arbiter::HandleOwner;
use crate::audio::sfx::{SfxPlayer, SpatialGain};
use crate::render::chrono_screen::{ChronoScreenDraw, ChronoScreenRenderer};
use crate::rules::sound_ini::SoundRegistry;
use crate::sim::superweapon::chrono_screen::ChronoScreenCommand;

const HANDLE: HandleOwner = HandleOwner::Global(0x00A9F9B8);

#[derive(Default)]
pub(crate) struct ChronoScreenPresentation {
    renderer: Option<ChronoScreenRenderer>,

    capture_prior: bool,
    capture_destination: bool,
    draw: Option<ChronoScreenDraw>,
}

impl ChronoScreenPresentation {

    pub(crate) fn overrides_tactical_draw(&self) -> bool {
        self.draw.is_some()
    }

    pub(crate) fn active(&self) -> bool {
        self.draw.is_some() || self.capture_prior || self.capture_destination
    }

    pub(crate) fn before_frame(
        &mut self,
        gpu: &crate::render::gpu::GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::Texture,
        tactical: [u32; 4],
    ) {
        if !self.capture_prior {
            return;
        }
        if source.width() <= 1
            || source.height() <= 32
            || source.width() < tactical[0].saturating_add(tactical[2])
        {

            return;
        }
        self.renderer = Some(ChronoScreenRenderer::new(gpu, source, tactical));
        self.renderer.as_ref().unwrap().capture(encoder, source);
        self.capture_prior = false;
    }

    pub(crate) fn draw_tactical(
        &mut self,
        gpu: &crate::render::gpu::GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        source: &wgpu::Texture,
        tactical: [u32; 4],
        bar_rows: Option<u32>,
    ) {
        let Some(draw) = self.draw else {
            return;
        };
        if self.capture_prior
            || self.capture_destination
            || self
                .renderer
                .as_ref()
                .is_none_or(|renderer| !renderer.matches(source, tactical))
        {

            self.renderer = Some(ChronoScreenRenderer::new(gpu, source, tactical));
            self.renderer.as_ref().unwrap().capture(encoder, source);
            self.capture_prior = false;
            self.capture_destination = false;
        }
        self.renderer
            .as_ref()
            .unwrap()
            .draw(gpu, encoder, source, draw, tactical, bar_rows);
        if matches!(draw, ChronoScreenDraw::Restore) {
            self.draw = None;
            self.renderer = None;
        }
    }
}

type Cue<'a> = Option<(&'a str, &'a SoundRegistry)>;

fn cue_name(
    sim_runtime: &crate::app::match_runtime::sim_host::SimHost,
    returning: bool,
) -> Option<String> {
    sim_runtime
        .runtime()
        .and_then(|runtime| {
            let general = &runtime.resources.rules.general;
            if returning {
                general.time_warp_in_sound()
            } else {
                general.time_warp_out_sound()
            }
        })
        .map(str::to_owned)
}

fn play_cue(sfx: &mut SfxPlayer, cue: Cue<'_>) {
    if let Some((sound, sounds)) = cue {

        sfx.play_animation_sound_spatial(HANDLE, sound, SpatialGain::CENTRED_FULL, sounds);
    }
}

fn start_audio(sfx: &mut SfxPlayer, cue: Cue<'_>) {
    sfx.clear_sound_pool();
    sfx.stop_eva(true);
    sfx.set_voc_enabled(true);
    sfx.set_chrono_screen_active(true);
    play_cue(sfx, cue);
    sfx.set_voc_enabled(false);
    sfx.suspend_eva();
}

fn capture_destination_audio(sfx: &mut SfxPlayer, cue: Cue<'_>) {
    sfx.set_voc_enabled(true);
    sfx.release_animation_sound(HANDLE);
    play_cue(sfx, cue);
    sfx.set_voc_enabled(false);
}

fn finish_audio(sfx: &mut SfxPlayer) {
    sfx.release_animation_sound(HANDLE);
    sfx.stop_animation_sound(HANDLE);
    sfx.set_voc_enabled(true);
    sfx.resume_eva();
    sfx.set_chrono_screen_active(false);
}

pub(crate) fn apply(
    screen: &crate::ui::game_screen::GameScreen,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    audio: &mut crate::app::audio_runtime::AppAudioRuntime,
    command: ChronoScreenCommand,
) {
    let wall_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    match command {
        ChronoScreenCommand::Start => {
            let screen = &mut match_state.match_presentation.chrono_screen;
            screen.renderer = None;
            screen.capture_prior = true;
            screen.capture_destination = false;
            screen.draw = None;
            let cue = cue_name(&match_state.sim_runtime, false);
            if let Some(sfx) = audio.sfx_player.as_mut() {
                let sounds = process_assets.audio_catalog().map(|c| c.sounds());
                start_audio(sfx, cue.as_deref().zip(sounds));
            }
        }
        ChronoScreenCommand::Draw { step, duration } => {
            match_state.match_presentation.chrono_screen.draw =
                Some(ChronoScreenDraw::Warp { step, duration });
        }
        ChronoScreenCommand::White => {
            match_state.match_presentation.chrono_screen.draw = Some(ChronoScreenDraw::White);
        }
        ChronoScreenCommand::Pause => {}
        ChronoScreenCommand::CaptureDestination => {
            match_state
                .match_presentation
                .chrono_screen
                .capture_destination = true;
            let cue = cue_name(&match_state.sim_runtime, true);
            if let Some(sfx) = audio.sfx_player.as_mut() {
                let sounds = process_assets.audio_catalog().map(|c| c.sounds());
                capture_destination_audio(sfx, cue.as_deref().zip(sounds));
            }
        }
        ChronoScreenCommand::Finish => {
            if let Some(sfx) = audio.sfx_player.as_mut() {
                finish_audio(sfx);
            }
            if !match_state.elapsed_clock_paused(screen) {
                match_state.scenario_elapsed_clock.resume(wall_ms);
            }
            match_state.match_presentation.chrono_screen.draw = Some(ChronoScreenDraw::Restore);
        }
    }
}

pub(crate) fn retire(
    screen: &crate::ui::game_screen::GameScreen,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    audio: &mut crate::app::audio_runtime::AppAudioRuntime,
    wall_ms: u64,
) {
    match_state.match_presentation.chrono_screen = Default::default();
    if let Some(sfx) = audio.sfx_player.as_mut() {
        sfx.stop_animation_sound(HANDLE);
        sfx.set_voc_enabled(true);
        sfx.set_chrono_screen_active(false);
    }
    if !match_state.elapsed_clock_paused(screen) {
        match_state.scenario_elapsed_clock.resume(wall_ms);
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use crate::app::audio_runtime::AppAudioRuntime;
    use crate::app::radar_movie::{apply_prelude_audio, prelude_inputs};
    use crate::render::radar::anim::RadarMovieCommand;

    #[test]
    fn chrono_screen_keeps_eva_shut_through_a_transmission_until_it_finishes() {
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
        let sfx = audio.sfx_player.as_mut().unwrap();
        sfx.set_volume(0.0);
        sfx.set_paused(false, 1_000);

        apply_prelude_audio(
            RadarMovieCommand::Announce,
            &mut audio,
            eva,
            index,
            Some(&assets),
            1_000,
        );
        let sfx = audio.sfx_player.as_mut().unwrap();
        assert_eq!(sfx.current_eva_event(), Some("EVA_INCOMINGTRANSMISSION"));
        start_audio(sfx, None);
        assert_eq!(sfx.current_eva_event(), None);
        assert!(prelude_inputs(&audio, eva).0);

        apply_prelude_audio(
            RadarMovieCommand::StartPlayback,
            &mut audio,
            eva,
            index,
            Some(&assets),
            1_000,
        );
        let sfx = audio.sfx_player.as_mut().unwrap();
        assert!(!sfx.play_eva("EVA_UnitReady", None, definitions.eva(), &assets, index));
        finish_audio(sfx);
        assert!(sfx.play_eva("EVA_UnitReady", None, definitions.eva(), &assets, index));
        sfx.stop_all();
    }
}
