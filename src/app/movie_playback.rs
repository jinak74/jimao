use crate::app::movie_subtitles::{Subtitle, SubtitleTrack};
use crate::assets::bink_audio::BinkAudioDecoder;
use crate::assets::bink_file::BinkFile;
use crate::audio::movie_stream::MovieAudioStream;
use crate::render::bink_movie::{BinkMovieStep, BinkMovieSurface, MovieSoundTiming};
use crate::util::time::Instant;
use anyhow::Result;

struct Soundtrack {
    decoder: BinkAudioDecoder,
    stream: MovieAudioStream,
    next_frame: usize,
}

impl Soundtrack {
    fn open(
        file: &BinkFile,
        mixer: &rodio::mixer::Mixer,
        volume: f32,
        active: bool,
    ) -> Option<Self> {
        let track = file.header.audio_tracks.first().copied()?;
        let decoder = BinkAudioDecoder::new(track)
            .map_err(|err| log::warn!("Movie soundtrack unavailable: {err}"))
            .ok()?;
        let stream = MovieAudioStream::connect_with_activity(
            mixer,
            decoder.sample_rate(),
            decoder.channels(),
            volume,
            active,
        )?;
        Some(Self {
            decoder,
            stream,
            next_frame: 0,
        })
    }

    fn timing(&self, file: &BinkFile) -> MovieSoundTiming {
        let Some(position) = self.stream.take_underrun_position() else {
            return MovieSoundTiming::Playing;
        };

        let tail_frames =
            (3 * u64::from(file.header.fps_num) / (4 * u64::from(file.header.fps_den))) as usize;
        if self.next_frame > file.frame_index.len().saturating_sub(tail_frames) {
            return MovieSoundTiming::Playing;
        }

        if (self.next_frame..file.frame_index.len()).any(|i| {
            file.audio_packets(i)
                .is_ok_and(|packets| packets.iter().any(|packet| packet.track_index == 0))
        }) {
            MovieSoundTiming::Underrun(position)
        } else {
            MovieSoundTiming::Playing
        }
    }

    fn feed(&mut self, file: &BinkFile, until: usize) {
        while self.next_frame < until {
            match file.audio_packets(self.next_frame) {
                Ok(packets) => {
                    for packet in packets.into_iter().filter(|p| p.track_index == 0) {
                        match self.decoder.decode_packet(packet.bytes) {
                            Ok(samples) => {
                                self.stream.push(&samples);
                            }
                            Err(err) => log::warn!(
                                "Movie audio decode error at frame {}: {err}",
                                self.next_frame
                            ),
                        }
                    }
                }
                Err(err) => log::warn!(
                    "Movie audio packet error at frame {}: {err}",
                    self.next_frame
                ),
            }
            self.next_frame += 1;
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MovieActivity {
    Paused,
    Muted,
    Playing,
}

impl MovieActivity {
    pub(crate) fn for_window(
        window_active: bool,
        window_hidden: bool,
        pause_on_focus_loss: bool,
        session: Option<crate::app::match_runtime::session::SessionMode>,
    ) -> Self {
        if window_hidden
            || crate::app::state::focus_freeze_from_flags(
                pause_on_focus_loss,
                window_active,
                session,
            )
        {
            Self::Paused
        } else if window_active {
            Self::Playing
        } else {
            Self::Muted
        }
    }

    pub(crate) fn runs(self) -> bool {
        self != Self::Paused
    }

    fn output_volume(self, voice_volume: f32) -> f32 {
        if self == Self::Playing {
            voice_volume
        } else {
            0.0
        }
    }
}

pub(crate) struct MoviePlayback {
    surface: BinkMovieSurface,
    soundtrack: Option<Soundtrack>,

    last_step: Option<Instant>,
    ended: bool,

    voice_volume: f32,
    activity: MovieActivity,

    capture_hold: bool,

    subtitles: Option<SubtitleTrack>,
}

impl MoviePlayback {
    pub(crate) fn new(
        surface: BinkMovieSurface,
        mixer: Option<&rodio::mixer::Mixer>,
        voice_volume: f32,
        mut subtitles: Option<SubtitleTrack>,
        activity: MovieActivity,
    ) -> Self {
        let mut soundtrack = mixer.and_then(|mixer| {
            Soundtrack::open(
                surface.file(),
                mixer,
                activity.output_volume(voice_volume),
                activity.runs(),
            )
        });

        if let Some(soundtrack) = soundtrack.as_mut() {
            soundtrack.feed(surface.file(), surface.next_frame());
        }
        if let Some(subtitles) = subtitles.as_mut() {
            subtitles.advance(surface.next_frame() as u32);
        }
        Self {
            surface,
            soundtrack,
            last_step: activity.runs().then(Instant::now),
            ended: false,
            voice_volume,
            activity,
            capture_hold: false,
            subtitles,
        }
    }

    fn advance_subtitles(&mut self, first: usize) {
        if let Some(subtitles) = self.subtitles.as_mut() {

            for frame in first + 1..=self.surface.next_frame() {
                subtitles.advance(frame as u32);
            }
        }
    }

    pub(crate) fn shown_subtitle(&self) -> Option<&Subtitle> {
        self.subtitles.as_ref()?.shown()
    }

    pub(crate) fn set_activity(&mut self, activity: MovieActivity) {
        if self.activity == activity {
            return;
        }
        if self.activity.runs() != activity.runs() {
            self.last_step = None;
        }
        self.activity = activity;
        if let Some(soundtrack) = self.soundtrack.as_ref() {
            soundtrack
                .stream
                .set_volume(activity.output_volume(self.voice_volume));
            if !activity.runs() {
                soundtrack.stream.pause();
            }
        }
    }

    pub(crate) fn set_voice_volume(&mut self, volume: f32) {
        if volume == self.voice_volume {
            return;
        }
        self.voice_volume = volume;
        if let Some(soundtrack) = self.soundtrack.as_ref() {
            soundtrack
                .stream
                .set_volume(self.activity.output_volume(volume));
        }
    }

    pub(crate) fn step(&mut self, gpu: &crate::render::gpu::GpuContext) -> Result<bool> {
        if self.ended {
            return Ok(true);
        }
        if !self.activity.runs() || self.capture_hold {
            return Ok(false);
        }
        let now = Instant::now();
        let elapsed = if let Some(last) = self.last_step.replace(now) {
            now.duration_since(last).as_secs_f64()
        } else {

            self.surface.resume_clock();
            if let Some(soundtrack) = self.soundtrack.as_ref() {
                soundtrack.stream.resume();
            }
            0.0
        };
        let first = self.surface.next_frame();
        let sound = self
            .soundtrack
            .as_ref()
            .map_or(MovieSoundTiming::Silent, |s| s.timing(self.surface.file()));
        let step = self.surface.step_with_sound(gpu, elapsed, sound)?;
        self.advance_subtitles(first);
        if let Some(soundtrack) = self.soundtrack.as_mut() {
            soundtrack.feed(self.surface.file(), self.surface.next_frame());
        }
        if matches!(step, BinkMovieStep::Ended) {
            self.ended = true;
        }
        Ok(self.ended)
    }

    pub(crate) fn abort(&mut self) {
        self.ended = true;
    }

    pub(crate) fn hold_at_frame_for_capture(
        &mut self,
        gpu: &crate::render::gpu::GpuContext,
        target: usize,
    ) -> Result<()> {
        let first = self.surface.next_frame();
        let end = target.saturating_add(1).min(self.surface.frame_count());
        self.surface
            .advance_frames(gpu, end.saturating_sub(first))?;
        self.advance_subtitles(first);
        self.capture_hold = true;
        Ok(())
    }

    pub(crate) fn displayed_frame(&self) -> usize {
        self.surface.next_frame().saturating_sub(1)
    }

    pub(crate) fn surface(&self) -> &BinkMovieSurface {
        &self.surface
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use rodio::Source;
    use std::num::NonZero;

    #[test]
    fn background_playback_mutes_the_track_and_honors_the_session_freeze() {
        use crate::app::match_runtime::session::SessionMode;
        let visible = MovieActivity::for_window(false, false, false, Some(SessionMode::Campaign));
        assert!(visible.runs());
        assert_eq!(visible.output_volume(0.6), 0.0);
        assert!(!MovieActivity::for_window(false, false, true, None).runs());
        assert!(!MovieActivity::for_window(false, false, true, Some(SessionMode::Campaign)).runs());
        assert_eq!(
            MovieActivity::for_window(false, false, true, Some(SessionMode::Jol)),
            visible
        );
        assert!(!MovieActivity::for_window(true, true, false, None).runs());
        assert_eq!(
            MovieActivity::for_window(true, false, true, None).output_volume(0.6),
            0.6
        );
    }

    #[test]
    #[ignore = "requires configured audio output; optional movie device capture"]
    fn retail_soundtrack_plays_through_the_music_output_device() {
        let (_, mut assets) = crate::rules::retail_ini_fixture::retail_assets()
            .expect("RA2_DIR is required for the movie device control");
        assets.load_nested("MOVIES01.MIX").unwrap();
        let bytes = assets
            .archive("MOVIES01.MIX")
            .unwrap()
            .get_by_name("A00_F00E.BIK")
            .unwrap();
        let file = BinkFile::parse(bytes.to_vec().into()).unwrap();
        let music = crate::audio::music::MusicPlayer::new()
            .expect("configure an output device before running this control");
        let mut soundtrack = Soundtrack::open(&file, music.mixer(), 1.0, true).unwrap();
        soundtrack.stream.pause();
        soundtrack.feed(&file, 3);
        soundtrack.stream.resume();
        let wait_ms = std::env::var("BINK_AUDIO_DEVICE_WAIT_MS")
            .map(|value| value.parse::<u64>().expect("device wait milliseconds"))
            .unwrap_or(1100);
        std::thread::sleep(std::time::Duration::from_millis(wait_ms));
        assert!(soundtrack.stream.position() > std::time::Duration::ZERO);
    }

    fn assert_soundtrack_output(file: &BinkFile, expected: &[f32], volume: f32, name: &str) {
        let track = file.header.audio_tracks[0];
        let channels = if track.is_stereo() { 2 } else { 1 };
        let (mixer, mut output) = rodio::mixer::mixer(
            NonZero::new(channels).unwrap(),
            NonZero::new(u32::from(track.sample_rate)).unwrap(),
        );
        let mut soundtrack = Soundtrack::open(file, &mixer, volume, true).unwrap();
        assert_eq!(
            soundtrack.stream.sample_rate(),
            u32::from(track.sample_rate)
        );
        assert_eq!(soundtrack.stream.channels(), channels);
        assert_eq!(output.channels().get(), channels);
        assert_eq!(output.sample_rate().get(), u32::from(track.sample_rate));

        soundtrack.feed(file, 1);
        soundtrack.feed(file, 1);
        soundtrack.feed(file, 3.min(file.frame_index.len()));
        for (index, &sample) in expected.iter().enumerate() {
            let actual = output.next().expect("connected movie source");
            let expected = sample * volume;
            assert!(
                actual.is_finite() && (actual - expected).abs() <= 2e-7 + expected.abs() * 3e-5,
                "{name} movie mixer sample {index}: {actual} != FFmpeg {expected}"
            );
        }

        assert_eq!(output.next(), Some(0.0));
        assert_eq!(output.next(), Some(0.0));
    }

    fn synthetic_movie(case: &serde_json::Value) -> BinkFile {
        let bytes = case["bik_hex"]
            .as_str()
            .unwrap()
            .as_bytes()
            .chunks_exact(2)
            .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), 16).unwrap())
            .collect::<Vec<_>>();
        BinkFile::parse(bytes.into()).unwrap()
    }

    #[test]
    fn retail_intro_stall_resumes_at_the_first_unplayed_pcm_sample() {
        let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        assets.load_nested("MOVIES01.MIX").unwrap();
        let bytes = assets
            .archive("MOVIES01.MIX")
            .unwrap()
            .get_by_name("A00_F00E.BIK")
            .unwrap();
        let file = BinkFile::parse(bytes.to_vec().into()).unwrap();
        let (mixer, mut output) =
            rodio::mixer::mixer(NonZero::new(2).unwrap(), NonZero::new(44_100).unwrap());
        let mut soundtrack = Soundtrack::open(&file, &mixer, 1.0, true).unwrap();
        soundtrack.feed(&file, 1);

        assert_eq!(output.by_ref().take(176_400).count(), 176_400);
        use crate::render::bink_movie::BinkFrameClock;
        use crate::util::time::Duration;
        let mut clock = BinkFrameClock::default();
        let (num, den) = (file.header.fps_num, file.header.fps_den);
        let first = soundtrack.next_frame;
        let due = clock.frames_due(
            Duration::from_secs(2),
            first,
            num,
            den,
            soundtrack.timing(&file),
        );
        let next = first + due;
        assert_eq!(next - 1, 11);
        soundtrack.feed(&file, next);

        assert_eq!(
            clock.frames_due(
                Duration::from_millis(16),
                next,
                num,
                den,
                soundtrack.timing(&file)
            ),
            0
        );
        assert_eq!(
            clock.frames_due(
                Duration::from_millis(1),
                next,
                num,
                den,
                soundtrack.timing(&file)
            ),
            1
        );

        for expected in [-0.035_147_775_f32, -0.055_132_65] {
            assert!((output.next().unwrap() - expected).abs() < 1.0 / 32_768.0);
        }
    }

}
