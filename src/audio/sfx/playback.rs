use super::arbiter::{PlayoutEnd, delay_below_floor};
use super::{
    DecodedAudio, LoadedPlayback, LoadedSampleIndices, PlayShifts, PlaybackDraws, SampleRng,
};
use crate::rules::sound_ini::control;
use rodio::Source;
use std::collections::BTreeMap;
use std::num::NonZero;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

#[derive(Default)]
pub(super) struct PlaylistCursor {
    selected: LoadedSampleIndices,
    remaining: Vec<usize>,
    control: u32,
    delay_ms: (i32, i32),
    loop_count: i32,
    iteration: i32,
    decay_used: bool,
    no_replay: bool,

    queue_count: i32,

    gap: Option<(u32, bool)>,
}

impl PlaylistCursor {
    pub(super) fn new(
        selected: LoadedSampleIndices,
        control: u32,
        delay_ms: (i32, i32),
        loop_count: i32,
    ) -> Self {
        let remaining = Vec::with_capacity(selected.middle.len());
        Self {
            selected,
            remaining,
            control,
            delay_ms,
            loop_count,
            ..Self::default()
        }
    }

    pub(super) fn with_queue(mut self, queue_count: i32, decay_used: bool) -> Self {
        self.queue_count = queue_count;
        self.decay_used = decay_used;
        self
    }

    pub(super) fn decay_used(&self) -> bool {
        self.decay_used
    }

    pub(super) fn prepare(
        &mut self,
        rng: &mut impl SampleRng,
        plays_attack: bool,
    ) -> Option<usize> {
        if !delay_below_floor(self.delay_ms.0) {
            return self.selected.middle.first().copied();
        }
        self.remaining.clear();
        self.remaining.extend_from_slice(&self.selected.middle);

        if plays_attack && let Some(attack) = self.selected.attack {
            return Some(attack);
        }
        self.advance(rng)
    }

    pub(super) fn prevent_replay(&mut self) {
        self.no_replay = true;
    }

    pub(super) fn advance(&mut self, rng: &mut impl SampleRng) -> Option<usize> {

        if !delay_below_floor(self.delay_ms.0) && !self.no_replay {
            return None;
        }
        if !self.no_replay && !self.remaining.is_empty() {
            let pick = if self.control & control::RANDOM != 0 {
                rng.ranged(0, self.remaining.len() as i32 - 1) as usize
            } else {
                0
            };
            return Some(self.remaining.remove(pick.min(self.remaining.len() - 1)));
        }

        if !self.no_replay
            && self.control & control::LOOP != 0
            && (self.loop_count == 0 || self.iteration < self.loop_count - 1)
        {
            self.iteration += 1;

            if !self.selected.middle.is_empty() {
                return self.prepare(rng, false);
            }
        }
        if !self.decay_used
            && let Some(decay) = self.selected.decay
        {

            self.decay_used = true;
            return Some(decay);
        }
        None
    }

    pub(super) fn sample_end(&mut self, rng: &mut impl SampleRng) -> Option<usize> {
        let next = self.advance(rng);
        if delay_below_floor(self.delay_ms.1) {
            return next;
        }
        if self.control & (control::PREDELAY | control::AMBIENT) == 0
            || next.is_some()
            || self.queue_count != 0
        {
            let gap = rng.ranged(self.delay_ms.0, self.delay_ms.1);
            if delay_below_floor(gap) {
                return next;
            }
            self.gap = Some((gap as u32, next.is_some()));
        }
        None
    }

    pub(super) fn playout_end(&mut self) -> PlayoutEnd {
        let (gap_ms, next) = self.gap.take().unwrap_or_default();
        PlayoutEnd {
            gap_ms,
            next,
            queue_count: self.queue_count,
        }
    }
}

fn quarter_samples(clip: &DecodedAudio) -> Option<usize> {
    let frame_bytes = u32::from(clip.native_channels) * u32::from(clip.native_sample_bytes);
    let bytes_per_second = clip.sample_rate.checked_mul(frame_bytes)?;
    let nominal = (bytes_per_second.checked_mul(3)? / 100).checked_mul(8)?;
    let quarter_bytes = nominal.checked_add(1023)? & !1023;
    let frames = quarter_bytes.checked_div(frame_bytes)?;
    usize::try_from(frames.checked_mul(u32::from(clip.channels))?)
        .ok()
        .filter(|n| *n != 0)
}

fn native_format(clip: &DecodedAudio) -> (u32, u16, u16) {
    (
        clip.sample_rate,
        clip.native_channels,
        clip.native_sample_bytes,
    )
}

pub(super) fn chained_samples(clip: &DecodedAudio, layout: (u16, u16)) -> Option<Vec<f32>> {
    if (clip.native_channels, clip.native_sample_bytes) == layout {
        return None;
    }
    let step = if clip.native_channels == 1 { 2 } else { 1 };
    let mut bytes = Vec::new();
    for &value in clip.samples.iter().step_by(step) {
        if clip.native_sample_bytes == 1 {
            bytes.push((value * 128.0 + 128.0) as u8);
        } else {
            bytes.extend_from_slice(&((value * 32768.0) as i16).to_le_bytes());
        }
    }
    let (channels, width) = layout;
    let mut pcm = Vec::new();
    if let Some(mut cursor) = crate::assets::wav_file::WavPcmCursor::pcm(width * 8) {
        while cursor.decode_next(&bytes, &mut pcm) {}
    }
    let mut samples = Vec::new();
    super::upmix_i16_to_f32_stereo(&mut samples, &pcm, channels);
    Some(samples)
}

struct RingState {
    loaded: LoadedPlayback,
    cursor: PlaylistCursor,
    rng: PlaybackDraws,
    shifts: PlayShifts,
    current: Option<usize>,
    clip_offset: usize,
    ring: Vec<f32>,
    valid: [usize; 4],
    quarter_samples: usize,
    read_quarter: usize,
    first_pull: bool,
    cancelled: bool,

    format: (u32, u16, u16),
    rate: NonZero<u32>,

    reinterpreted: BTreeMap<usize, Vec<f32>>,
    observation: Option<Arc<PlaybackTrace>>,

    provenance: Option<Vec<usize>>,
}

impl RingState {

    fn start(&mut self, index: Option<usize>) -> bool {
        let mut usable = true;

        if let Some(clip) = index.and_then(|index| self.loaded.clips.get(&index))
            && (self.ring.is_empty() || native_format(clip) != self.format)
        {
            let format = native_format(clip);
            let rate = NonZero::new(self.shifts.shifted_sample_rate(clip.sample_rate));
            let quarter = quarter_samples(clip).filter(|quarter| quarter.checked_mul(4).is_some());
            if let (Some(rate), Some(quarter)) = (rate, quarter) {
                self.format = format;
                self.rate = rate;
                self.quarter_samples = quarter;
                self.ring = vec![0.0; quarter * 4];
                if let Some(provenance) = &mut self.provenance {
                    *provenance = vec![usize::MAX; quarter * 4];
                }
                self.reinterpreted = self
                    .loaded
                    .clips
                    .iter()
                    .filter_map(|(&index, clip)| {
                        Some((index, chained_samples(clip, (format.1, format.2))?))
                    })
                    .collect();
            } else {
                usable = false;
            }
        }
        self.current = index.filter(|_| usable);
        self.clip_offset = 0;
        self.fill_initial();
        usable
    }

    fn fill(&mut self, start: usize, capacity: usize) -> usize {
        let mut copied = 0;
        let mut empty_selections = 0;
        while copied < capacity {
            let Some(index) = self.current else { break };
            let Some(clip) = self.loaded.clips.get(&index) else {
                empty_selections += 1;
                if empty_selections
                    > self.loaded.clips.len() + self.loaded.selected.middle.len() + 2
                {

                    self.current = None;
                    break;
                }
                self.current = self.cursor.sample_end(&mut self.rng);
                self.clip_offset = 0;
                continue;
            };

            let samples = self
                .reinterpreted
                .get(&index)
                .map_or(&*clip.samples, Vec::as_slice);
            let available = samples.len().saturating_sub(self.clip_offset);
            if available == 0 {
                empty_selections += 1;
                if empty_selections
                    > self.loaded.clips.len() + self.loaded.selected.middle.len() + 2
                {
                    self.current = None;
                    break;
                }
                self.current = self.cursor.sample_end(&mut self.rng);
                self.clip_offset = 0;
                continue;
            }
            let count = available.min(capacity - copied);
            if let Some(trace) = &self.observation {
                let slot = trace
                    .clips
                    .iter()
                    .position(|clip| clip.index == index)
                    .unwrap();
                if self.clip_offset == 0 {
                    trace.started(slot);
                }
                trace.clips[slot]
                    .filled_samples
                    .fetch_add(count, Ordering::Relaxed);
                self.provenance.as_mut().unwrap()[start + copied..start + copied + count]
                    .fill(slot);
            }
            self.ring[start + copied..start + copied + count]
                .copy_from_slice(&samples[self.clip_offset..self.clip_offset + count]);
            self.clip_offset += count;
            copied += count;
            empty_selections = 0;

        }
        self.ring[start + copied..start + capacity].fill(0.0);
        if let Some(provenance) = &mut self.provenance {
            provenance[start + copied..start + capacity].fill(usize::MAX);
        }
        copied
    }

    fn fill_initial(&mut self) {
        let copied = self.fill(0, self.ring.len());
        for (q, valid) in self.valid.iter_mut().enumerate() {
            *valid = copied
                .saturating_sub(q * self.quarter_samples)
                .min(self.quarter_samples);
        }
        self.read_quarter = 0;
        self.first_pull = true;
    }

    fn next_quarter(&mut self, target: &mut [f32], provenance: Option<&mut [usize]>) -> usize {
        if self.cancelled {
            return 0;
        }
        if self.first_pull {
            self.first_pull = false;
        } else {
            let previous = self.read_quarter;
            let ended = self.valid[previous] < self.quarter_samples;
            self.valid[previous] = self.fill(previous * self.quarter_samples, self.quarter_samples);

            if ended {
                return 0;
            }
            self.read_quarter = (previous + 1) % 4;
        }
        let count = self.valid[self.read_quarter];
        let start = self.read_quarter * self.quarter_samples;
        if count == 0 {
            return 0;
        }

        target.copy_from_slice(&self.ring[start..start + self.quarter_samples]);
        if let Some(target) = provenance {
            target.copy_from_slice(
                &self.provenance.as_ref().unwrap()[start..start + self.quarter_samples],
            );
        }
        self.quarter_samples
    }
}

const MAX_OBSERVED_CLIP_STARTS: usize = 128;

struct ClipCounters {
    index: usize,
    name: String,
    filled_samples: AtomicUsize,
    pulled_samples: AtomicUsize,
}

struct PlaybackTrace {
    clips: Vec<ClipCounters>,
    starts: [AtomicUsize; MAX_OBSERVED_CLIP_STARTS],
    start_count: AtomicUsize,
}

impl PlaybackTrace {
    fn started(&self, slot: usize) {

        let count = self.start_count.load(Ordering::Relaxed);
        if let Some(start) = self.starts.get(count) {
            start.store(slot, Ordering::Relaxed);
        }
        self.start_count.store(count + 1, Ordering::Release);
    }
}

#[derive(Clone, serde::Serialize)]
pub(super) struct PlaybackClipObservation {
    pub(super) name: String,
    pub(super) filled_samples: usize,
    pub(super) pulled_samples: usize,
}

pub(super) struct PlaybackObservationSnapshot {
    pub(super) resolved_samples: Vec<String>,
    pub(super) source_sample_count: usize,
    pub(super) clips: Vec<PlaybackClipObservation>,
    pub(super) source_state_alive: bool,
    pub(super) truncated: bool,
}

#[derive(Clone)]
pub(super) struct PlaybackObservation {
    trace: Arc<PlaybackTrace>,
    state: Weak<SharedOutput>,
}

impl PlaybackObservation {
    pub(super) fn snapshot(&self) -> PlaybackObservationSnapshot {

        let state = self.state.upgrade();
        let _gate = state
            .as_ref()
            .map(|state| state.state.lock().expect("SFX boundary gate poisoned"));
        let starts = self.trace.start_count.load(Ordering::Acquire);
        let resolved_samples = self.trace.starts[..starts.min(MAX_OBSERVED_CLIP_STARTS)]
            .iter()
            .map(|slot| self.trace.clips[slot.load(Ordering::Relaxed)].name.clone())
            .collect();
        let clips: Vec<_> = self
            .trace
            .clips
            .iter()
            .map(|clip| PlaybackClipObservation {
                name: clip.name.clone(),
                filled_samples: clip.filled_samples.load(Ordering::Relaxed),
                pulled_samples: clip.pulled_samples.load(Ordering::Relaxed),
            })
            .collect();
        PlaybackObservationSnapshot {
            resolved_samples,
            source_sample_count: clips.iter().map(|clip| clip.filled_samples).sum(),
            clips,
            source_state_alive: state.is_some(),
            truncated: starts > MAX_OBSERVED_CLIP_STARTS,
        }
    }
}

struct SharedOutput {
    state: Mutex<RingState>,
    cancelled: AtomicBool,
    generation: AtomicU64,
    pan: AtomicI32,
}

#[derive(Clone)]
pub(super) struct PlaybackControl(Arc<SharedOutput>);

impl PlaybackControl {
    pub(super) fn cancel(&self) {
        let mut state = self.0.state.lock().expect("SFX boundary gate poisoned");
        state.cancelled = true;
        self.0.cancelled.store(true, Ordering::Release);
    }

    pub(super) fn update_no_replay(&self, update_event: impl FnOnce() -> bool) {
        let mut state = self.0.state.lock().expect("SFX boundary gate poisoned");
        if update_event() {
            state.cursor.prevent_replay();
        }
    }

    pub(super) fn release_to_decay(&self) -> bool {
        let mut state = self.0.state.lock().expect("SFX boundary gate poisoned");
        if state.cancelled {
            return false;
        }
        state.cursor.prevent_replay();
        let next = {
            let RingState { cursor, rng, .. } = &mut *state;
            cursor.advance(rng)
        };
        state.start(next);
        self.0.generation.fetch_add(1, Ordering::Release);
        state.valid.iter().any(|n| *n != 0)
    }

    pub(super) fn set_pan(&self, pan: i32) {
        self.0.pan.store(pan, Ordering::Relaxed);
    }

    pub(super) fn finish(&self) -> (PlayoutEnd, LoadedPlayback, PlaylistCursor) {
        let mut state = self.0.state.lock().expect("SFX boundary gate poisoned");
        state.cancelled = true;
        self.0.cancelled.store(true, Ordering::Release);
        let mut cursor = std::mem::take(&mut state.cursor);
        let loaded = std::mem::take(&mut state.loaded);
        (cursor.playout_end(), loaded, cursor)
    }
}

pub(super) struct RingSource {
    shared: Arc<SharedOutput>,
    cache: Vec<f32>,
    valid: usize,
    position: usize,
    generation: u64,
    channels: NonZero<u16>,
    sample_rate: NonZero<u32>,
    last_pan: i32,
    pan_gain: (f32, f32),
    observation: Option<Arc<PlaybackTrace>>,
    provenance: Option<Vec<usize>>,
}

impl RingSource {
    pub(super) fn new(
        loaded: LoadedPlayback,
        cursor: PlaylistCursor,
        initial: usize,
        rng: PlaybackDraws,
        shifts: PlayShifts,
        pan: i32,
        observed_names: Option<&[String]>,
    ) -> Option<(Self, PlaybackControl)> {
        let channels = NonZero::new(loaded.clips.get(&initial)?.channels)?;
        let observation = observed_names.map(|names| {
            Arc::new(PlaybackTrace {
                clips: loaded
                    .clips
                    .keys()
                    .map(|&index| ClipCounters {
                        index,
                        name: names[index].clone(),
                        filled_samples: AtomicUsize::new(0),
                        pulled_samples: AtomicUsize::new(0),
                    })
                    .collect(),
                starts: std::array::from_fn(|_| AtomicUsize::new(usize::MAX)),
                start_count: AtomicUsize::new(0),
            })
        });
        let mut state = RingState {
            loaded,
            cursor,
            rng,
            shifts,
            current: None,
            clip_offset: 0,
            ring: Vec::new(),
            valid: [0; 4],
            quarter_samples: 0,
            read_quarter: 0,
            first_pull: true,
            cancelled: false,

            format: (0, 0, 0),
            rate: NonZero::<u32>::MIN,
            reinterpreted: BTreeMap::new(),
            observation: observation.clone(),
            provenance: observation.as_ref().map(|_| Vec::new()),
        };

        if !state.start(Some(initial)) {
            return None;
        }
        let (quarter, sample_rate) = (state.quarter_samples, state.rate);
        let shared = Arc::new(SharedOutput {
            state: Mutex::new(state),
            cancelled: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            pan: AtomicI32::new(pan),
        });
        let control = PlaybackControl(Arc::clone(&shared));
        Some((
            Self {
                shared,
                cache: vec![0.0; quarter],
                valid: 0,
                position: 0,
                generation: 0,
                channels,
                sample_rate,
                last_pan: pan,
                pan_gain: super::pan_channel_gains(pan),
                observation: observation.clone(),
                provenance: observation.map(|_| vec![usize::MAX; quarter]),
            },
            control,
        ))
    }

    pub(super) fn observation(&self) -> Option<PlaybackObservation> {
        self.observation.as_ref().map(|trace| PlaybackObservation {
            trace: Arc::clone(trace),
            state: Arc::downgrade(&self.shared),
        })
    }

    #[cfg(test)]
    pub(super) fn native_snapshot(&self) -> serde_json::Value {
        let state = self
            .shared
            .state
            .lock()
            .expect("SFX boundary gate poisoned");
        serde_json::json!({
            "ring": state.ring,
            "current": state.current,
            "clip_offset": state.clip_offset,
            "remaining": state.cursor.remaining,
            "iteration": state.cursor.iteration,
            "decay_used": state.cursor.decay_used,
            "no_replay": state.cursor.no_replay,
            "cancelled": state.cancelled,
            "quarter_samples": state.quarter_samples,
        })
    }

    #[cfg(test)]
    pub(super) fn fill_capacity_for_test(&self, start: usize, capacity: usize) {

        self.shared
            .state
            .lock()
            .expect("SFX boundary gate poisoned")
            .fill(start, capacity);
    }
}

impl Iterator for RingSource {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.shared.cancelled.load(Ordering::Acquire) {
            return None;
        }
        let channels = usize::from(self.channels.get());
        let generation = self.shared.generation.load(Ordering::Acquire);
        if self.generation != generation {
            self.generation = generation;
            self.valid = 0;
            self.position %= channels;
        }
        if self.position >= self.valid {
            let mut state = self
                .shared
                .state
                .lock()
                .expect("SFX boundary gate poisoned");

            self.generation = self.shared.generation.load(Ordering::Acquire);

            if self.cache.len() != state.quarter_samples {
                self.cache.resize(state.quarter_samples, 0.0);
                if let Some(provenance) = &mut self.provenance {
                    provenance.resize(state.quarter_samples, usize::MAX);
                }
            }
            self.sample_rate = state.rate;
            self.valid = state.next_quarter(&mut self.cache, self.provenance.as_deref_mut());

            self.position %= channels;
            if self.valid == 0 {
                return None;
            }
        }
        let value = self.cache[self.position];
        let channel = self.position % channels;
        if let Some(trace) = &self.observation {
            let slot = self.provenance.as_ref().unwrap()[self.position];
            if slot != usize::MAX {
                trace.clips[slot]
                    .pulled_samples
                    .fetch_add(1, Ordering::Relaxed);
            }
        }
        self.position += 1;
        let pan = self.shared.pan.load(Ordering::Relaxed);
        if pan != self.last_pan {
            self.last_pan = pan;
            self.pan_gain = super::pan_channel_gains(pan);
        }
        let (left, right) = self.pan_gain;
        Some(value * if channel == 0 { left } else { right })
    }
}

const MAX_SPAN_FRAMES: usize = 8192;

impl Source for RingSource {
    fn current_span_len(&self) -> Option<usize> {

        let remaining = if self.position < self.valid {
            self.valid - self.position
        } else {
            self.cache.len()
        };
        Some(remaining.min(MAX_SPAN_FRAMES * usize::from(self.channels.get())))
    }
    fn channels(&self) -> NonZero<u16> {
        self.channels
    }
    fn sample_rate(&self) -> NonZero<u32> {
        self.sample_rate
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

pub(super) struct ClipSource {
    samples: Arc<[f32]>,
    position: usize,
    channels: NonZero<u16>,
    sample_rate: NonZero<u32>,
    duration: Duration,

    gains: Option<(f32, f32)>,
}

impl ClipSource {
    pub(super) fn new(
        samples: Arc<[f32]>,
        channels: NonZero<u16>,
        sample_rate: NonZero<u32>,
    ) -> Self {

        let nanos = 1_000_000_000_u64.saturating_mul(samples.len() as u64)
            / u64::from(sample_rate.get())
            / u64::from(channels.get());
        Self {
            samples,
            position: 0,
            channels,
            sample_rate,
            duration: Duration::from_nanos(nanos),
            gains: None,
        }
    }

    pub(super) fn panned(self, pan: i32) -> Self {
        let gains = super::pan_channel_gains(pan);
        Self {
            gains: (gains != (1.0, 1.0)).then_some(gains),
            ..self
        }
    }
}

impl Iterator for ClipSource {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        let index = self.position;
        let sample = *self.samples.get(index)?;
        self.position += 1;
        match self.gains {
            Some((left, right)) if index < self.samples.len() & !1 => {
                Some(sample * if index % 2 == 0 { left } else { right })
            }
            _ => Some(sample),
        }
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.samples.len() - self.position;
        (remaining, Some(remaining))
    }
}

impl ExactSizeIterator for ClipSource {}

impl Source for ClipSource {
    fn current_span_len(&self) -> Option<usize> {

        if self.position >= self.samples.len() {
            Some(0)
        } else {
            Some(self.samples.len())
        }
    }
    fn channels(&self) -> NonZero<u16> {
        self.channels
    }
    fn sample_rate(&self) -> NonZero<u32> {
        self.sample_rate
    }
    fn total_duration(&self) -> Option<Duration> {
        Some(self.duration)
    }
}

#[cfg(all(test, tests_audio))]
mod tests {
    use super::super::tests::build_test_wav;
    use super::super::{SoundRegistry, decode_wav};
    use super::*;
    use crate::rules::ini_parser::IniFile;

    fn wav(rate: u32, bits: u16, channels: u16, pcm: &[u8]) -> DecodedAudio {
        decode_wav(&build_test_wav(rate, bits, channels, pcm), "test.wav").unwrap()
    }

    fn ring(control: &str, clips: &[(&str, DecodedAudio)]) -> (RingSource, PlaybackControl) {
        let names: Vec<_> = clips.iter().map(|(name, _)| *name).collect();
        let registry = SoundRegistry::from_ini(&IniFile::from_str(&format!(
            "[SoundList]\n1=Test\n[Test]\nSounds={}\nControl={control}\n",
            names.join(" ")
        )));
        let entry = registry.get("Test").unwrap();
        let mut draws = PlaybackDraws::new(|low, _| low);
        let loaded = LoadedPlayback::load(entry, &mut draws, |name| {
            clips
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, clip)| clip.clone())
        })
        .unwrap();
        let mut cursor = PlaylistCursor::new(loaded.selected.clone(), entry.control, (0, 0), 0);
        let initial = cursor.prepare(&mut draws, true).unwrap();
        RingSource::new(
            loaded,
            cursor,
            initial,
            draws,
            PlayShifts::UNITY,
            0x2000,
            None,
        )
        .unwrap()
    }

    #[test]
    fn a_chained_clip_plays_its_pcm_bytes_in_the_rings_format() {

        let (source, _) = ring(
            "all",
            &[
                ("first", wav(22_050, 16, 2, &[0x00, 0x20, 0x00, 0xE0])),
                ("second", wav(11_025, 8, 1, &[0x00, 0x40, 0x00, 0xC0])),
            ],
        );
        assert_eq!(source.sample_rate().get(), 22_050);
        let state = source.shared.state.lock().unwrap();
        assert_eq!(state.ring[..6], [0.25, -0.25, 0.5, -0.5, 0.0, 0.0]);
    }

    #[test]
    fn release_restarts_a_decay_clip_in_its_own_format() {

        let (mut source, control) = ring(
            "loop decay",
            &[
                ("body", wav(22_050, 16, 1, &[0x00, 0x20])),
                ("tail", wav(11_025, 8, 1, &[0xC0])),
            ],
        );
        assert!(control.release_to_decay());
        source.next();
        assert_eq!(source.sample_rate().get(), 11_025);
        let state = source.shared.state.lock().unwrap();
        assert_eq!(state.ring[..4], [0.5, 0.5, 0.0, 0.0]);
    }

    #[test]
    fn release_mid_stereo_frame_keeps_decay_channels_aligned() {
        let mut tail_pcm = vec![
            0x00, 0x10, 0x00, 0x20, 0x00, 0x30, 0x00, 0x40, 0x00, 0x50, 0x00, 0x60,
        ];
        for _ in 3..256 {
            tail_pcm.extend_from_slice(&[0x00, 0x10, 0x00, 0x20]);
        }
        tail_pcm.extend_from_slice(&[0x00, 0x70, 0x00, 0x50, 0x00, 0x60, 0x00, 0x40]);
        let tail = wav(30, 16, 2, &tail_pcm);
        let (mut source, control) = ring(
            "loop decay",
            &[
                ("body", wav(30, 16, 2, &[0x00, 0x70, 0x00, 0x80])),
                ("tail", tail.clone()),
            ],
        );
        control.set_pan(super::super::PAN_SCALE);

        source.next();
        assert!(control.release_to_decay());

        assert_eq!(source.next(), Some(tail.samples[1]));
        assert_eq!(source.next(), Some(0.0));
        assert_eq!(source.next(), Some(tail.samples[3]));
        assert_eq!(source.next(), Some(0.0));
        assert_eq!(source.next(), Some(tail.samples[5]));

        source.by_ref().take(506).for_each(drop);
        assert_eq!(source.next(), Some(0.0));
        assert_eq!(source.next(), Some(tail.samples[513]));
    }

    #[test]
    fn a_clip_start_shares_the_cached_samples_and_plays_a_panned_copy() {
        let cached: Arc<[f32]> = vec![1.0, 1.0, 0.5, -0.5, 0.25].into();
        let (channels, rate) = (NonZero::new(2).unwrap(), NonZero::new(22050).unwrap());
        let pan = 12288;
        let mut source = ClipSource::new(Arc::clone(&cached), channels, rate).panned(pan);
        assert_eq!(Arc::strong_count(&cached), 2);

        let (left, right) = super::super::pan_channel_gains(pan);
        let copy = vec![1.0 * left, 1.0 * right, 0.5 * left, -0.5 * right, 0.25];
        let mut buffer = rodio::buffer::SamplesBuffer::new(channels, rate, copy);
        assert_eq!(source.total_duration(), buffer.total_duration());
        assert_eq!(source.size_hint(), buffer.size_hint());
        loop {
            assert_eq!(source.current_span_len(), buffer.current_span_len());
            let (ours, theirs) = (source.next(), buffer.next());
            assert_eq!(ours.map(f32::to_bits), theirs.map(f32::to_bits));
            if ours.is_none() {
                break;
            }
        }
    }
}
