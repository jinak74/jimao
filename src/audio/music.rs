use std::num::NonZero;
use std::sync::mpsc::{Receiver, SyncSender};
use std::time::Duration;

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
use rodio::{DeviceSinkBuilder, MixerDeviceSink};
use rodio::{Player, Source};

use crate::audio::arbiter::{VolumeInterp, combine_linear};
use crate::audio::sfx::native_volume_amplitude;
use crate::audio::theme::{MusicOutputState, PreparedTrack};
use crate::rules::sound_ini::VOLUME_SCALE;
use crate::util::native_x87::X87Chop53;

pub const DEFAULT_SCORE_VOLUME: f64 = 0.4;

fn effective_music_volume(score_volume: f64, own_linear: i32, focus_output_scale: f64) -> f32 {
    let score = X87Chop53::ftol_f64_low_masked(score_volume * f64::from(VOLUME_SCALE));
    native_volume_amplitude(combine_linear(own_linear, score)) * focus_output_scale as f32
}

const SPAN_SAMPLES: usize = 32_768;

const STEREO: NonZero<u16> = NonZero::new(2).unwrap();

#[cfg(not(any(
    test,
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
)))]
type MusicOutput = MixerDeviceSink;

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
type MusicOutput = crate::audio::web_output::WebAudioSink;

#[cfg(test)]
enum MusicOutput {
    Device(MixerDeviceSink),
    Offline(rodio::mixer::Mixer),
}

#[cfg(test)]
impl MusicOutput {
    fn mixer(&self) -> &rodio::mixer::Mixer {
        match self {
            Self::Device(device) => device.mixer(),
            Self::Offline(mixer) => mixer,
        }
    }
}

struct MusicStream {
    track: PreparedTrack,
    sample_rate: NonZero<u32>,

    handback: SyncSender<PreparedTrack>,
}

impl Drop for MusicStream {
    fn drop(&mut self) {
        if self.track.exhausted() {
            return;
        }

        let rest = std::mem::replace(
            &mut self.track,
            PreparedTrack::decoded(String::new(), Vec::new(), self.sample_rate.get()),
        );
        let _ = self.handback.try_send(rest);
    }
}

impl Iterator for MusicStream {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        self.track.next()
    }
}

impl Source for MusicStream {
    fn current_span_len(&self) -> Option<usize> {

        Some(if self.track.exhausted() {
            0
        } else {
            SPAN_SAMPLES
        })
    }

    fn channels(&self) -> NonZero<u16> {
        STEREO
    }

    fn sample_rate(&self) -> NonZero<u32> {
        self.sample_rate
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

pub struct MusicPlayer {

    _device: MusicOutput,

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    health: crate::audio::output_health::OutputHealth,

    track_cut: bool,
    current_player: Option<Player>,

    #[cfg_attr(
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
        allow(dead_code, reason = "the browser output never moves")
    )]
    carried: Option<Receiver<PreparedTrack>>,
    volume: f64,

    own: VolumeInterp,
    focus_output_scale: f64,

    held: bool,
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn open_music_sink(
    health: &crate::audio::output_health::OutputHealth,
    device: Option<rodio::cpal::Device>,
) -> Result<MixerDeviceSink, rodio::DeviceSinkError> {

    let mut sink = device
        .ok_or(rodio::DeviceSinkError::NoDevice)
        .and_then(DeviceSinkBuilder::from_device)
        .and_then(|builder| {
            builder
                .with_error_callback(health.callback("Music"))
                .open_sink_or_fallback()
        })
        .or_else(|_| DeviceSinkBuilder::open_default_sink())?;

    sink.log_on_drop(false);
    Ok(sink)
}

impl MusicPlayer {

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    fn reopen_lost_output(&mut self, now_ms: u64) {
        if !self.health.reopen_due(now_ms) {
            return;
        }
        let (health, target) =
            crate::audio::output_health::OutputHealth::for_choice(self.health.choice());
        let Ok(device) = open_music_sink(&health, target) else {
            return;
        };
        log::info!("Music output reopened");
        #[cfg(test)]
        let device = MusicOutput::Device(device);
        self.move_to(device);
        self.health = health;
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    pub(crate) fn set_output_choice(&mut self, choice: Option<rodio::cpal::DeviceId>) {
        self.health.set_choice(choice);
    }

    #[cfg_attr(
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
        expect(dead_code, reason = "the browser output never moves")
    )]
    fn move_to(&mut self, device: MusicOutput) {
        let old_player = self.current_player.take();
        drop(std::mem::replace(&mut self._device, device));

        let had_song = old_player.is_some();
        drop(old_player);
        if !had_song {
            return;
        }
        match self.carried.take().and_then(|rest| rest.try_recv().ok()) {
            Some(rest) => {
                self.start(rest);
                if self.held
                    && let Some(player) = self.current_player.as_ref()
                {
                    player.pause();
                }
            }
            None => {
                self.current_player = Some(Player::connect_new(self._device.mixer()));
                self.cut_track();
            }
        }
    }

    fn cut_track(&mut self) {
        if let Some(player) = self.current_player.as_ref() {
            player.stop();
            self.track_cut = true;
        }
    }

    pub fn new() -> Option<Self> {
        Self::on_output("")
    }

    pub fn on_output(saved: &str) -> Option<Self> {
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let (health, target) = crate::audio::output_health::OutputHealth::for_choice(
            crate::audio::output_health::parse_choice(saved),
        );
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let _ = saved;
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let device = open_music_sink(&health, target)
            .map_err(|error| log::error!("Failed to initialize music audio: {error}"))
            .ok()?;
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let device = crate::audio::web_output::WebAudioSink::open()
            .map_err(|error| log::error!("Failed to initialize music audio: {error:?}"))
            .ok()?;
        #[cfg(test)]
        let device = MusicOutput::Device(device);
        #[cfg_attr(
            all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
            expect(unused_mut, reason = "the browser build sets no output health")
        )]
        let mut player = Self::with_output(device);
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        {
            player.health = health;
        }
        Some(player)
    }

    fn with_output(device: MusicOutput) -> Self {
        Self {
            _device: device,
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            health: Default::default(),
            track_cut: false,
            current_player: None,
            carried: None,
            volume: DEFAULT_SCORE_VOLUME,
            own: VolumeInterp::new(VOLUME_SCALE, 0),
            focus_output_scale: 1.0,
            held: false,
        }
    }

    #[cfg(test)]
    pub(crate) fn offline_for_test() -> (Self, rodio::mixer::MixerSource) {
        let (mixer, source) = rodio::mixer::mixer(STEREO, NonZero::new(22_050).unwrap());
        (Self::with_output(MusicOutput::Offline(mixer)), source)
    }

    pub(crate) fn state(&self) -> MusicOutputState {
        if self.held {
            return MusicOutputState::Held;
        }
        match self.current_player.as_ref() {
            Some(player) if player.empty() || self.track_cut => MusicOutputState::Finished,
            Some(_) if self.own.moving() => MusicOutputState::Ramping,
            Some(_) => MusicOutputState::Playing,
            None => MusicOutputState::Idle,
        }
    }

    pub(crate) fn submit(&mut self, prepared: PreparedTrack) -> bool {
        if self.held {
            return false;
        }
        if NonZero::new(prepared.sample_rate).is_none() {
            return false;
        }
        if let Some(player) = self.current_player.take() {
            player.stop();
        }

        self.own.set_target_immediate(VOLUME_SCALE);
        self.own.tick(0);
        log::info!("Playing prepared music track: {}", prepared.stem);
        self.start(prepared);
        true
    }

    fn start(&mut self, track: PreparedTrack) {
        let Some(sample_rate) = NonZero::new(track.sample_rate) else {
            return;
        };
        self.track_cut = false;
        let (handback, carried) = std::sync::mpsc::sync_channel(1);
        let player = Player::connect_new(self._device.mixer());
        player.set_volume(self.effective_volume());
        player.append(MusicStream {
            track,
            sample_rate,
            handback,
        });
        self.current_player = Some(player);
        self.carried = Some(carried);
    }

    pub fn stop(&mut self) {
        if self.held {
            return;
        }
        if let Some(player) = self.current_player.take() {
            player.stop();
        }
        self.carried = None;
    }

    pub fn set_movie_hold(&mut self, held: bool) {
        self.held = held;
        if let Some(player) = self.current_player.as_ref() {
            if held {
                player.pause();
            } else {
                player.play();
            }
        }
    }

    pub fn mixer(&self) -> &rodio::mixer::Mixer {
        self._device.mixer()
    }

    pub(crate) fn discard_finished(&mut self) {
        if self.state() == MusicOutputState::Finished {
            self.current_player = None;
            self.carried = None;
        }
    }

    pub fn set_volume(&mut self, volume: f64) {
        self.volume = volume.clamp(0.0, 1.0);
        self.apply_effective_volume();
    }

    pub(crate) fn fade_stream_out(&mut self, now_ms: u64) {
        self.own.set_target(0, now_ms);
    }

    pub(crate) fn restore_stream_volume(&mut self, now_ms: u64) {
        self.own.set_target(VOLUME_SCALE, now_ms);
    }

    #[cfg(test)]
    pub(crate) fn stream_volume_target(&self) -> i32 {
        self.own.target_value()
    }

    pub(crate) fn tick_stream_volume(&mut self, now_ms: u64) {
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        self.reopen_lost_output(now_ms);
        if self.own.tick(now_ms) {
            self.apply_effective_volume();
        }
    }

    pub fn set_focus_output_active(&mut self, active: bool) {
        self.focus_output_scale = if active { 1.0 } else { 0.0 };
        self.apply_effective_volume();
    }

    fn effective_volume(&self) -> f32 {
        effective_music_volume(self.volume, self.own.value(), self.focus_output_scale)
    }

    fn apply_effective_volume(&self) {
        if let Some(player) = self.current_player.as_ref() {
            player.set_volume(self.effective_volume());
        }
    }
}

#[cfg(all(test, tests_audio))]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::assets::mix_archive::SharedBytes;

    fn db(amplitude: f32) -> f64 {
        20.0 * f64::from(amplitude).log10()
    }

    #[test]
    fn score_volume_goes_through_the_directsound_table() {
        let default = effective_music_volume(0.4, VOLUME_SCALE, 1.0);
        assert!((db(default) - -13.58).abs() < 0.01, "{}", db(default));
        assert_eq!(effective_music_volume(1.0, VOLUME_SCALE, 1.0), 1.0);

        let half = effective_music_volume(1.0, VOLUME_SCALE / 2, 1.0);
        assert!((db(half) - -10.0).abs() < 0.01, "{}", db(half));
        assert_eq!(effective_music_volume(0.4, VOLUME_SCALE, 0.0), 0.0);
    }

    #[test]
    fn a_new_file_resets_the_interp_every_fade_shares() {
        let (mut player, _output) = MusicPlayer::offline_for_test();
        player.fade_stream_out(0);
        player.tick_stream_volume(1_001);
        assert_eq!(player.own.value(), 0);
        assert!(player.submit(PreparedTrack::decoded(
            "Silence".into(),
            vec![0.0; 22_050 * 2 * 10],
            22_050,
        )));
        assert_eq!(player.own.value(), VOLUME_SCALE);
        assert_eq!(player.state(), MusicOutputState::Playing);
        player.fade_stream_out(1_001);
        assert_eq!(player.state(), MusicOutputState::Ramping);
        player.tick_stream_volume(1_501);
        assert_eq!(player.own.value(), VOLUME_SCALE / 2);
        player.tick_stream_volume(2_002);
        assert_eq!(player.state(), MusicOutputState::Playing);
    }

    #[test]
    fn a_moved_output_goes_on_with_the_song_where_it_was() {
        let (mut player, mut old_output) = MusicPlayer::offline_for_test();
        player.set_volume(1.0);
        let song: Vec<f32> = (1..=4_000).map(|i| i as f32 / 8_192.0).collect();
        assert!(player.submit(PreparedTrack::decoded("Song".into(), song.clone(), 22_050)));
        let heard = old_output
            .by_ref()
            .take(1_000)
            .filter(|sample| *sample != 0.0)
            .count();
        assert!(heard > 0);
        drop(old_output);
        let (mixer, mut new_output) = rodio::mixer::mixer(STEREO, NonZero::new(22_050).unwrap());
        player.move_to(MusicOutput::Offline(mixer));
        assert_eq!(player.state(), MusicOutputState::Playing);
        let resumed = new_output
            .by_ref()
            .take(1_000)
            .find(|sample| *sample != 0.0)
            .expect("the song plays on");

        let at = song.iter().position(|sample| *sample == resumed);
        assert!(
            at.is_some_and(|at| (heard..heard + 64).contains(&at)),
            "resumed at {at:?}, heard {heard}"
        );
    }

    #[test]
    fn a_track_cut_by_a_lost_device_reads_as_finished_until_the_next_one() {
        let (mut player, _output) = MusicPlayer::offline_for_test();
        let silence = || PreparedTrack::decoded("Silence".into(), vec![0.0; 44_100], 22_050);
        assert!(player.submit(silence()));
        player.cut_track();
        assert_eq!(player.state(), MusicOutputState::Finished);
        assert!(player.submit(silence()));
        assert_eq!(player.state(), MusicOutputState::Playing);
    }

    #[test]
    fn a_held_stream_refuses_stop_and_play_until_released() {
        let (mut player, _output) = MusicPlayer::offline_for_test();
        let silence = || PreparedTrack::decoded("Silence".into(), vec![0.0; 44_100], 22_050);
        assert!(player.submit(silence()));
        player.set_movie_hold(true);
        assert_eq!(player.state(), MusicOutputState::Held);
        player.stop();
        assert!(!player.submit(silence()));
        player.set_movie_hold(false);
        assert_eq!(player.state(), MusicOutputState::Playing);
    }

    #[test]
    fn a_streamed_song_empties_its_player_after_the_last_sample() {

        let pcm: Vec<u8> = (0..4_104u32).map(|i| (i % 251) as u8).collect();
        let mut file =
            b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0\x22\x56\0\0\0\0\0\0\x04\0\x10\0data"
                .to_vec();
        file.extend((pcm.len() as u32).to_le_bytes());
        file.extend(&pcm);
        let file = SharedBytes::from(Arc::<[u8]>::from(file));
        let track = PreparedTrack::streamed("Song", &file).expect("PCM song streams");
        let (player, mut output) = Player::new();
        player.append(MusicStream {
            track,
            sample_rate: NonZero::new(22_050).unwrap(),
            handback: std::sync::mpsc::sync_channel(1).0,
        });
        for _ in 0..pcm.len() / 2 {
            assert!(!player.empty());
            output.next();
        }
        assert!(
            !player.empty(),
            "the last sample is out, the end not yet read"
        );
        output.next();
        assert!(player.empty());
    }
}
