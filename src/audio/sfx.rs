use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZero;
use std::sync::{Arc, OnceLock};

use rodio::Player;
use rodio::source::EmptyCallback;
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
use rodio::{DeviceSinkBuilder, MixerDeviceSink};

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
type SfxOutput = MixerDeviceSink;
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
type SfxOutput = crate::audio::web_output::WebAudioSink;

use crate::assets::asset_manager::AssetManager;
use crate::assets::aud_file;
use crate::audio::arbiter::{
    self, ArbiterAction, EntryFacts, EventId, EventToken, HandleOwner, PlayRequest,
    PlaybackService, PlayoutEnd, SoundArbiter, VolumeInterp, combine_linear,
};
use crate::audio::events::SoundSource;
use crate::audio::voice_queue::VoiceQueue;
use crate::audio::vox::{VoxNode, VoxQueue, VoxRequest};
#[cfg(test)]
use crate::rules::sound_ini::EvaSide;
use crate::rules::sound_ini::{
    EvaPriority, EvaRegistry, EvaType, SoundEntry, SoundRegistry, VOLUME_SCALE, control, sound_type,
};
use crate::sim::snapshot::scenario_resources::SavedStaticSound;
use crate::util::native_x87::X87Chop53;

mod clip_cache;
mod observation;
mod playback;
mod sample_queue;
use clip_cache::ClipCache;
use playback::{PlaybackControl, PlaylistCursor, RingSource};
use sample_queue::SampleQueue;
#[cfg(all(test, tests_audio))]
mod coordinate_sound_tests;
#[cfg(all(test, tests_audio))]
mod gattling_loop_tests;
#[cfg(all(test, tests_audio))]
mod house_cue_tests;
#[cfg(all(test, tests_audio))]
mod ring_resample_tests;
#[cfg(all(test, tests_audio))]
mod unit_voice_lifecycle_tests;
#[cfg(all(test, tests_audio))]
mod unit_voice_tests;
pub(crate) use observation::{PcmObservationConfig, PcmObservationContext, PcmObservationReport};
use observation::{PcmObserver, VoiceLatchState};

const RANGE_MULTIPLIER: i32 = 0x3C;

pub const PAN_CENTRE: i32 = 0x2000;
pub const PAN_SCALE: i32 = 0x4000;

const MIN_VOLUME_CUTOFF: f64 = 0.05;

fn native_abs(value: i32) -> i32 {
    value.wrapping_abs()
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpatialListener {

    pub tactical_width: i32,

    pub tactical_height: i32,

    pub origin_x: f32,

    pub origin_y: f32,

    pub zoom: f32,
}

impl SpatialListener {

    pub fn client_point(&self, screen_x: f32, screen_y: f32) -> (i32, i32) {
        (
            X87Chop53::ftol_f64_low_masked(f64::from(screen_x) - f64::from(self.origin_x)),
            X87Chop53::ftol_f64_low_masked(f64::from(screen_y) - f64::from(self.origin_y)),
        )
    }

    pub fn view_extent(&self) -> (f32, f32) {
        let zoom = self.zoom.max(f32::EPSILON);
        (
            self.tactical_width as f32 / zoom,
            self.tactical_height as f32 / zoom,
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpatialSource {
    pub range_cells: i32,
    pub type_flags: u32,

    pub min_volume: f32,
}

impl SpatialSource {
    pub fn from_entry(entry: &SoundEntry) -> Self {
        Self {
            range_cells: entry.range,
            type_flags: entry.type_flags,
            min_volume: entry.min_volume,
        }
    }

    pub fn from_registry_defaults(registry: &SoundRegistry) -> Self {
        let defaults = registry.defaults();
        Self {
            range_cells: defaults.range,
            type_flags: defaults.type_flags,
            min_volume: defaults.min_volume_fraction(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpatialGain {
    pub volume: f32,
    pub pan: i32,
}

impl SpatialGain {

    pub const CENTRED_FULL: Self = Self {
        volume: 1.0,
        pan: PAN_CENTRE,
    };

    pub fn volume_linear(&self) -> i32 {
        X87Chop53::ftol_f64_low_masked(f64::from(self.volume) * f64::from(VOLUME_SCALE))
            .min(VOLUME_SCALE)
    }
}

pub fn calc_volume_and_pan(
    client_x: i32,
    client_y: i32,
    tactical_width: f32,
    tactical_height: f32,
    source: SpatialSource,
    shrouded: bool,
) -> Option<SpatialGain> {
    let half_w: f32 = tactical_width * 0.5;
    let half_h: f32 = tactical_height * 0.5;
    let full_w: f32 = half_w + half_w;

    let max_range: f32 = (source.range_cells.wrapping_mul(RANGE_MULTIPLIER)) as f32;

    if source.type_flags & sound_type::SHROUD != 0 && shrouded {
        return None;
    }

    let offset_x: f32 = (f64::from(client_x) - f64::from(half_w)) as f32;
    let mut dist_x: f32 = native_abs(X87Chop53::ftol_f64_low_masked(
        f64::from(client_x) - f64::from(half_w),
    )) as f32;
    let mut dist_y: f32 = native_abs(X87Chop53::ftol_f64_low_masked(
        f64::from(client_y) - f64::from(half_h),
    )) as f32;

    if source.type_flags & sound_type::LOCAL == 0 {
        dist_x -= half_w;
        dist_y -= half_h;
        if dist_x < 0.0 {
            dist_x = 0.0;
        }
        if dist_y < 0.0 {
            dist_y = 0.0;
        }
    }
    dist_y += dist_y;

    let mut volume: f32 = 0.0;
    if dist_x < max_range && dist_y < max_range && 0.0 < max_range {
        let dist = if dist_x <= dist_y { dist_y } else { dist_x };
        volume = (max_range - dist) / max_range;
    }
    if source.type_flags & sound_type::GLOBAL != 0 && volume < source.min_volume {
        volume = source.min_volume;
    }
    if f64::from(volume) < MIN_VOLUME_CUTOFF {
        return None;
    }

    let clamped = if offset_x < -full_w {
        -full_w
    } else if offset_x > full_w {
        full_w
    } else {
        offset_x
    };
    let pan = X87Chop53::ftol_f64_low_masked(
        f64::from(clamped) * f64::from(PAN_CENTRE) / f64::from(full_w) + f64::from(PAN_CENTRE),
    );
    Some(SpatialGain { volume, pan })
}

pub fn spatial_gain(
    source: SpatialSource,
    screen_x: f32,
    screen_y: f32,
    listener: &SpatialListener,
    shrouded: bool,
) -> Option<SpatialGain> {
    let (client_x, client_y) = listener.client_point(screen_x, screen_y);
    let (view_w, view_h) = listener.view_extent();
    calc_volume_and_pan(client_x, client_y, view_w, view_h, source, shrouded)
}

const DSOUND_ATTENUATION_TABLE: [i16; 101] = [
    -10000, -6644, -5644, -5059, -4644, -4322, -4059, -3837, -3644, -3474, -3322, -3184, -3059,
    -2943, -2837, -2737, -2644, -2556, -2474, -2396, -2322, -2252, -2184, -2120, -2059, -2000,
    -1943, -1889, -1837, -1786, -1737, -1690, -1644, -1599, -1556, -1515, -1474, -1434, -1396,
    -1358, -1322, -1286, -1252, -1218, -1184, -1152, -1120, -1089, -1059, -1029, -1000, -971, -943,
    -916, -889, -862, -837, -811, -786, -761, -737, -713, -690, -667, -644, -621, -599, -578, -556,
    -535, -515, -494, -474, -454, -434, -415, -396, -377, -358, -340, -322, -304, -286, -269, -252,
    -234, -218, -201, -184, -168, -152, -136, -120, -105, -89, -74, -59, -44, -29, -14, 0,
];

fn attenuation_amplitude(hundredths_db: i16) -> f32 {
    if hundredths_db <= DSOUND_ATTENUATION_TABLE[0] {
        return 0.0;
    }
    10f64.powf(f64::from(hundredths_db) / 2000.0) as f32
}

pub fn native_volume_amplitude(linear: i32) -> f32 {
    let index = (linear.clamp(0, VOLUME_SCALE) * 25) >> 12;
    attenuation_amplitude(DSOUND_ATTENUATION_TABLE[index as usize])
}

pub fn pan_channel_gains(pan: i32) -> (f32, f32) {
    let p = ((pan.clamp(0, PAN_SCALE) * 25) >> 11) - 100;
    let attenuated = attenuation_amplitude(DSOUND_ATTENUATION_TABLE[(100 - p.abs()) as usize]);
    if p < 0 {
        (1.0, attenuated)
    } else if p > 0 {
        (attenuated, 1.0)
    } else {
        (1.0, 1.0)
    }
}

pub trait SampleRng {
    fn ranged(&mut self, low: i32, high: i32) -> i32;
}

impl<F: FnMut(i32, i32) -> i32> SampleRng for F {
    fn ranged(&mut self, low: i32, high: i32) -> i32 {
        self(low, high)
    }
}

#[derive(Clone)]
pub(crate) struct PlaybackDraws(Arc<dyn Fn(i32, i32) -> i32 + Send + Sync>);

impl PlaybackDraws {
    pub(crate) fn new(draw: impl Fn(i32, i32) -> i32 + Send + Sync + 'static) -> Self {
        Self(Arc::new(draw))
    }
}

impl SampleRng for PlaybackDraws {
    fn ranged(&mut self, low: i32, high: i32) -> i32 {
        (self.0)(low, high)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayShifts {

    pub frequency_pct: i32,

    pub volume_shift_pct: i32,

    pub predelay_ms: i32,
}

impl PlayShifts {
    const UNITY: Self = Self {
        frequency_pct: 100,
        volume_shift_pct: 0,
        predelay_ms: 0,
    };

    pub fn draw(entry: &SoundEntry, rng: &mut impl SampleRng) -> Self {
        let frequency_pct = rng.ranged(entry.fshift.0, entry.fshift.1) + 100;
        let volume_shift_pct = rng.ranged(0, entry.vshift);
        let mut predelay_ms = 0;
        if entry.control & (control::PREDELAY | control::AMBIENT) != 0 {
            let min = if entry.control & control::AMBIENT != 0 {
                arbiter::PREDELAY_FLOOR_MS
            } else {
                entry.delay_ms.0
            };
            predelay_ms = rng.ranged(min, entry.delay_ms.1);
        }
        Self {
            frequency_pct,
            volume_shift_pct,
            predelay_ms,
        }
    }

    pub fn volume_linear(&self) -> i32 {
        if self.volume_shift_pct > 0 {
            VOLUME_SCALE - ((self.volume_shift_pct << 14) / 100)
        } else {
            VOLUME_SCALE
        }
    }

    pub fn shifted_sample_rate(&self, sample_rate: u32) -> u32 {
        ((i64::from(self.frequency_pct) * i64::from(sample_rate)) / 100).max(1) as u32
    }
}

#[cfg(test)]
pub fn select_playout(entry: &SoundEntry, rng: &mut impl SampleRng) -> Vec<usize> {
    select_playout_pass(entry, rng, true)
}

#[cfg(test)]
pub fn select_playout_pass(
    entry: &SoundEntry,
    rng: &mut impl SampleRng,
    plays_attack: bool,
) -> Vec<usize> {
    LoadedSampleIndices::load(entry, rng).playout_order(entry.control, rng, plays_attack)
}

#[derive(Default, Clone)]
struct LoadedSampleIndices {
    attack: Option<usize>,
    middle: Vec<usize>,
    decay: Option<usize>,
}

impl LoadedSampleIndices {
    fn load(entry: &SoundEntry, rng: &mut impl SampleRng) -> Self {
        let count = entry.sounds.len() as i32;
        if count == 0 {
            return LoadedSampleIndices::default();
        }
        let body = entry.body_range();
        let (body_start, body_end) = (body.start as i32, body.end as i32);
        let mut attack = None;
        let mut decay = None;
        let mut middle: Vec<usize> = Vec::new();

        if entry.attack > 0 {

            attack = Some(rng.ranged(0, entry.attack - 1).clamp(0, count - 1) as usize);
        }
        if entry.control & control::ALL == 0 {
            let index = if entry.control & control::RANDOM != 0 {
                rng.ranged(body_start, body_end - 1)
            } else {
                body_start
            };

            if (0..count).contains(&index) {
                middle.push(index as usize);
            }
        } else {
            middle.extend(body.clone());
        }
        if entry.decay > 0 {

            decay = Some(
                rng.ranged(count - entry.decay, count - 1)
                    .clamp(0, count - 1) as usize,
            );
        }

        Self {
            attack,
            middle,
            decay,
        }
    }

    #[cfg(test)]
    fn playout_order(
        &self,
        control_flags: u32,
        rng: &mut impl SampleRng,
        plays_attack: bool,
    ) -> Vec<usize> {

        let mut cursor = PlaylistCursor::new(self.clone(), control_flags, (0, 0), 1);
        let mut order = Vec::new();
        let mut selected = cursor.prepare(rng, plays_attack);
        while let Some(index) = selected {
            order.push(index);
            selected = cursor.advance(rng);
        }
        order
    }
}

#[derive(Clone)]
pub(crate) struct DecodedAudio {

    pub(crate) samples: Arc<[f32]>,
    pub(crate) sample_rate: u32,

    pub(crate) channels: u16,

    pub(crate) native_channels: u16,
    pub(crate) native_sample_bytes: u16,
}

impl DecodedAudio {

    #[cfg(test)]
    fn append(&mut self, other: DecodedAudio) {
        let layout = (self.native_channels, self.native_sample_bytes);
        let chained = playback::chained_samples(&other, layout);
        let mut samples = self.samples.to_vec();
        samples.extend_from_slice(chained.as_deref().unwrap_or(&other.samples));
        self.samples = samples.into();
    }
}

impl Drop for SfxPlayer {
    fn drop(&mut self) {

        self.stop_all();
    }
}

struct ResolvedPlayback {
    decoded: DecodedAudio,

    observed_samples: Option<Vec<String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SfxChannel {
    Sound,

    EvaStream,

    TauntStream,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct SfxOutputScales {
    sound_volume: f32,
    voice_volume: f32,

    sound_master_linear: i32,

    eva_master_linear: i32,
    focus_output_scale: f32,

    many_sounds_linear: i32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct SfxOutputGain {
    base_linear: i32,

    buffer_linear: i32,
    channel: SfxChannel,
}

impl SfxOutputGain {
    fn new(base_linear: i32, channel: SfxChannel) -> Self {
        Self {
            base_linear,
            buffer_linear: VOLUME_SCALE,
            channel,
        }
    }

    fn effective(self, scales: SfxOutputScales) -> f32 {
        native_volume_amplitude(self.combined_linear(scales)) * scales.focus_output_scale
    }

    fn combined_linear(self, scales: SfxOutputScales) -> i32 {
        let user = match self.channel {
            SfxChannel::Sound => scales.sound_volume,
            SfxChannel::EvaStream => scales.voice_volume,
            SfxChannel::TauntStream => return combine_linear(self.buffer_linear, self.base_linear),
        };
        let user_linear = X87Chop53::ftol_f64_low_masked(
            f64::from(user.clamp(0.0, 1.0)) * f64::from(VOLUME_SCALE),
        );
        if self.channel == SfxChannel::EvaStream {

            let own = combine_linear(self.buffer_linear, self.base_linear);
            combine_linear(combine_linear(own, user_linear), scales.eva_master_linear)
        } else {

            let event = combine_linear(self.buffer_linear, self.base_linear);
            let with_user = combine_linear(event, user_linear);
            let with_limiter = combine_linear(with_user, scales.many_sounds_linear);
            combine_linear(with_limiter, scales.sound_master_linear)
        }
    }
}

struct PreparedSfxOutput {
    decoded: DecodedAudio,
    gain: SfxOutputGain,
    initial_volume: f32,
}

impl PreparedSfxOutput {
    fn new(decoded: DecodedAudio, gain: SfxOutputGain, scales: SfxOutputScales) -> Self {
        Self {
            decoded,
            gain,
            initial_volume: gain.effective(scales),
        }
    }
}

#[cfg(test)]
fn prepare_normal_sfx_output(
    decoded: DecodedAudio,
    base_linear: i32,
    scales: SfxOutputScales,
) -> PreparedSfxOutput {
    PreparedSfxOutput::new(
        decoded,
        SfxOutputGain::new(base_linear, SfxChannel::Sound),
        scales,
    )
}

#[cfg(test)]
fn prepare_eva_stream_output(
    decoded: DecodedAudio,
    base_linear: i32,
    scales: SfxOutputScales,
) -> PreparedSfxOutput {
    PreparedSfxOutput::new(
        decoded,
        SfxOutputGain::new(base_linear, SfxChannel::EvaStream),
        scales,
    )
}

struct LiveSfxOutput {
    player: Player,
    gain: SfxOutputGain,
    token: Option<EventToken>,
    control: Option<PlaybackControl>,

    parked: Option<PendingPlayback>,
}

impl LiveSfxOutput {
    fn new(player: Player, gain: SfxOutputGain, initial_volume: f32) -> Self {
        player.set_volume(initial_volume);
        Self {
            player,
            gain,
            token: None,
            control: None,
            parked: None,
        }
    }

    fn apply_scales(&self, scales: SfxOutputScales) {
        self.player.set_volume(self.gain.effective(scales));
    }

    fn stop(&self) {
        if let Some(control) = &self.control {
            control.cancel();
        }
        self.player.stop();
    }
}

struct PendingPlayback {
    token: EventToken,
    key: String,
    channel: SfxChannel,
    shifts: Option<PlayShifts>,
    loaded: Option<LoadedPlayback>,
    prepared: Option<ResolvedPlayback>,
    cursor: Option<PlaylistCursor>,
    initial: Option<usize>,
    source: Option<(RingSource, PlaybackControl)>,
    queue: SampleQueue,
}

impl PendingPlayback {
    fn new(token: EventToken, key: String, channel: SfxChannel) -> Self {
        Self {
            token,
            key,
            channel,
            shifts: None,
            loaded: None,
            prepared: None,
            cursor: None,
            initial: None,
            source: None,
            queue: SampleQueue::default(),
        }
    }

    fn load_entry_samples(
        &mut self,
        entry: &SoundEntry,
        plays_attack: bool,
        rng: &mut impl SampleRng,
        load: impl FnMut(&str) -> Option<DecodedAudio>,
    ) -> bool {
        if arbiter::delay_below_floor(entry.delay_ms.0) {
            if self.loaded.is_none() {
                self.loaded = LoadedPlayback::load(entry, rng, load);
            }
            return self.loaded.is_some();
        }
        let mut decay_used = self.cursor.take().is_some_and(|cursor| cursor.decay_used());
        self.loaded = LoadedPlayback::load_delayed(
            entry,
            &mut self.queue,
            plays_attack,
            &mut decay_used,
            rng,
            load,
        );
        let selected = self
            .loaded
            .as_ref()
            .map(|loaded| loaded.selected.clone())
            .unwrap_or_default();
        self.cursor = Some(
            PlaylistCursor::new(selected, entry.control, entry.delay_ms, entry.loop_count)
                .with_queue(self.queue.count(), decay_used),
        );
        self.loaded.is_some()
    }

    fn resume_after(&mut self, loaded: LoadedPlayback, cursor: PlaylistCursor) {
        self.loaded = Some(loaded);
        self.cursor = Some(cursor);
    }

    fn prepare_entry_playout(
        &mut self,
        entry: &SoundEntry,
        plays_attack: bool,
        rng: &mut impl SampleRng,
    ) -> bool {
        let Some(loaded) = &self.loaded else {
            return false;
        };
        let cursor = self.cursor.get_or_insert_with(|| {
            PlaylistCursor::new(
                loaded.selected.clone(),
                entry.control,
                entry.delay_ms,
                entry.loop_count,
            )
        });
        self.initial = cursor.prepare(rng, plays_attack);
        self.initial
            .is_some_and(|index| loaded.clips.contains_key(&index))
    }
}

#[derive(Default)]
struct LoadedPlayback {
    selected: LoadedSampleIndices,
    clips: BTreeMap<usize, DecodedAudio>,
}

impl LoadedPlayback {
    fn load(
        entry: &SoundEntry,
        rng: &mut impl SampleRng,
        mut load: impl FnMut(&str) -> Option<DecodedAudio>,
    ) -> Option<Self> {
        if entry.sounds.is_empty() {
            return None;
        }
        let requested = LoadedSampleIndices::load(entry, rng);
        let mut clips = BTreeMap::new();
        let mut loaded_indices = Vec::new();
        for index in requested
            .attack
            .into_iter()
            .chain(requested.middle.iter().copied())
            .chain(requested.decay)
        {
            if let Some(clip) = entry.sounds.get(index).and_then(|name| load(name)) {
                clips.insert(index, clip);
                loaded_indices.push(index);
            }
        }

        let attack = (entry.control & control::ATTACK != 0)
            .then(|| loaded_indices.first().copied())
            .flatten();
        let decay = (entry.control & control::DECAY != 0)
            .then(|| loaded_indices.last().copied())
            .flatten();
        let first = usize::from(attack.is_some());
        let end = loaded_indices
            .len()
            .saturating_sub(usize::from(decay.is_some()));
        let middle = if first <= end {
            loaded_indices[first..end].to_vec()
        } else {
            Vec::new()
        };
        let selected = LoadedSampleIndices {
            attack,
            middle,
            decay,
        };
        (!clips.is_empty()).then_some(Self { selected, clips })
    }

    #[cfg(test)]
    fn prepare(
        &self,
        entry: &SoundEntry,
        rng: &mut impl SampleRng,
        shifts: PlayShifts,
        plays_attack: bool,
        observe_samples: bool,
    ) -> Option<ResolvedPlayback> {
        let order = self
            .selected
            .playout_order(entry.control, rng, plays_attack);
        let mut decoded: Option<DecodedAudio> = None;
        let mut observed_samples = observe_samples.then(Vec::new);
        for index in order {
            let Some(clip) = self.clips.get(&index) else {
                continue;
            };
            if let Some(names) = &mut observed_samples {
                names.push(entry.sounds[index].clone());
            }
            match decoded.as_mut() {
                Some(chain) => chain.append(clip.clone()),
                None => decoded = Some(clip.clone()),
            }
        }
        let mut decoded = decoded?;
        decoded.sample_rate = shifts.shifted_sample_rate(decoded.sample_rate);
        Some(ResolvedPlayback {
            decoded,
            observed_samples,
        })
    }
}

struct EventSlots<T> {
    slots: Vec<Option<T>>,
}

impl<T> EventSlots<T> {
    fn new() -> Self {
        Self { slots: Vec::new() }
    }

    fn get(&self, id: &EventId) -> Option<&T> {
        self.slots.get(id.0 as usize)?.as_ref()
    }

    fn get_mut(&mut self, id: &EventId) -> Option<&mut T> {
        self.slots.get_mut(id.0 as usize)?.as_mut()
    }

    fn insert(&mut self, id: EventId, value: T) -> Option<T> {
        let index = id.0 as usize;
        if index >= self.slots.len() {
            self.slots.resize_with(index + 1, || None);
        }
        self.slots[index].replace(value)
    }

    fn remove(&mut self, id: &EventId) -> Option<T> {
        self.slots.get_mut(id.0 as usize)?.take()
    }

    fn clear(&mut self) {
        for slot in &mut self.slots {
            slot.take();
        }
    }

    fn iter(&self) -> impl Iterator<Item = (EventId, &T)> + '_ {
        self.slots.iter().enumerate().filter_map(|(index, slot)| {
            slot.as_ref()
                .map(|value| (EventId(index as u32), value))
        })
    }

    fn keys(&self) -> impl Iterator<Item = EventId> + '_ {
        self.iter().map(|(event, _)| event)
    }

    fn values(&self) -> impl Iterator<Item = &T> + '_ {
        self.slots.iter().filter_map(Option::as_ref)
    }

    fn copy_keys_into(&self, into: &mut Vec<EventId>) {
        into.clear();
        into.extend(self.keys());
    }

    fn for_each_taken(&mut self, mut visit: impl FnMut(T)) {
        for slot in &mut self.slots {
            if let Some(value) = slot.take() {
                visit(value);
            }
        }
    }
}

impl<T> Default for EventSlots<T> {
    fn default() -> Self {
        Self::new()
    }
}

fn remember_empty_outputs(live: &EventSlots<LiveSfxOutput>, finished: &mut Vec<EventId>) {
    finished.clear();
    for (event, output) in live.iter() {
        if output.player.empty() {
            finished.push(event);
        }
    }
}

struct PendingSampleService<'a> {
    pending: &'a mut EventSlots<PendingPlayback>,
    live: &'a EventSlots<LiveSfxOutput>,

    scales: SfxOutputScales,
    registry: &'a SoundRegistry,
    assets: &'a AssetManager,
    audio_index: Option<&'a crate::assets::audio_bag::AudioIndex>,
    clips: &'a mut ClipCache,
    rng: &'a mut PlaybackDraws,
    observer: Option<&'a mut PcmObserver>,
}

impl PlaybackService for PendingSampleService<'_> {

    fn channel_volume(&self, event: EventId) -> i32 {
        self.live
            .get(&event)
            .map_or(0, |output| output.gain.combined_linear(self.scales))
    }

    fn stop_playout(&mut self, event: EventId) {
        if let Some(output) = self.live.get(&event) {
            output.stop();
        }
        if let Some((_, control)) = self
            .pending
            .get(&event)
            .and_then(|pending| pending.source.as_ref())
        {
            control.cancel();
        }
    }

    fn channel_acquired(&mut self, event: EventId) -> i32 {
        let Some(pending) = self.pending.get_mut(&event) else {
            return 0;
        };
        let shifts = self
            .registry
            .get(&pending.key)
            .map_or(PlayShifts::UNITY, |entry| PlayShifts::draw(entry, self.rng));
        pending.shifts = Some(shifts);
        shifts.predelay_ms
    }

    fn load_samples(&mut self, event: EventId, plays_attack: bool) -> bool {
        let Some(pending) = self.pending.get_mut(&event) else {
            return false;
        };
        if pending.prepared.is_some() {
            return true;
        }
        let Some(entry) = self.registry.get(&pending.key) else {
            pending.prepared = self
                .clips
                .load(&pending.key, self.assets, self.audio_index)
                .map(|decoded| ResolvedPlayback {
                    decoded,
                    observed_samples: self
                        .observer
                        .as_ref()
                        .is_some_and(|observer| observer.contains(pending.token))
                        .then(|| vec![pending.key.clone()]),
                });
            return pending.prepared.is_some();
        };
        pending.load_entry_samples(entry, plays_attack, self.rng, |name| {
            self.clips.load(name, self.assets, self.audio_index)
        })
    }

    fn prepare_playout(&mut self, event: EventId, plays_attack: bool) -> bool {
        let Some(pending) = self.pending.get_mut(&event) else {
            return false;
        };

        if pending.prepared.is_some() {
            return true;
        }
        let Some(entry) = self.registry.get(&pending.key) else {
            return false;
        };
        pending.prepare_entry_playout(entry, plays_attack, self.rng)
    }

    fn start_playout(&mut self, event: EventId, pan: i32) -> bool {
        let Some(pending) = self.pending.get_mut(&event) else {
            return false;
        };
        if pending.prepared.is_some() {
            return true;
        }
        let (Some(loaded), Some(cursor), Some(initial)) = (
            pending.loaded.take(),
            pending.cursor.take(),
            pending.initial,
        ) else {
            return false;
        };
        let shifts = pending.shifts.expect("admitted channel");
        let observed_names = self
            .observer
            .as_ref()
            .filter(|observer| observer.contains(pending.token))
            .and_then(|_| self.registry.get(&pending.key))
            .map(|entry| entry.sounds.as_slice());
        pending.source = RingSource::new(
            loaded,
            cursor,
            initial,
            self.rng.clone(),
            shifts,
            pan,
            observed_names,
        );
        if let Some((source, _)) = &pending.source
            && let Some(observation) = source.observation()
            && let Some(observer) = &mut self.observer
        {
            observer.playback(pending.token, observation);
        }
        pending.source.is_some()
    }
}

pub struct SfxPlayer {

    _device: SfxOutput,

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    health: crate::audio::output_health::OutputHealth,

    arbiter: SoundArbiter,

    coordinate_requests: Vec<CoordinateSoundRequest>,
    next_coordinate_request: u64,

    pending: EventSlots<PendingPlayback>,

    live: EventSlots<LiveSfxOutput>,

    finished_ids: Vec<EventId>,

    clips: ClipCache,

    pcm_observer: Option<PcmObserver>,

    now_ms: u64,

    vox: VoxQueue,

    eva_player: Option<LiveSfxOutput>,

    eva_ran_out: Option<Arc<OnceLock<crate::util::time::Instant>>>,

    taunt_player: Option<LiveSfxOutput>,

    eva_stream_volume: VolumeInterp,
    taunt_stream_volume: VolumeInterp,

    voice_queue: VoiceQueue,

    sound_volume: f64,

    voice_volume: f64,

    sound_master_linear: i32,
    eva_master_linear: i32,

    focus_output_scale: f32,

    paused: bool,
    movie_held: bool,
    movie_sounds_suspended: bool,

    eva_quiet: bool,

    voc_enabled: bool,

    chrono_screen_active: bool,

    game_pause_suspends_sounds: bool,
}

struct CoordinateSoundRequest {
    id: u64,
    coordinate: [i32; 3],
    flags: u32,
    source: SoundSource,
    gain: Option<SpatialGain>,
    suspend_depth: i32,
}

const MAX_COORDINATE_REQUESTS: usize = 200;

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn sfx_buffer_frames(sample_rate: u32, supported: &rodio::cpal::SupportedBufferSize) -> u32 {
    let target = (sample_rate / 100).max(1).next_power_of_two();
    match *supported {
        rodio::cpal::SupportedBufferSize::Range { min, max } => target.clamp(min, max.max(min)),
        rodio::cpal::SupportedBufferSize::Unknown => target,
    }
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn open_sfx_sink(
    health: &crate::audio::output_health::OutputHealth,
    device: Option<rodio::cpal::Device>,
) -> Result<SfxOutput, rodio::DeviceSinkError> {
    use rodio::cpal::traits::DeviceTrait;

    let low_latency = device.clone().and_then(|device| {
        let config = device.default_output_config().ok()?;
        let frames = sfx_buffer_frames(config.sample_rate(), config.buffer_size());
        DeviceSinkBuilder::from_device(device)
            .ok()?
            .with_buffer_size(rodio::cpal::BufferSize::Fixed(frames))
            .with_error_callback(health.callback("SFX"))
            .open_stream()
            .inspect(|_| {
                log::info!(
                    "SFX output buffer: {frames} frames at {} Hz",
                    config.sample_rate()
                );
            })
            .map_err(|e| log::warn!("SFX low-latency output unavailable ({e}); using default"))
            .ok()
    });
    let mut sink = match low_latency {
        Some(sink) => Ok(sink),

        None => device
            .ok_or(rodio::DeviceSinkError::NoDevice)
            .and_then(DeviceSinkBuilder::from_device)
            .and_then(|builder| {
                builder
                    .with_error_callback(health.callback("SFX"))
                    .open_sink_or_fallback()
            })
            .or_else(|_| DeviceSinkBuilder::open_default_sink()),
    }?;

    sink.log_on_drop(false);
    Ok(sink)
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
fn open_sfx_sink() -> Result<SfxOutput, String> {
    crate::audio::web_output::WebAudioSink::open().map_err(|error| format!("{error:?}"))
}

impl SfxPlayer {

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
        let opened = open_sfx_sink(&health, target);
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let opened = open_sfx_sink();
        let device = opened
            .map_err(|e| log::error!("Failed to initialize SFX audio: {}", e))
            .ok()?;

        Some(Self {
            _device: device,
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            health,
            arbiter: SoundArbiter::new(0),
            coordinate_requests: Vec::with_capacity(MAX_COORDINATE_REQUESTS),
            next_coordinate_request: 1,
            pending: EventSlots::new(),
            live: EventSlots::new(),
            finished_ids: Vec::new(),
            clips: ClipCache::default(),
            pcm_observer: None,
            now_ms: 0,
            vox: VoxQueue::new(),
            eva_player: None,
            eva_ran_out: None,
            taunt_player: None,
            eva_stream_volume: VolumeInterp::new(VOLUME_SCALE, 0),
            taunt_stream_volume: VolumeInterp::new(VOLUME_SCALE, 0),
            voice_queue: VoiceQueue::new(),

            sound_volume: 0.7,
            voice_volume: 0.7,
            sound_master_linear: VOLUME_SCALE,
            eva_master_linear: VOLUME_SCALE,
            focus_output_scale: 1.0,
            paused: false,
            movie_held: false,
            movie_sounds_suspended: false,
            eva_quiet: false,
            voc_enabled: true,
            chrono_screen_active: false,
            game_pause_suspends_sounds: false,
        })
    }

    fn output_scales(&self) -> SfxOutputScales {
        SfxOutputScales {
            sound_volume: self.sound_volume as f32,
            voice_volume: self.voice_volume as f32,
            sound_master_linear: self.sound_master_linear,
            eva_master_linear: self.eva_master_linear,
            focus_output_scale: self.focus_output_scale,
            many_sounds_linear: self.arbiter.many_sounds_linear(),
        }
    }

    pub fn play_sound(&mut self, sound_id: &str, registry: &SoundRegistry) -> bool {
        self.play_sound_spatial(sound_id, SpatialGain::CENTRED_FULL, registry)
    }

    pub fn play_sound_with_volume(
        &mut self,
        sound_id: &str,
        volume: f32,
        registry: &SoundRegistry,
    ) -> bool {
        self.play_sound_spatial(
            sound_id,
            SpatialGain {
                volume,
                pan: PAN_CENTRE,
            },
            registry,
        )
    }

    pub fn play_sound_spatial(
        &mut self,
        sound_id: &str,
        gain: SpatialGain,
        registry: &SoundRegistry,
    ) -> bool {
        let facts = entry_facts(sound_id, registry);
        let base_linear = combine_linear(gain.volume_linear(), facts.entry_volume_linear);
        self.submit_request(sound_id, facts, base_linear, gain.pan, SfxChannel::Sound)
            .is_some()
    }

    pub fn play_registered_sound_spatial(
        &mut self,
        sound_id: &str,
        gain: SpatialGain,
        registry: &SoundRegistry,
    ) -> bool {
        let Some(entry) = registered_entry(sound_id, registry) else {
            return false;
        };
        let facts = EntryFacts::from(entry);
        let base_linear = combine_linear(gain.volume_linear(), facts.entry_volume_linear);
        self.submit_request(sound_id, facts, base_linear, gain.pan, SfxChannel::Sound)
            .is_some()
    }

    pub fn play_animation_sound_spatial(
        &mut self,
        owner: impl Into<HandleOwner>,
        sound_id: &str,
        gain: SpatialGain,
        registry: &SoundRegistry,
    ) -> bool {
        if !self.voc_enabled {
            return false;
        }
        let owner = owner.into();
        let Some(entry) = registered_entry(sound_id, registry) else {

            self.stop_animation_sound(owner);
            return false;
        };

        let key = registry_key(sound_id);
        let existing = self.arbiter.validate_loop_handle(owner);
        let event = if self.arbiter.loop_handle_key(owner) == Some(key.as_str()) {
            existing
        } else {
            self.stop_animation_sound(owner);
            None
        };
        let facts = EntryFacts::from(entry);
        let base_linear = combine_linear(gain.volume_linear(), facts.entry_volume_linear);
        let Some(event) = event.or_else(|| {
            self.submit_request(sound_id, facts, base_linear, gain.pan, SfxChannel::Sound)
        }) else {

            self.arbiter
                .keep_loop_sound(owner, &key, facts.is_loopable());
            return false;
        };
        self.arbiter
            .set_volume(event, gain.volume_linear(), self.now_ms);
        self.arbiter.set_pan(event, gain.pan, self.now_ms);

        self.arbiter.set_loop_handle(owner, Some(event), &key);
        if let Some(observer) = &mut self.pcm_observer {
            observer.bind_owner(self.arbiter.event_token(event).expect("new event"), owner);
        }
        true
    }

    pub fn update_looping_sound(
        &mut self,
        owner: impl Into<HandleOwner>,
        gain: Option<SpatialGain>,
        registry: &SoundRegistry,
    ) -> bool {
        let owner = owner.into();
        if let Some(event) = self.arbiter.validate_loop_handle(owner) {
            let Some(gain) = gain else {

                let key = self.arbiter.loop_handle_key(owner).map(str::to_owned);
                self.arbiter.stop(event);
                self.release_output(event);
                match key {
                    Some(key) => {
                        let loopable = entry_facts(&key, registry).is_loopable();
                        self.arbiter.keep_loop_sound(owner, &key, loopable);
                    }
                    None => self.arbiter.clear_loop_handle(owner),
                }
                return false;
            };
            let now = self.now_ms;
            self.arbiter
                .set_volume(event, gain.volume_linear().min(VOLUME_SCALE), now);
            self.arbiter.set_pan(event, gain.pan, now);
            return true;
        }
        let (Some(gain), Some(key)) = (gain, self.arbiter.kept_loop_key(owner).map(str::to_owned))
        else {
            return false;
        };
        let started = self.play_animation_sound_spatial(owner, &key, gain, registry);
        if started && let Some(event) = self.arbiter.validate_loop_handle(owner) {

            self.arbiter.mark_started(event);
        }
        started
    }

    pub fn bind_inaudible_animation_sound(
        &mut self,
        owner: impl Into<HandleOwner>,
        sound_id: &str,
        registry: &SoundRegistry,
    ) {
        let owner = owner.into();
        self.stop_animation_sound(owner);
        let Some(entry) = registered_entry(sound_id, registry) else {
            return;
        };
        let loopable = EntryFacts::from(entry).is_loopable();
        self.arbiter
            .keep_loop_sound(owner, &registry_key(sound_id), loopable);
    }

    pub(crate) fn play_sound_at_coord(
        &mut self,
        sound_id: &str,
        coordinate: [i32; 3],
        flags: u32,
        source: SoundSource,
        gain: Option<SpatialGain>,
        registry: &SoundRegistry,
    ) -> bool {
        if registered_entry(sound_id, registry).is_none()
            || self.coordinate_requests.len() == MAX_COORDINATE_REQUESTS
        {
            return false;
        }
        let id = self.next_coordinate_request;
        self.next_coordinate_request = id
            .checked_add(1)
            .expect("coordinate request identity exhausted");
        let owner = HandleOwner::Coordinate(id);
        match gain {
            Some(gain) => {
                self.play_animation_sound_spatial(owner, sound_id, gain, registry);
            }
            None => self.bind_inaudible_animation_sound(owner, sound_id, registry),
        }

        self.coordinate_requests.push(CoordinateSoundRequest {
            id,
            coordinate,
            flags,
            source,
            gain,
            suspend_depth: 0,
        });
        true
    }

    pub(crate) fn stop_sound_at_coord(&mut self, coordinate: [i32; 3], flags: u32) {
        for index in 0..self.coordinate_requests.len() {
            let request = &self.coordinate_requests[index];
            if request.coordinate == coordinate && request.flags & flags != 0 {
                let owner = HandleOwner::Coordinate(request.id);
                self.detach_animation_sound(owner);
            }
        }
    }

    pub(crate) fn saved_static_sounds(&self) -> Vec<SavedStaticSound> {
        self.coordinate_requests
            .iter()
            .filter_map(|request| {
                let owner = HandleOwner::Coordinate(request.id);
                Some(SavedStaticSound {
                    sound_id: self.arbiter.handle_sound_key(owner)?.to_owned(),
                    coordinate: request.coordinate,
                })
            })
            .collect()
    }

    pub(crate) fn restore_static_sounds(
        &mut self,
        saved: &[SavedStaticSound],
        registry: &SoundRegistry,
    ) {
        for node in saved {
            if entry_facts(&node.sound_id, registry).is_loopable() {
                self.play_sound_at_coord(
                    &node.sound_id,
                    node.coordinate,
                    0,
                    SoundSource::from_coordinate(node.coordinate),
                    None,
                    registry,
                );
            }
        }
    }

    pub(crate) fn refresh_coordinate_sound_gains(
        &mut self,
        mut gain_for: impl FnMut(&str, SoundSource) -> Option<SpatialGain>,
    ) {
        for request in &mut self.coordinate_requests {
            request.gain = self
                .arbiter
                .handle_sound_key(HandleOwner::Coordinate(request.id))
                .and_then(|key| gain_for(key, request.source));
        }
    }

    pub(crate) fn coordinate_sound_observation(&self) -> Vec<serde_json::Value> {
        self.coordinate_requests
            .iter()
            .map(|request| {
                serde_json::json!({
                    "request_id": request.id,
                    "coordinate_leptons": request.coordinate,
                    "flags": request.flags,
                    "sound_id": self.arbiter.handle_sound_key(HandleOwner::Coordinate(request.id)),
                    "source_world_pixels": [request.source.screen_x, request.source.screen_y],
                    "source_cell": [request.source.rx, request.source.ry],
                    "suspend_depth": request.suspend_depth,
                })
            })
            .collect()
    }

    fn service_coordinate_sounds(&mut self, registry: &SoundRegistry) {
        let mut index = 0;
        while index < self.coordinate_requests.len() {
            let request = &self.coordinate_requests[index];
            let owner = HandleOwner::Coordinate(request.id);
            let (gain, suspended) = (request.gain, request.suspend_depth > 0);
            if !suspended {
                self.update_looping_sound(owner, gain, registry);
            }
            if self.arbiter.validate_loop_handle(owner).is_some()
                || self.arbiter.kept_loop_key(owner).is_some()
            {
                index += 1;
            } else {
                self.arbiter.clear_loop_handle(owner);
                self.coordinate_requests.remove(index);
            }
        }
    }

    fn suspend_coordinate_sounds(&mut self, now_ms: u64) {
        for request in &mut self.coordinate_requests {
            request.suspend_depth = request.suspend_depth.wrapping_add(1);
            if let Some(event) = self
                .arbiter
                .validate_loop_handle(HandleOwner::Coordinate(request.id))
            {
                self.arbiter.suspend_event(event, now_ms);
            }
        }
    }

    fn resume_coordinate_sounds(&mut self, now_ms: u64) {
        for request in &mut self.coordinate_requests {
            if request.suspend_depth == 0 {
                continue;
            }
            request.suspend_depth = request.suspend_depth.wrapping_sub(1).max(0);
            if let Some(event) = self
                .arbiter
                .validate_loop_handle(HandleOwner::Coordinate(request.id))
            {
                self.arbiter.resume_event(event, now_ms);
            }
        }
    }

    pub fn release_animation_sound(&mut self, owner: impl Into<HandleOwner>) {
        let owner = owner.into();
        let event = self.arbiter.validate_loop_handle(owner);
        if let Some(observer) = &mut self.pcm_observer {
            observer.owner_action(owner, "release", self.now_ms);
        }
        let control = event
            .and_then(|event| self.live.get(&event))
            .and_then(|output| output.control.clone());
        let mut update_event = || {
            self.arbiter.release_owner(owner);
            event.is_some_and(|event| self.arbiter.playout_no_replay(event))
        };
        if let Some(control) = control {
            control.update_no_replay(update_event);
        } else {
            update_event();
        }
    }

    pub fn detach_animation_sound(&mut self, owner: impl Into<HandleOwner>) {
        let owner = owner.into();
        let event = self.arbiter.validate_loop_handle(owner);
        if let Some(observer) = &mut self.pcm_observer {
            observer.owner_action(owner, "detach", self.now_ms);
        }
        let control = event
            .and_then(|event| self.live.get(&event))
            .and_then(|output| output.control.clone());
        let mut update_event = || {
            self.arbiter.detach_owner(owner);
            event.is_some_and(|event| self.arbiter.playout_no_replay(event))
        };
        if let Some(control) = control {
            control.update_no_replay(update_event);
        } else {
            update_event();
        }
    }

    pub fn owner_sound_live(&mut self, owner: u64) -> bool {
        self.arbiter
            .validate_loop_handle(HandleOwner::Positional(owner))
            .is_some()
    }

    pub fn stop_animation_sound(&mut self, owner: impl Into<HandleOwner>) {
        let owner = owner.into();
        if let Some(event) = self.arbiter.validate_loop_handle(owner) {
            self.arbiter.stop(event);
            self.release_output(event);
        }
        self.arbiter.clear_loop_handle(owner);
    }

    pub fn queue_unit_voice(&mut self, owner: u64, sound_id: &str) {
        let before = self
            .pcm_observer
            .as_ref()
            .map(|_| VoiceLatchState::read(&self.voice_queue, owner));
        self.voice_queue.queue(owner, &registry_key(sound_id));
        if let (Some(observer), Some(before)) = (&mut self.pcm_observer, before) {
            observer.voice_action(
                owner,
                "queued",
                before,
                VoiceLatchState::read(&self.voice_queue, owner),
                (None, None),
                self.now_ms,
            );
        }
    }

    pub(crate) fn pending_unit_voice_owners(&self) -> BTreeSet<u64> {
        self.voice_queue.pending_owners().collect()
    }

    pub(crate) fn visit_unit_voice(&mut self, owner: u64, registry: &SoundRegistry) {
        self.report_finished_outputs();
        let handle = HandleOwner::UnitVoice(owner);
        let live_event = self.arbiter.validate_loop_handle(handle);
        let before = self
            .pcm_observer
            .as_ref()
            .map(|_| VoiceLatchState::read(&self.voice_queue, owner));
        let mut admitted = None;
        if let Some(decision) = self.voice_queue.visit(owner, live_event.is_some())
            && let Some(entry) = registered_entry(&decision.sound_id, registry)
        {
            admitted = self.submit_request(
                &entry.id,
                EntryFacts::from(entry),
                entry.volume_linear,
                PAN_CENTRE,
                SfxChannel::Sound,
            );
            self.arbiter
                .set_loop_handle(handle, admitted, &registry_key(&entry.id));
            if let (Some(observer), Some(event)) = (&mut self.pcm_observer, admitted) {
                observer.bind_owner(self.arbiter.event_token(event).expect("new event"), handle);
            }
        }
        if let (Some(observer), Some(before)) = (&mut self.pcm_observer, before) {
            observer.voice_action(
                owner,
                "reached_head",
                before,
                VoiceLatchState::read(&self.voice_queue, owner),
                (live_event, admitted),
                self.now_ms,
            );
        }
    }

    pub(crate) fn move_unit_voice(&mut self, from: u64, to: u64) {
        self.arbiter
            .move_loop_handle(HandleOwner::UnitVoice(from), HandleOwner::UnitVoice(to));
        self.voice_queue.move_owner(from, to);
    }

    pub(crate) fn destroy_unit_voice(&mut self, owner: u64) {
        let before = self
            .pcm_observer
            .as_ref()
            .map(|_| VoiceLatchState::read(&self.voice_queue, owner));
        let handle = HandleOwner::UnitVoice(owner);
        if let Some(event) = self.arbiter.validate_loop_handle(handle) {
            self.arbiter.stop(event);
            self.release_output(event);
        }
        self.arbiter.clear_loop_handle(handle);
        self.voice_queue.forget(owner);
        if let (Some(observer), Some(before)) = (&mut self.pcm_observer, before) {
            observer.voice_action(
                owner,
                "destroyed",
                before,
                VoiceLatchState::read(&self.voice_queue, owner),
                (None, None),
                self.now_ms,
            );
        }
    }

    pub fn play_eva(
        &mut self,
        event: &str,
        type_override: Option<EvaType>,
        eva_registry: &EvaRegistry,
        assets: &AssetManager,
        audio_index: Option<&crate::assets::audio_bag::AudioIndex>,
    ) -> bool {
        self.queue_eva(
            eva_registry.index_of(event).unwrap_or(-1),
            type_override,
            None,
            eva_registry,
            assets,
            audio_index,
        )
    }

    pub fn queue_eva(
        &mut self,
        index: i32,
        type_override: Option<EvaType>,
        priority_override: Option<EvaPriority>,
        eva_registry: &EvaRegistry,
        assets: &AssetManager,
        audio_index: Option<&crate::assets::audio_bag::AudioIndex>,
    ) -> bool {
        let Some(entry) = eva_registry.entry_by_index(index) else {
            return false;
        };
        let effect = self.vox.queue_voice(
            VoxRequest {
                event: &entry.name,
                eva_type: entry.eva_type,
                priority: entry.priority,
            },
            type_override,
            priority_override,
        );
        if effect.stop_stream {

            self.stop_eva_stream();
        }
        if effect.advance_queue {
            self.advance_voice_queue(eva_registry, assets, audio_index);
        }
        effect.inserted
    }

    pub(crate) fn play_taunt(&mut self, byte: u8, assets: &AssetManager, pattern: Option<&str>) {
        const COUNTRIES: [&str; 10] = ["am", "ko", "fr", "ge", "br", "li", "ir", "cu", "ru", "yu"];
        let number = byte & 0xF;
        if !(1..=8).contains(&number) {
            return;
        }
        let name = match pattern {
            Some(pattern) => taunt_filename(pattern, number),
            None => {
                let Some(country) = COUNTRIES.get(usize::from(byte >> 4)) else {
                    return;
                };
                format!("taunts\\tau{country}{number:02}.wav")
            }
        };
        if self.movie_held {
            return;
        }
        if let Some(output) = self.taunt_player.take() {
            output.player.stop();
        }

        let opus = self.clips.load_override(&name, |file| {
            assets
                .read_install_file(file)
                .map(std::borrow::Cow::Owned)
                .or_else(|| assets.get_ref(file).map(std::borrow::Cow::Borrowed))
        });
        let decoded = opus.or_else(|| match assets.read_install_file(&name) {
            Some(bytes) => decode_wav(&bytes, &name),
            None => assets
                .get_ref(&name)
                .and_then(|bytes| decode_wav(bytes, &name)),
        });
        let Some(decoded) = decoded else {
            log::debug!("Taunt {name} is missing");
            return;
        };
        self.taunt_stream_volume.set_target_immediate(VOLUME_SCALE);
        self.taunt_stream_volume.tick(self.now_ms);
        let Some(output) = self.start_voice_output(decoded, VOLUME_SCALE, SfxChannel::TauntStream)
        else {
            return;
        };
        self.taunt_player = Some(output);
    }

    pub(crate) fn taunt_stream_busy(&self) -> bool {
        self.taunt_player
            .as_ref()
            .is_some_and(|output| !output.player.empty())
    }

    fn stop_eva_stream(&mut self) {
        if !self.movie_held {
            self.drop_eva_stream();
        }
    }

    fn drop_eva_stream(&mut self) {
        if let Some(output) = self.eva_player.take() {
            output.player.stop();
            self.eva_ran_out = None;
            self.vox.stream_ended(self.now_ms);
        }
    }

    pub fn remove_eva(&mut self, event: &str, eva_registry: &EvaRegistry) {
        if let Some(entry) = eva_registry.entry(event) {
            self.vox.remove_from_queues(&entry.name);
        }
    }
    pub(crate) fn clear_eva_queues(&mut self) {
        self.vox.clear_all_queues();
    }
    pub(crate) fn stop_eva(&mut self, clear_queues: bool) {
        self.stop_eva_stream();
        self.vox.stop_all(clear_queues);
    }
    pub(crate) fn set_voc_enabled(&mut self, enabled: bool) {
        self.voc_enabled = enabled;
    }
    pub(crate) fn set_chrono_screen_active(&mut self, active: bool) {
        self.chrono_screen_active = active;
    }

    pub(crate) fn resume_eva_unless_chrono_screen(&mut self) {
        if !self.chrono_screen_active {
            self.vox.resume();
        }
    }
    pub(crate) fn set_eva_quiet(&mut self, quiet: bool) {
        self.eva_quiet = quiet;
    }
    pub(crate) fn suspend_eva(&mut self) {
        self.vox.suspend();
    }
    pub(crate) fn resume_eva(&mut self) {
        self.vox.resume();
    }

    pub(crate) fn set_eva_side(&mut self, side: i32, rules: &crate::rules::ruleset::RuleSet) {
        self.vox.set_side(side, rules);
    }

    pub(crate) fn set_trigger_eva_voice(&mut self, index: i32, registry: &EvaRegistry) {
        self.vox.set_trigger_voice(index, registry);
    }
    pub(crate) fn eva_entry_done(&self, index: i32, registry: &EvaRegistry) -> bool {
        registry
            .entry_by_index(index)
            .is_none_or(|entry| self.vox.entry_done(&entry.name))
    }
    pub(crate) fn current_eva_event(&self) -> Option<&str> {
        self.vox.current().map(|node| node.event.as_str())
    }
    pub(crate) fn mixer(&self) -> &rodio::mixer::Mixer {
        self._device.mixer()
    }

    fn eva_stream_busy(&self) -> bool {
        self.eva_player
            .as_ref()
            .is_some_and(|output| !output.player.empty())
    }

    pub fn advance_voice_queue(
        &mut self,
        eva_registry: &EvaRegistry,
        assets: &AssetManager,
        audio_index: Option<&crate::assets::audio_bag::AudioIndex>,
    ) {
        if self.eva_quiet {
            return;
        }
        let busy = self.eva_stream_busy();
        if !busy && self.eva_player.take().is_some() {

            let ran_out_ago = self
                .eva_ran_out
                .take()
                .and_then(|stamp| stamp.get().map(|at| at.elapsed().as_millis()))
                .map_or(0, |ago| u64::try_from(ago).unwrap_or(u64::MAX));
            self.vox
                .stream_ended(self.now_ms.saturating_sub(ran_out_ago));
        }
        let Some(node) = self.vox.take_next(self.now_ms, busy) else {
            return;
        };
        self.start_eva_node(node, eva_registry, assets, audio_index);
    }

    fn start_eva_node(
        &mut self,
        node: VoxNode,
        eva_registry: &EvaRegistry,
        assets: &AssetManager,
        audio_index: Option<&crate::assets::audio_bag::AudioIndex>,
    ) {

        let Some(sample) = self
            .vox
            .sample_for(&node, eva_registry)
            .filter(|sample| !sample.is_empty())
        else {
            return;
        };

        let Some(decoded) = self.clips.load(sample, assets, audio_index) else {
            log::debug!("EVA {} has no sample {}", node.event, sample);
            return;
        };

        debug_assert!(self.eva_player.is_none());
        self.eva_stream_volume.set_target_immediate(VOLUME_SCALE);
        self.eva_stream_volume.tick(self.now_ms);
        let Some(output) = self.start_voice_output(decoded, VOLUME_SCALE, SfxChannel::EvaStream)
        else {
            return;
        };
        let ran_out = Arc::new(OnceLock::new());
        let stamp = Arc::clone(&ran_out);
        output.player.append(EmptyCallback::new(Box::new(move || {
            let _ = stamp.set(crate::util::time::Instant::now());
        })));
        self.eva_ran_out = Some(ran_out);
        self.eva_player = Some(output);
        self.vox.started(node);
    }

    fn start_voice_output(
        &self,
        decoded: DecodedAudio,
        base_linear: i32,
        channel: SfxChannel,
    ) -> Option<LiveSfxOutput> {
        let PreparedSfxOutput {
            decoded,
            gain,
            initial_volume,
        } = PreparedSfxOutput::new(
            decoded,
            SfxOutputGain::new(base_linear, channel),
            self.output_scales(),
        );
        let channels = NonZero::new(decoded.channels)?;
        let sample_rate = NonZero::new(decoded.sample_rate)?;
        let source = playback::ClipSource::new(decoded.samples, channels, sample_rate);
        let player: Player = Player::connect_new(self._device.mixer());
        let output = LiveSfxOutput::new(player, gain, initial_volume);
        output.player.append(source);
        Some(output)
    }

    fn submit_request(
        &mut self,
        sound_id: &str,
        facts: EntryFacts,
        base_linear: i32,
        pan: i32,
        channel: SfxChannel,
    ) -> Option<EventId> {
        if !self.voc_enabled {
            return None;
        }
        let key = registry_key(sound_id);
        let event = self.arbiter.submit(
            &PlayRequest {
                key: key.clone(),
                facts,
                volume_linear: base_linear,
                pan,
            },
            self.now_ms,
        )?;
        let token = self
            .arbiter
            .event_token(event)
            .expect("new allocation has a serial");
        if let Some(observer) = &mut self.pcm_observer {
            observer.submitted(token, &key, None, 0, self.now_ms);
        }
        self.pending
            .insert(event, PendingPlayback::new(token, key, channel));
        Some(event)
    }

    pub(crate) fn service_device_outputs(&mut self, now_ms: u64) {
        self.now_ms = now_ms;
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        self.reopen_lost_output(now_ms);
        self.report_finished_outputs();
        self.tick_stream_volumes(now_ms);
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    pub(crate) fn set_output_choice(&mut self, choice: Option<rodio::cpal::DeviceId>) {
        self.health.set_choice(choice);
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    fn reopen_lost_output(&mut self, now_ms: u64) {
        if !self.health.reopen_due(now_ms) {
            return;
        }
        let (health, target) =
            crate::audio::output_health::OutputHealth::for_choice(self.health.choice());
        let Ok(device) = open_sfx_sink(&health, target) else {
            return;
        };
        log::info!("SFX output reopened");
        self.clear_sound_pool();

        self.drop_eva_stream();
        if let Some(output) = self.taunt_player.take() {
            output.player.stop();
        }
        self._device = device;
        self.health = health;
    }

    fn tick_stream_volumes(&mut self, now_ms: u64) {
        let eva_moved = self.eva_stream_volume.tick(now_ms);
        let taunt_moved = self.taunt_stream_volume.tick(now_ms);
        if !(eva_moved || taunt_moved) {
            return;
        }
        let scales = self.output_scales();
        for (output, volume) in [
            (self.eva_player.as_mut(), &self.eva_stream_volume),
            (self.taunt_player.as_mut(), &self.taunt_stream_volume),
        ] {
            if let Some(output) = output {
                output.gain.buffer_linear = volume.value();
                output.apply_scales(scales);
            }
        }
    }

    pub(crate) fn fade_streams_out(&mut self, now_ms: u64) {
        self.eva_stream_volume.set_target(0, now_ms);
        self.taunt_stream_volume.set_target(0, now_ms);
    }

    pub(crate) fn restore_stream_volumes(&mut self, now_ms: u64) {
        self.eva_stream_volume.set_target(VOLUME_SCALE, now_ms);
        self.taunt_stream_volume.set_target(VOLUME_SCALE, now_ms);
    }

    pub(crate) fn streams_settled(&self) -> bool {
        [
            (&self.eva_player, &self.eva_stream_volume),
            (&self.taunt_player, &self.taunt_stream_volume),
        ]
        .into_iter()
        .all(|(output, volume)| !(stream_playing(output) && volume.moving()))
    }

    pub(crate) fn service_events(
        &mut self,
        now_ms: u64,
        registry: &SoundRegistry,
        eva_registry: &EvaRegistry,
        assets: &AssetManager,
        audio_index: Option<&crate::assets::audio_bag::AudioIndex>,
        rng: &mut PlaybackDraws,
    ) {
        self.now_ms = now_ms;
        let applied_scales = self.output_scales();
        let actions = self.arbiter.update_tick(
            now_ms,
            &mut PendingSampleService {
                pending: &mut self.pending,
                live: &self.live,
                scales: applied_scales,
                registry,
                assets,
                audio_index,
                clips: &mut self.clips,
                rng,
                observer: self.pcm_observer.as_mut(),
            },
        );
        let scales = self.output_scales();
        for action in actions {
            match action {
                ArbiterAction::Start {
                    event,
                    volume_linear,
                    pan,
                    ..
                } => self.start_output(event, volume_linear, pan, now_ms),
                ArbiterAction::Gain {
                    event,
                    volume_linear,
                    pan,
                } => {
                    if let Some(output) = self.live.get_mut(&event) {
                        output.gain.base_linear = volume_linear;
                        output.apply_scales(scales);
                        if let Some(control) = &output.control {
                            control.set_pan(pan);
                        }
                    }
                }
                ArbiterAction::Decay { event } => {
                    if let Some(output) = self.live.get(&event)
                        && let (Some(control), Some(token)) = (&output.control, output.token)
                        && !control.release_to_decay()
                    {
                        self.arbiter.notify_playout_stopped(token);
                    }
                }
                ArbiterAction::Stop { event } => self.release_output(event),
            }
        }

        self.apply_live_output_scales();
        self.service_coordinate_sounds(registry);

        self.advance_voice_queue(eva_registry, assets, audio_index);
    }

    fn start_output(&mut self, event: EventId, volume_linear: i32, pan: i32, now_ms: u64) {
        let Some(mut pending) = self.pending.remove(&event) else {
            return;
        };
        let token = pending.token;
        if !self.arbiter.is_live_token(token) {
            return;
        }
        let shifts = pending.shifts.expect("channel admission precedes playback");
        let gain = SfxOutputGain {
            base_linear: volume_linear,
            buffer_linear: shifts.volume_linear(),
            channel: pending.channel,
        };
        let player = if let Some(observer) = self
            .pcm_observer
            .as_mut()
            .filter(|observer| observer.contains(token))
        {
            observer
                .connect_player(token, self._device.mixer(), now_ms)
                .expect("observed event")
        } else {
            Player::connect_new(self._device.mixer())
        };
        let mut output = LiveSfxOutput::new(player, gain, gain.effective(self.output_scales()));
        output.token = Some(token);
        if let Some((source, control)) = pending.source.take() {
            output.control = Some(control);
            output.player.append(source);
        } else if let Some(resolved) = pending.prepared.take() {
            let decoded = resolved.decoded;
            let (Some(channels), Some(rate)) = (
                NonZero::new(decoded.channels),
                NonZero::new(decoded.sample_rate),
            ) else {
                self.arbiter.stop(event);
                return;
            };
            if let Some(observer) = &mut self.pcm_observer {
                observer.samples(token, resolved.observed_samples, decoded.samples.len());
            }

            output
                .player
                .append(playback::ClipSource::new(decoded.samples, channels, rate).panned(pan));
        } else {
            self.arbiter.stop(event);
            return;
        }
        output.parked = Some(pending);
        self.live.insert(event, output);
    }

    fn report_finished_outputs(&mut self) {
        remember_empty_outputs(&self.live, &mut self.finished_ids);
        for index in 0..self.finished_ids.len() {
            let event = self.finished_ids[index];
            let Some(token) = self.output_token(event) else {
                continue;
            };
            let ring = self
                .live
                .get(&event)
                .and_then(|output| output.control.as_ref())
                .map(PlaybackControl::finish);
            let end = ring
                .as_ref()
                .map_or_else(PlayoutEnd::default, |(end, ..)| *end);
            if self.arbiter.notify_playout_ended(token, end, self.now_ms)
                && let Some(output) = self.live.remove(&event)
            {
                output.stop();
                if let Some(mut pending) = output.parked {
                    if let Some((_, loaded, cursor)) = ring {
                        pending.resume_after(loaded, cursor);
                    }
                    self.pending.insert(event, pending);
                }
                continue;
            }
            if let Some(observer) = &mut self.pcm_observer {
                observer.action(token, "completed", self.now_ms);
            }
            self.release_output(event);
        }
    }

    fn output_token(&self, event: EventId) -> Option<EventToken> {
        self.pending
            .get(&event)
            .map(|pending| pending.token)
            .or_else(|| self.live.get(&event).and_then(|output| output.token))
    }

    fn release_output(&mut self, event: EventId) {
        let token = self.output_token(event);
        if let (Some(observer), Some(token)) = (&mut self.pcm_observer, token) {
            observer.action(token, "stopped", self.now_ms);
        }
        self.pending.remove(&event);
        if let Some(output) = self.live.remove(&event) {
            output.stop();
        }
    }

    pub fn set_paused(&mut self, paused: bool, now_ms: u64) {
        self.now_ms = now_ms;
        if paused == self.paused {
            return;
        }
        self.paused = paused;
        let sounds = !paused || !self.chrono_screen_active;
        if sounds {
            self.game_pause_suspends_sounds = paused;
        }
        self.apply_pause_edge(paused, now_ms, sounds);
    }

    pub(crate) fn set_movie_held(&mut self, held: bool, now_ms: u64) {
        self.now_ms = now_ms;
        if held == self.movie_held {
            return;
        }
        self.movie_held = held;
        self.vox.set_paused(held);
        self.apply_output_pauses();
    }

    pub(crate) fn set_movie_sounds_suspended(&mut self, suspended: bool, now_ms: u64) {
        self.now_ms = now_ms;
        if suspended == self.movie_sounds_suspended {
            return;
        }
        self.movie_sounds_suspended = suspended;
        self.set_sounds_suspended(suspended, now_ms);
        self.apply_output_pauses();
    }

    fn apply_pause_edge(&mut self, entering: bool, now_ms: u64, suspend_sounds: bool) {
        self.vox.set_paused(entering);
        if suspend_sounds {
            self.set_sounds_suspended(entering, now_ms);
        }
        self.apply_output_pauses();
    }

    fn set_sounds_suspended(&mut self, entering: bool, now_ms: u64) {
        if entering {
            self.arbiter.suspend_all(now_ms);
            self.suspend_coordinate_sounds(now_ms);
        } else {
            self.resume_coordinate_sounds(now_ms);
            self.arbiter.resume_all(now_ms);
        }
    }

    fn streams_paused(&self) -> bool {
        self.movie_held || self.paused
    }

    fn apply_output_pauses(&self) {
        let voc_paused = self.movie_sounds_suspended || self.game_pause_suspends_sounds;
        for output in self.live.values() {
            if voc_paused {
                output.player.pause();
            } else {
                output.player.play();
            }
        }
        let streams_paused = self.streams_paused();
        for output in self.eva_player.iter().chain(self.taunt_player.iter()) {
            if streams_paused {
                output.player.pause();
            } else {
                output.player.play();
            }
        }
    }

    pub fn set_volume(&mut self, volume: f64) {
        let volume = volume.clamp(0.0, 1.0);
        self.sound_volume = volume;
        self.voice_volume = volume;
        self.apply_live_output_scales();
    }

    pub fn set_sound_volume(&mut self, volume: f64) {
        self.sound_volume = volume.clamp(0.0, 1.0);
        self.apply_live_output_scales();
    }

    pub fn set_voice_volume(&mut self, volume: f64) {
        self.voice_volume = volume.clamp(0.0, 1.0);
        self.apply_live_output_scales();
    }

    pub(crate) fn set_master_groups(&mut self, sound_master_linear: i32, eva_master_linear: i32) {
        if (sound_master_linear, eva_master_linear)
            == (self.sound_master_linear, self.eva_master_linear)
        {
            return;
        }
        self.sound_master_linear = sound_master_linear;
        self.eva_master_linear = eva_master_linear;
        self.apply_live_output_scales();
    }

    pub fn set_focus_output_active(&mut self, active: bool) {
        self.focus_output_scale = if active { 1.0 } else { 0.0 };
        self.apply_live_output_scales();
    }

    fn apply_live_output_scales(&self) {
        let scales = self.output_scales();
        for output in self
            .live
            .values()
            .chain(self.eva_player.iter())
            .chain(self.taunt_player.iter())
        {
            output.apply_scales(scales);
        }
    }

    pub fn pump_and_check_voices(
        &mut self,
        eva_registry: &EvaRegistry,
        assets: &AssetManager,
        audio_index: Option<&crate::assets::audio_bag::AudioIndex>,
    ) -> bool {
        self.advance_voice_queue(eva_registry, assets, audio_index);
        self.voices_active()
    }

    pub fn stop_all(&mut self) {

        let requests = std::mem::take(&mut self.coordinate_requests);
        for request in requests {
            self.stop_animation_sound(HandleOwner::Coordinate(request.id));
        }
        self.clear_sound_pool();

        self.voice_queue = VoiceQueue::new();

        self.movie_held = false;
        self.stop_eva_stream();

        if let Some(output) = self.taunt_player.take() {
            output.player.stop();
        }

        self.vox.reset_all();
        self.paused = false;
        self.game_pause_suspends_sounds = false;
        self.movie_sounds_suspended = false;
        self.voc_enabled = true;
        self.chrono_screen_active = false;
    }

    pub(crate) fn clear_sound_pool(&mut self) {
        self.live.copy_keys_into(&mut self.finished_ids);
        for index in 0..self.finished_ids.len() {
            let event = self.finished_ids[index];
            let token = self.output_token(event);
            if let (Some(observer), Some(token)) = (&mut self.pcm_observer, token) {
                observer.action(token, "stopped", self.now_ms);
            }
        }
        self.live.for_each_taken(|output| output.stop());
        self.pending.copy_keys_into(&mut self.finished_ids);
        for index in 0..self.finished_ids.len() {
            let event = self.finished_ids[index];
            let token = self.output_token(event);
            if let (Some(observer), Some(token)) = (&mut self.pcm_observer, token) {
                observer.action(token, "stopped", self.now_ms);
            }
        }
        self.pending.clear();
        self.arbiter.clear_for_world_replacement();
    }

    pub(crate) fn observe_pcm(&mut self, config: PcmObservationConfig) -> Result<(), &'static str> {
        if self.pcm_observer.is_some() {
            return Err("PCM observation is already active");
        }
        self.pcm_observer = Some(PcmObserver::new(config)?);
        Ok(())
    }

    pub(crate) fn set_pcm_observation_context(&mut self, context: PcmObservationContext) {
        if let Some(observer) = &mut self.pcm_observer {
            observer.context(context);
        }
    }

    pub(crate) fn observed_pcm_settled(&self) -> bool {
        self.pcm_observer.as_ref().is_some_and(|observer| {
            observer.settled()
                && observer.observed_tokens().all(|token| {
                    self.arbiter.is_token_retired(token)
                        && !self.pending.values().any(|pending| pending.token == token)
                        && !self.live.values().any(|output| output.token == Some(token))
                })
        })
    }

    pub(crate) fn finish_pcm_observation(&mut self) -> Option<PcmObservationReport> {
        self.pcm_observer.take().map(|mut observer| {
            let pending: Vec<_> = self.pending.values().map(|value| value.token).collect();
            let live: Vec<_> = self.live.values().filter_map(|value| value.token).collect();
            observer.snapshot(&self.arbiter, &pending, &live);
            let mut report = observer.finish();
            report.coordinate_request_count_at_finish = Some(self.coordinate_requests.len());
            report
        })
    }

    pub fn volume(&self) -> f64 {
        self.sound_volume
    }

    pub fn voice_volume(&self) -> f64 {
        self.voice_volume
    }

    pub fn looping_owners(&mut self) -> Vec<u64> {
        self.arbiter.loop_handle_owners()
    }

    pub fn loop_handle_sound_id(&self, owner: u64) -> Option<&str> {
        self.arbiter.loop_handle_key(HandleOwner::Positional(owner))
    }

    pub fn handle_sound_id(&self, owner: u64) -> Option<&str> {
        self.arbiter
            .handle_sound_key(HandleOwner::Positional(owner))
    }

    pub fn active_count(&self) -> usize {
        self.arbiter.live_event_count()
    }

    pub fn busy_channel_count(&self) -> usize {
        self.arbiter.busy_channel_count()
    }

    pub fn voices_active(&self) -> bool {
        self.vox.is_active(stream_playing(&self.eva_player))
    }
}

fn stream_playing(output: &Option<LiveSfxOutput>) -> bool {
    output
        .as_ref()
        .is_some_and(|output| !output.player.empty() && !output.player.is_paused())
}

fn registered_entry<'a>(sound_id: &str, registry: &'a SoundRegistry) -> Option<&'a SoundEntry> {
    registry.get(sound_id)
}

fn registry_key(sound_id: &str) -> String {
    sound_id.to_ascii_uppercase()
}

impl From<&SoundEntry> for EntryFacts {
    fn from(entry: &SoundEntry) -> Self {
        Self {
            priority: i32::from(entry.priority),
            limit: entry.limit,
            control: entry.control,
            loop_count: entry.loop_count,
            delay_ms: entry.delay_ms,
            entry_volume_linear: entry.volume_linear,
            samples_ok: !entry.sounds.is_empty() && entry.samples_resolved,
            samples_resolved: entry.samples_resolved,
        }
    }
}

fn entry_facts(sound_id: &str, registry: &SoundRegistry) -> EntryFacts {
    if let Some(entry) = registry.get(sound_id) {
        return EntryFacts::from(entry);
    }
    let defaults = registry.defaults();
    EntryFacts {
        priority: i32::from(defaults.priority),
        limit: defaults.limit,
        control: 0,
        loop_count: 0,
        delay_ms: (0, 0),
        entry_volume_linear: VOLUME_SCALE,
        samples_ok: true,
        samples_resolved: true,
    }
}

#[cfg(test)]
fn resolve_entry_playback(
    entry: &SoundEntry,
    rng: &mut impl SampleRng,
    load: impl FnMut(&str) -> Option<DecodedAudio>,
) -> Option<ResolvedPlayback> {
    resolve_entry_playback_pass(entry, rng, load, true, false)
}

#[cfg(test)]
fn resolve_entry_playback_pass(
    entry: &SoundEntry,
    rng: &mut impl SampleRng,
    mut load: impl FnMut(&str) -> Option<DecodedAudio>,
    plays_attack: bool,
    observe_samples: bool,
) -> Option<ResolvedPlayback> {
    let shifts = PlayShifts::draw(entry, rng);
    LoadedPlayback::load(entry, rng, &mut load)?.prepare(
        entry,
        rng,
        shifts,
        plays_attack,
        observe_samples,
    )
}

#[cfg(test)]
fn load_sfx(
    filename: &str,
    assets: &AssetManager,
    audio_index: Option<&crate::assets::audio_bag::AudioIndex>,
) -> Option<DecodedAudio> {
    ClipCache::default().load(filename, assets, audio_index)
}

fn decode_index_clip(
    filename: &str,
    index: &crate::assets::audio_bag::AudioIndex,
) -> Option<DecodedAudio> {
    let (entry, data) = index.get(filename)?;
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let bag_audio = crate::assets::audio_bag::decode_bag_audio(entry, data)?;

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let bag_audio = crate::assets::audio_bag::decode_bag_audio(entry, &data)?;
    let mut stereo = Vec::new();
    upmix_i16_to_f32_stereo(&mut stereo, &bag_audio.samples_i16, bag_audio.channels);
    Some(DecodedAudio {
        samples: stereo.into(),
        sample_rate: bag_audio.sample_rate,
        channels: 2,
        native_channels: bag_audio.channels,
        native_sample_bytes: if entry.is_16bit() || entry.is_ima_adpcm() {
            2
        } else {
            1
        },
    })
}

fn decode_opus_clip(data: &[u8], filename: &str) -> Option<DecodedAudio> {
    let Some(audio) = crate::assets::opus_file::decode(data) else {
        log::warn!("Sound {filename}: its .opus override is not mono or stereo Ogg Opus");
        return None;
    };
    let mut stereo = Vec::new();
    upmix_i16_to_f32_stereo(&mut stereo, &audio.samples_i16, audio.channels);
    Some(DecodedAudio {
        samples: stereo.into(),
        sample_rate: crate::assets::opus_file::OPUS_SAMPLE_RATE,
        channels: 2,
        native_channels: audio.channels,
        native_sample_bytes: 2,
    })
}

fn decode_archive_clip(filename: &str, assets: &AssetManager) -> Option<DecodedAudio> {
    let exact_name = format!("{}.wav", filename);
    let data: &[u8] = assets
        .get_ref(filename)
        .or_else(|| assets.get_ref(&exact_name))?;

    if data.len() >= 44 && &data[0..4] == b"RIFF" {
        return decode_wav(data, filename);
    }

    let (header, samples) = aud_file::decode_aud(data)?;
    if samples.is_empty() {
        return None;
    }

    let mut stereo = Vec::new();
    upmix_i16_to_f32_stereo(&mut stereo, &samples, 1);
    Some(DecodedAudio {
        samples: stereo.into(),
        sample_rate: header.sample_rate as u32,
        channels: 2,
        native_channels: 1,
        native_sample_bytes: 2,
    })
}

pub(crate) fn upmix_i16_to_f32_stereo(out: &mut Vec<f32>, samples: &[i16], channels: u16) {
    if channels >= 2 {
        out.reserve(samples.len());
        for &sample in samples {
            out.push(sample as f32 / 32768.0);
        }
    } else {
        out.reserve(samples.len() * 2);
        for &sample in samples {
            let sample = sample as f32 / 32768.0;
            out.push(sample);
            out.push(sample);
        }
    }
}

pub(crate) fn decode_wav(data: &[u8], filename: &str) -> Option<DecodedAudio> {
    let wav = crate::assets::wav_file::WavFile::parse(data)?;
    let Some(mut cursor) = crate::assets::wav_file::WavPcmCursor::new(&wav) else {
        log::trace!(
            "WAV: unsupported format tag {} ({}-bit) for {}",
            wav.format_tag,
            wav.bits_per_sample,
            filename
        );
        return None;
    };
    let mut pcm = Vec::new();
    let sample_cap = if wav.format_tag == 0x11 {
        wav.data
            .len()
            .saturating_mul(2)
            .saturating_add(usize::from(wav.channels.max(1)))
    } else if wav.bits_per_sample == 8 {
        wav.data.len()
    } else {
        wav.data.len() / 2
    };
    pcm.reserve(sample_cap);
    while cursor.decode_next(wav.data, &mut pcm) {}
    if pcm.is_empty() {
        return None;
    }
    let mut samples = Vec::new();
    upmix_i16_to_f32_stereo(&mut samples, &pcm, wav.channels);
    Some(DecodedAudio {
        samples: samples.into(),
        sample_rate: wav.sample_rate,
        channels: 2,
        native_channels: wav.channels,
        native_sample_bytes: if wav.format_tag == 0x11 {
            2
        } else {
            wav.bits_per_sample / 8
        },
    })
}

fn taunt_filename(pattern: &str, number: u8) -> String {
    let number = format!("{number:02}");
    if pattern.contains("~~") {
        pattern.replace("~~", &number)
    } else {
        pattern.replace("%02i", &number)
    }
}

#[cfg(all(test, tests_audio))]
mod tests;

#[cfg(all(test, tests_audio))]
mod country_taunt_tests {
    use super::taunt_filename;

    #[test]
    fn ares_and_stock_taunt_placeholders_both_take_the_number() {
        assert_eq!(
            taunt_filename("Taunts\tauam~~.wav", 3),
            "Taunts\tauam03.wav"
        );
        assert_eq!(
            taunt_filename("taunts\tauam%02i.wav", 8),
            "taunts\tauam08.wav"
        );
        assert_eq!(taunt_filename("taunts\\fixed.wav", 1), "taunts\\fixed.wav");
    }
}
