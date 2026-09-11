use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::Arc;

use crate::assets::asset_manager::AssetManager;
use crate::assets::aud_file;
use crate::assets::mix_archive::SharedBytes;
use crate::assets::opus_file::{self, OpusStream};
use crate::assets::wav_file::{WavFile, WavPcmCursor};
use crate::audio::custom_music::CustomMusicLibrary;
use crate::audio::sfx::upmix_i16_to_f32_stereo;
#[cfg(test)]
use crate::rules::ini_parser::IniFile;
#[cfg(test)]
use crate::rules::theme_ini::catalog_from_ini;
pub(crate) use crate::rules::theme_ini::missing_install_music;
use crate::rules::theme_ini::{ThemeCatalog, ThemeEntry};
use crate::util::native_x87::X87Chop53;

const MENU_THEME_SECTION: &str = "INTRO";

const SHUFFLE_TRIES: u32 = 1_000;

#[cfg(all(test, tests_audio))]
#[path = "theme_saved_tests.rs"]
mod saved_tests;

pub(crate) const THEME_NONE: i32 = -1;
pub(crate) const THEME_AUTO: i32 = -2;
pub(crate) const THEME_HOLD: i32 = -3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MusicOutputState {

    Unavailable,

    Idle,

    Playing,

    Ramping,

    Finished,

    Held,
}

impl MusicOutputState {
    fn stream_exists(self) -> bool {
        self != Self::Unavailable
    }

    pub(crate) fn playing(self) -> bool {
        matches!(self, Self::Playing | Self::Ramping)
    }

    fn after(self, action: &ThemeAction) -> Self {
        if !self.stream_exists() || self == Self::Held {
            return self;
        }
        let state = if action.start.is_some() {
            Self::Playing
        } else if action.stop_output {
            Self::Idle
        } else {
            self
        };
        if action.fade_out && state.playing() {
            Self::Ramping
        } else {
            state
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ThemeSlots {

    pub(crate) active: i32,

    pub(crate) retained: i32,

    pub(crate) pending: i32,
}

impl Default for ThemeSlots {
    fn default() -> Self {
        Self {
            active: THEME_NONE,
            retained: THEME_NONE,
            pending: THEME_NONE,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ThemeGates {
    pub(crate) launcher_audio_available: bool,
    pub(crate) startup_suppressed: bool,
}

pub(crate) struct PreparedTrack {
    pub(crate) stem: String,
    pub(crate) sample_rate: u32,

    pcm: Vec<f32>,
    pulled: usize,

    stream: Option<TrackStream>,
}

enum TrackStream {
    Wav(WavStream),

    Opus {
        stream: Box<OpusStream<SharedBytes>>,
        piece: Vec<i16>,
    },
}

struct WavStream {
    file: SharedBytes,
    payload: Range<usize>,
    channels: u16,
    cursor: WavPcmCursor,
    piece: Vec<i16>,
}

impl PreparedTrack {

    pub(crate) fn decoded(stem: String, samples: Vec<f32>, sample_rate: u32) -> Self {
        Self {
            stem,
            sample_rate,
            pcm: samples,
            pulled: 0,
            stream: None,
        }
    }

    pub(super) fn streamed(stem: &str, file: &SharedBytes) -> Option<Self> {
        let wav = WavFile::parse(file)?;
        let cursor = WavPcmCursor::new(&wav)?;
        if wav.sample_rate == 0 {
            return None;
        }
        let mut track = Self {
            stem: stem.to_string(),
            sample_rate: wav.sample_rate,
            pcm: Vec::new(),
            pulled: 0,
            stream: Some(TrackStream::Wav(WavStream {
                payload: wav.data_range(),
                channels: wav.channels,
                file: file.clone(),
                cursor,
                piece: Vec::new(),
            })),
        };
        track.decode_next();
        if track.exhausted() {
            return None;
        }
        file.read_ahead();
        Some(track)
    }

    pub(super) fn opus(stem: &str, file: &SharedBytes) -> Option<Self> {
        let stream = OpusStream::open(file.clone())?;
        let mut track = Self {
            stem: stem.to_string(),
            sample_rate: opus_file::OPUS_SAMPLE_RATE,
            pcm: Vec::new(),
            pulled: 0,
            stream: Some(TrackStream::Opus {
                stream: Box::new(stream),
                piece: Vec::new(),
            }),
        };
        track.decode_next();
        if track.exhausted() {
            return None;
        }
        file.read_ahead();
        Some(track)
    }

    pub(crate) fn exhausted(&self) -> bool {
        self.pulled >= self.pcm.len()
    }

    fn decode_next(&mut self) {
        let Some(stream) = self.stream.as_mut() else {
            return;
        };
        self.pcm.clear();
        self.pulled = 0;
        match stream {
            TrackStream::Wav(stream) => {
                stream.piece.clear();
                let payload = &stream.file[stream.payload.clone()];
                if stream.cursor.decode_next(payload, &mut stream.piece) {
                    upmix_i16_to_f32_stereo(&mut self.pcm, &stream.piece, stream.channels);
                    return;
                }
            }
            TrackStream::Opus { stream, piece } => {
                piece.clear();
                if stream.decode_next(piece) {
                    upmix_i16_to_f32_stereo(&mut self.pcm, &piece[..], stream.channels());
                    return;
                }
            }
        }
        self.stream = None;
    }
}

impl Iterator for PreparedTrack {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        let sample = *self.pcm.get(self.pulled)?;
        self.pulled += 1;
        if self.exhausted() {
            self.decode_next();
        }
        Some(sample)
    }
}

impl std::fmt::Debug for PreparedTrack {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedTrack")
            .field("stem", &self.stem)
            .field("sample_rate", &self.sample_rate)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Default)]
pub(crate) struct ThemeAction {
    pub(crate) stop_output: bool,
    pub(crate) start: Option<PreparedTrack>,

    pub(crate) fade_out: bool,
}

impl ThemeAction {
    fn then(mut self, next: Self) -> Self {
        self.stop_output |= next.stop_output;
        if next.start.is_some() {
            self.start = next.start;
        }
        self.fade_out |= next.fade_out;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct ThemeAllowContext {

    pub(crate) local_side: Option<i32>,

    pub(crate) campaign_scenario: Option<i32>,
}

#[derive(Debug)]
pub(crate) struct ThemeRuntime {
    catalog: Option<ThemeCatalog>,

    custom_music: Option<Arc<CustomMusicLibrary>>,

    custom_music_in_match: bool,

    resolved_sides: Vec<i32>,
    slots: ThemeSlots,

    score_volume: i32,

    global_repeat: bool,

    fading: bool,

    shuffle: bool,

    scenario_owns_pending: bool,
    allow_context: ThemeAllowContext,
}

impl Default for ThemeRuntime {
    fn default() -> Self {
        Self {
            catalog: None,
            custom_music: None,
            custom_music_in_match: false,
            resolved_sides: Vec::new(),
            slots: ThemeSlots::default(),
            score_volume: 255,
            global_repeat: false,
            fading: false,
            shuffle: false,
            scenario_owns_pending: false,
            allow_context: ThemeAllowContext::default(),
        }
    }
}

impl ThemeRuntime {

    pub(crate) fn set_custom_music(&mut self, library: Option<Arc<CustomMusicLibrary>>) {
        self.custom_music = library;
    }

    pub(crate) fn set_score_volume(&mut self, stored_volume: f32) {
        self.set_volume(X87Chop53::ftol_f64_low_masked(
            f64::from(stored_volume) * 255.0,
        ));
    }

    fn set_volume(&mut self, volume: i32) {
        self.score_volume = volume.min(255);
    }

    pub(crate) fn initialize_catalog(&mut self, assets: &AssetManager, gates: ThemeGates) {
        if self.catalog.is_none() {
            let catalog = ThemeCatalog::select(assets);
            let catalog = if gates.launcher_audio_available && !gates.startup_suppressed {
                catalog
            } else {
                catalog.without_scan()
            };
            self.resolved_sides = vec![-1; catalog.entries().len()];
            self.catalog = Some(catalog);
        }
    }

    pub(crate) fn catalog(&self) -> Option<&ThemeCatalog> {
        self.catalog.as_ref()
    }

    fn opus_sounds(&self) -> Arc<BTreeSet<String>> {
        self.catalog
            .as_ref()
            .map(|catalog| Arc::clone(catalog.opus_sounds()))
            .unwrap_or_default()
    }

    #[cfg(test)]
    fn with_entries(entries: Vec<ThemeEntry>) -> Self {
        Self {
            resolved_sides: vec![-1; entries.len()],
            catalog: Some(ThemeCatalog::from_entries_for_test(entries)),
            ..Default::default()
        }
    }

    pub(crate) fn entries(&self) -> &[ThemeEntry] {
        self.catalog.as_ref().map_or(&[], ThemeCatalog::entries)
    }

    #[cfg(test)]
    pub(crate) fn slots(&self) -> ThemeSlots {
        self.slots
    }

    pub(crate) fn saved_slots(&self) -> [i32; 2] {
        [self.slots.retained, self.slots.pending]
    }

    pub(crate) fn restore_saved_slots(
        &mut self,
        saved: [i32; 2],
        in_game_music: bool,
        assets: &AssetManager,
        gates: ThemeGates,
        physical: MusicOutputState,
        mut apply_output: impl FnMut(ThemeAction) -> MusicOutputState,
    ) {
        if !in_game_music {
            return;
        }
        let opus = self.opus_sounds();
        let mut prepare = |stem: &str| prepare_track(stem, assets, &opus);
        let played = self.play_song(saved[0], gates, physical, &mut prepare);
        let physical = apply_output(played);
        let queued = self.queue_song(saved[1], gates, physical);
        apply_output(queued);
    }

    pub(crate) fn current_song(&self) -> i32 {
        if self.slots.retained == THEME_NONE {
            self.slots.pending
        } else {
            self.slots.retained
        }
    }

    pub(crate) fn set_score_options(&mut self, repeat: bool, shuffle: bool) {
        self.global_repeat = repeat;
        self.shuffle = shuffle;
    }

    pub(crate) fn begin_scenario(
        &mut self,
        context: ThemeAllowContext,
        resolve_side: impl Fn(&str) -> Option<i32>,
    ) {

        self.custom_music_in_match = true;
        self.allow_context = context;
        self.resolved_sides = self
            .entries()
            .iter()
            .map(|entry| match entry.side_name.as_deref() {
                None => -1,
                Some(name) => resolve_side(name).unwrap_or(i32::MAX),
            })
            .collect();
    }

    fn admitted(&self, gates: ThemeGates) -> bool {
        self.catalog.is_some() && gates.launcher_audio_available && !gates.startup_suppressed
    }

    #[expect(clippy::wrong_self_convention, reason = "native ThemeClass::From_Name")]
    pub(crate) fn from_name(&self, name: &str) -> i32 {
        self.catalog
            .as_ref()
            .map_or(THEME_NONE, |catalog| catalog.from_name(name))
    }

    fn entry(&self, index: i32) -> Option<&ThemeEntry> {
        let retail_len = self
            .catalog
            .as_ref()
            .map_or(0, |catalog| catalog.entries().len()) as i32;
        if index < retail_len {
            return self.catalog.as_ref()?.entry(index);
        }
        let custom = self.custom_music.as_ref()?;
        usize::try_from(index - retail_len)
            .ok()
            .and_then(|offset| custom.entry(offset))
    }

    fn resolved_side(&self, index: i32) -> i32 {
        self.resolved_sides
            .get(index as usize)
            .copied()
            .unwrap_or(-1)
    }

    fn entry_repeats(&self, index: i32) -> bool {
        self.entry(index).is_some_and(|entry| entry.repeat)
    }

    pub(crate) fn is_allowed(&self, index: i32) -> bool {
        if index == THEME_HOLD || index == THEME_AUTO {
            return true;
        }

        let Some(entry) = self.entry(index) else {
            return false;
        };
        if !entry.available || !entry.normal {
            return false;
        }

        let side = self.resolved_side(index);
        if let Some(local_side) = self.allow_context.local_side
            && side != -1
            && local_side != side
        {
            return false;
        }
        if let Some(scenario) = self.allow_context.campaign_scenario
            && scenario < entry.scenario
        {
            return false;
        }
        true
    }

    fn next_song_in(
        &self,
        prev: i32,
        lo: i32,
        hi: i32,
        draw_main: &mut impl FnMut(i32, i32) -> i32,
    ) -> i32 {
        let count = hi - lo;
        if prev >= lo && (self.entry_repeats(prev) || self.global_repeat) {
            return prev;
        }
        if self.shuffle {
            let mut tries = 0u32;
            let mut draw;
            loop {
                draw = draw_main(lo, hi - 1);
                tries += 1;
                if tries >= SHUFFLE_TRIES {
                    break;
                }
                if draw != prev && self.is_allowed(draw) {
                    break;
                }
            }
            return if tries == SHUFFLE_TRIES { lo } else { draw };
        }
        let mut index = prev;
        let mut probes = count + 1;
        loop {
            index += 1;
            if index >= hi {
                index = lo;
            }
            probes -= 1;
            if probes == 0 {
                return lo;
            }
            if self.is_allowed(index) {
                return index;
            }
        }
    }

    fn in_match_playlist(&self) -> (i32, i32) {
        let retail_len = self
            .catalog
            .as_ref()
            .map_or(0, |catalog| catalog.entries().len()) as i32;
        let Some(custom) = self
            .custom_music
            .as_ref()
            .filter(|_| self.custom_music_in_match)
        else {
            return (0, retail_len);
        };
        if custom.exclusive() {
            (retail_len, retail_len + custom.len() as i32)
        } else {
            (0, retail_len + custom.len() as i32)
        }
    }

    fn next_song(&self, prev: i32, draw_main: &mut impl FnMut(i32, i32) -> i32) -> i32 {
        let (lo, hi) = self.in_match_playlist();
        self.next_song_in(prev, lo, hi, draw_main)
    }

    pub(crate) fn play_track(
        &mut self,
        track_name: &str,
        assets: &AssetManager,
        gates: ThemeGates,
        physical: MusicOutputState,
    ) -> ThemeAction {
        self.initialize_catalog(assets, gates);
        let index = self.from_name(track_name);
        let opus = self.opus_sounds();
        let mut prepare = |stem: &str| prepare_track(stem, assets, &opus);
        self.play_song(index, gates, physical, &mut prepare)
    }

    fn read_theme_name(&self, name: Option<&str>, default: i32) -> i32 {
        name.filter(|name| !name.is_empty())
            .map_or(default, |name| self.from_name(name))
    }

    pub(crate) fn play_ares_loading_theme<'a>(
        &mut self,
        names: impl IntoIterator<Item = Option<&'a str>>,
        assets: &AssetManager,
        gates: ThemeGates,
        physical: MusicOutputState,
    ) -> ThemeAction {
        self.initialize_catalog(assets, gates);
        let selected = names
            .into_iter()
            .fold(THEME_AUTO, |prior, name| self.read_theme_name(name, prior));
        let selected = if selected == THEME_AUTO {
            self.from_name("LOADING")
        } else {
            selected
        };
        let opus = self.opus_sounds();
        let mut prepare = |stem: &str| prepare_track(stem, assets, &opus);
        self.play_song(selected, gates, physical, &mut prepare)
    }

    pub(crate) fn play_menu_theme(
        &mut self,
        assets: &AssetManager,
        gates: ThemeGates,
        physical: MusicOutputState,
    ) -> ThemeAction {
        self.play_track(MENU_THEME_SECTION, assets, gates, physical)
    }

    pub(crate) fn request_scenario_theme(
        &mut self,
        requested_section: Option<&str>,
        assets: &AssetManager,
        gates: ThemeGates,
        physical: MusicOutputState,
    ) -> ThemeAction {
        self.initialize_catalog(assets, gates);
        let index = self.read_theme_name(requested_section.map(str::trim), THEME_NONE);
        let admitted = self.admitted(gates);
        let action = if index == THEME_NONE {
            self.stop(gates, true, physical)
        } else {
            self.queue_song(index, gates, physical)
        };
        self.scenario_owns_pending = admitted;
        action
    }

    pub(crate) fn main_tick(
        &mut self,
        in_game_music: bool,
        gates: ThemeGates,
        physical: MusicOutputState,
    ) -> ThemeAction {
        if !self.admitted(gates) || !physical.stream_exists() {
            return ThemeAction::default();
        }
        let current = self.current_song();
        if !in_game_music {
            if current != THEME_HOLD {
                let stopped = self.stop(gates, true, physical);
                let physical = physical.after(&stopped);
                return stopped.then(self.queue_song(THEME_HOLD, gates, physical));
            }
            ThemeAction::default()
        } else if current == THEME_NONE {
            self.queue_song(THEME_AUTO, gates, physical)
        } else {
            ThemeAction::default()
        }
    }

    pub(crate) fn enter_jol_lobby(
        &mut self,
        lobby_music: bool,
        gates: ThemeGates,
        physical: MusicOutputState,
    ) -> (ThemeAction, bool) {

        self.custom_music_in_match = false;
        let intro = self.from_name(MENU_THEME_SECTION);
        let mut action = ThemeAction::default();
        let mut physical = physical;
        if self.current_song() == intro {
            let queued = self.queue_song(THEME_HOLD, gates, physical);
            physical = physical.after(&queued);
            action = action.then(queued);
        }
        let saved_shuffle = std::mem::replace(&mut self.shuffle, true);
        action = action.then(self.jol_lobby_music_rule(lobby_music, gates, physical));
        (action, saved_shuffle)
    }

    pub(crate) fn jol_lobby_music_rule(
        &mut self,
        lobby_music: bool,
        gates: ThemeGates,
        physical: MusicOutputState,
    ) -> ThemeAction {
        let mut action = ThemeAction::default();
        if lobby_music {
            let intro = self.from_name(MENU_THEME_SECTION);
            let (playing, settled) = self.still_playing(physical);
            let physical = physical.after(&settled);
            action = action.then(settled);
            if !playing || self.current_song() == intro {
                let stopped = self.stop(gates, false, physical);
                let physical = physical.after(&stopped);
                action = action.then(stopped);
                action = action.then(self.queue_song(THEME_AUTO, gates, physical));
            }
        } else {
            action = action.then(self.queue_song(THEME_HOLD, gates, physical));
        }
        action
    }

    pub(crate) fn leave_jol_lobby(&mut self, saved_shuffle: bool) {
        self.shuffle = saved_shuffle;
    }

    pub(crate) fn still_playing(&self, physical: MusicOutputState) -> (bool, ThemeAction) {
        let mut action = ThemeAction::default();
        if physical.stream_exists() && self.fading && physical != MusicOutputState::Ramping {
            action.stop_output = true;
            return (false, action);
        }
        (physical.playing(), action)
    }

    fn start_fade(&mut self) -> ThemeAction {
        self.fading = true;

        ThemeAction {
            fade_out: true,
            ..Default::default()
        }
    }

    pub(crate) fn queue_song(
        &mut self,
        index: i32,
        gates: ThemeGates,
        physical: MusicOutputState,
    ) -> ThemeAction {
        if !self.admitted(gates) {
            return ThemeAction::default();
        }
        self.slots.pending = index;
        self.scenario_owns_pending = false;
        let mut action = ThemeAction::default();
        if index != THEME_NONE
            && index != THEME_AUTO
            && index != self.slots.retained
            && physical.stream_exists()
        {
            let playing;
            (playing, action) = self.still_playing(physical);
            if playing {
                action = action.then(self.start_fade());
            }
        }
        action
    }

    pub(crate) fn queue_then_stop_score_zero(
        &mut self,
        gates: ThemeGates,
        physical: MusicOutputState,
    ) -> ThemeAction {
        if !self.admitted(gates) {
            return ThemeAction::default();
        }
        let request = self.current_song();
        let queued = self.queue_song(request, gates, physical);
        let physical = physical.after(&queued);
        queued.then(self.stop(gates, false, physical))
    }

    pub(crate) fn play_selection(
        &mut self,
        index: i32,
        gates: ThemeGates,
        physical: MusicOutputState,
    ) -> ThemeAction {
        if !self.admitted(gates)
            || index < 0
            || !self.is_allowed(index)
            || self.current_song() == index
        {
            return ThemeAction::default();
        }
        let stopped = self.stop(gates, true, physical);
        let physical = physical.after(&stopped);
        stopped.then(self.queue_song(index, gates, physical))
    }

    pub(crate) fn stop_selection(
        &mut self,
        gates: ThemeGates,
        physical: MusicOutputState,
    ) -> ThemeAction {
        let stopped = self.stop(gates, true, physical);
        let physical = physical.after(&stopped);
        stopped.then(self.queue_song(THEME_HOLD, gates, physical))
    }

    pub(crate) fn stop(
        &mut self,
        gates: ThemeGates,
        fade: bool,
        physical: MusicOutputState,
    ) -> ThemeAction {
        if !self.admitted(gates) || self.slots.active == THEME_NONE {
            return ThemeAction::default();
        }
        let mut action = ThemeAction::default();
        if fade && physical.stream_exists() {
            let playing;
            (playing, action) = self.still_playing(physical);
            if playing {
                action = action.then(self.start_fade());
                self.slots = ThemeSlots::default();
                self.scenario_owns_pending = false;
                return action;
            }
        }
        self.slots = ThemeSlots::default();
        self.scenario_owns_pending = false;
        action.stop_output = true;
        action
    }

    pub(crate) fn cancel_scenario_theme_request(&mut self) {
        if self.scenario_owns_pending {
            self.slots.pending = THEME_NONE;
        }
        self.scenario_owns_pending = false;
    }

    pub(crate) fn update(
        &mut self,
        assets: &AssetManager,
        gates: ThemeGates,
        physical: MusicOutputState,
        draw_main: &mut impl FnMut(i32, i32) -> i32,
    ) -> ThemeAction {
        self.initialize_catalog(assets, gates);
        let custom = self.custom_music.clone();
        let opus = self.opus_sounds();
        let mut prepare = |stem: &str| {
            if let Some(rest) = stem.strip_prefix(crate::audio::custom_music::CUSTOM_STEM_PREFIX)
                && let Ok(index) = rest.parse::<usize>()
                && let Some((bytes, is_opus)) =
                    custom.as_ref().and_then(|library| library.file_at(index))
            {
                return prepare_file(stem, bytes, is_opus);
            }
            prepare_track(stem, assets, &opus)
        };
        self.ai(gates, physical, &mut prepare, draw_main)
    }

    fn ai(
        &mut self,
        gates: ThemeGates,
        physical: MusicOutputState,
        prepare: &mut impl FnMut(&str) -> Option<PreparedTrack>,
        draw_main: &mut impl FnMut(i32, i32) -> i32,
    ) -> ThemeAction {
        if !self.admitted(gates) || self.score_volume <= 0 {
            return ThemeAction::default();
        }
        let (playing, mut action) = self.still_playing(physical);
        if playing {
            return action;
        }

        let pending = self.slots.pending;
        if pending == THEME_NONE || pending == THEME_HOLD {
            return action;
        }
        self.scenario_owns_pending = false;
        let index = if pending == THEME_AUTO {
            self.next_song(self.slots.retained, draw_main)
        } else {
            pending
        };

        let physical = match physical {
            MusicOutputState::Unavailable | MusicOutputState::Held => physical,
            _ => MusicOutputState::Idle,
        };
        action = action.then(self.play_song(index, gates, physical, prepare));

        self.slots.pending = THEME_AUTO;
        action
    }

    fn play_song(
        &mut self,
        index: i32,
        gates: ThemeGates,
        physical: MusicOutputState,
        prepare: &mut impl FnMut(&str) -> Option<PreparedTrack>,
    ) -> ThemeAction {
        if !self.admitted(gates) {
            return ThemeAction::default();
        }
        let mut action = ThemeAction::default();
        if physical.stream_exists() {
            let playing;
            (playing, action) = self.still_playing(physical);
            if playing && self.slots.retained == index {
                return action;
            }
        }

        if self.slots.active != THEME_NONE {
            self.slots = ThemeSlots::default();
            action.stop_output = true;
        }
        self.fading = false;
        if index == THEME_NONE || index == THEME_HOLD {
            return action;
        }

        if index >= 0 && self.score_volume > 0 {
            self.slots.retained = index;
            if physical == MusicOutputState::Held {

                self.slots.active = index;
            } else if physical.stream_exists() {
                let stem = self.entry(index).map(|entry| entry.sound.clone());
                match stem.as_deref().and_then(prepare) {
                    Some(prepared) => {
                        action.start = Some(prepared);
                        self.slots.active = index;
                    }
                    None => {

                        self.slots.active = index;
                    }
                }
            } else {
                self.slots.active = THEME_NONE;
            }
            if !self.global_repeat && !self.entry_repeats(index) {
                return action;
            }
        }

        self.slots.pending = index;
        self.scenario_owns_pending = false;
        action
    }
}

fn prepare_track(
    track_name: &str,
    assets: &AssetManager,
    opus: &BTreeSet<String>,
) -> Option<PreparedTrack> {
    if !opus.is_empty()
        && opus.contains(&track_name.to_ascii_lowercase())
        && let Some(file) = assets.get_shared(&opus_file::override_name(track_name))
        && let Some(track) = PreparedTrack::opus(track_name, &file)
    {
        return Some(track);
    }
    for filename in [format!("{track_name}.wav"), format!("{track_name}.aud")] {
        let Some(file) = assets.get_shared(&filename) else {
            continue;
        };
        if let Some(track) = prepare_bytes(track_name, &file) {
            return Some(track);
        }
    }
    if first_report_of_missing_track(track_name) {
        log::warn!("Music track not found: resolved='{track_name}'");
    }
    None
}

pub(crate) fn track_bytes_loadable(bytes: &SharedBytes, opus: bool) -> bool {
    prepare_file("", bytes, opus).is_some()
}

fn prepare_file(track_name: &str, file: &SharedBytes, opus: bool) -> Option<PreparedTrack> {
    if opus {
        PreparedTrack::opus(track_name, file)
    } else {
        prepare_bytes(track_name, file)
    }
}

fn prepare_bytes(track_name: &str, file: &SharedBytes) -> Option<PreparedTrack> {
    if let Some(track) = PreparedTrack::streamed(track_name, file) {
        return Some(track);
    }
    let (header, samples) = aud_file::decode_aud(file)?;
    if samples.is_empty() || header.sample_rate == 0 {
        return None;
    }
    let mut stereo = Vec::new();
    upmix_i16_to_f32_stereo(&mut stereo, &samples, header.channels());
    Some(PreparedTrack::decoded(
        track_name.to_string(),
        stereo,
        u32::from(header.sample_rate),
    ))
}

fn first_report_of_missing_track(track_name: &str) -> bool {
    static REPORTED: std::sync::Mutex<std::collections::BTreeSet<String>> =
        std::sync::Mutex::new(std::collections::BTreeSet::new());
    REPORTED
        .lock()
        .is_ok_and(|mut reported| reported.insert(track_name.to_ascii_lowercase()))
}

#[cfg(all(test, tests_audio))]
mod missing_track_tests {
    use super::first_report_of_missing_track;

    #[test]
    fn a_missing_track_is_reported_once() {
        assert!(first_report_of_missing_track("jim_test_absent_track"));
        assert!(!first_report_of_missing_track("jim_test_absent_track"));
        assert!(!first_report_of_missing_track("JIM_TEST_ABSENT_TRACK"));
    }
}

#[cfg(all(test, tests_audio))]
mod tests {
    use super::*;
    use crate::sim::rng::SimRng;

    const STOCK_SHAPED: &str = "[Themes]\n1=INTRO\n2=;Grinder\n14=SCORE\n15=LOADING\n\
        16=CREDITS\n17=RA2Options\n19=\n21=BrainFreeze\n22=Drok\n23=Deceiver\n24=PhatAttack\n\
        [INTRO]\nName=THEME:Intro\nSound=Drok\nNormal=no\nRepeat=yes\n\
        [LOADING]\nSound=Bully\nNormal=no\nRepeat=yes\n\
        [CREDITS]\nSound=OptionX\nNormal=no\nRepeat=yes\n\
        [SCORE]\nSound=ScoreX\nNormal=no\nRepeat=yes\n\
        [BrainFreeze]\nSound=BrainFre\nNormal=yes\n\
        [Drok]\nSound=Drok\nNormal=yes\n\
        [Deceiver]\nSound=$Deceiver\nNormal=yes\nSide=Soviet\n\
        [PhatAttack]\nSound=PhatAtta\nNormal=yes\nScenario=3\n";

    fn gates(enabled: bool) -> ThemeGates {
        ThemeGates {
            launcher_audio_available: enabled,
            startup_suppressed: false,
        }
    }

    fn stock_runtime() -> ThemeRuntime {
        let mut entries = catalog_from_ini(&IniFile::from_str(STOCK_SHAPED));
        for entry in &mut entries {
            entry.available = !entry.sound.is_empty();
        }
        ThemeRuntime::with_entries(entries)
    }

    fn prepared(stem: &str) -> Option<PreparedTrack> {
        Some(PreparedTrack::decoded(
            stem.to_string(),
            vec![0.0, 0.0],
            22_050,
        ))
    }

    fn no_draw(_low: i32, _high: i32) -> i32 {
        panic!("this Theme path must not draw Main")
    }

    #[test]
    fn entering_jol_cuts_intro_and_shuffles_until_leaving() {
        let mut theme = stock_runtime();
        let mut ok = |stem: &str| prepared(stem);
        theme.play_song(0, gates(true), MusicOutputState::Idle, &mut ok);
        assert_eq!(theme.current_song(), 0, "INTRO plays");
        let (action, saved) = theme.enter_jol_lobby(true, gates(true), MusicOutputState::Playing);
        assert!(!saved, "stock IsScoreShuffle is off");

        assert!(
            action.stop_output,
            "Stop(0) cuts INTRO without waiting for the fade"
        );
        assert_eq!(theme.slots().pending, THEME_AUTO);

        let mut main = SimRng::new(0);
        let started = theme.ai(
            gates(true),
            MusicOutputState::Idle,
            &mut ok,
            &mut |low, high| main.next_range_i32_inclusive(low, high),
        );
        let stem = started
            .start
            .map(|track| track.stem)
            .expect("a lobby track");
        assert_ne!(theme.current_song(), 0, "{stem}");
        assert!(theme.shuffle);
        theme.leave_jol_lobby(saved);
        assert!(!theme.shuffle);
    }

    #[test]
    fn jol_without_lobby_music_holds_the_current_song() {
        let mut theme = stock_runtime();
        let mut ok = |stem: &str| prepared(stem);
        theme.play_song(0, gates(true), MusicOutputState::Idle, &mut ok);
        let (action, _) = theme.enter_jol_lobby(false, gates(true), MusicOutputState::Playing);
        assert!(!action.stop_output);
        assert_eq!(theme.slots().pending, THEME_HOLD);
    }

    #[test]
    fn jol_music_rule_keeps_a_playing_song_and_holds_without_lobby_music() {

        let mut theme = stock_runtime();
        let mut ok = |stem: &str| prepared(stem);
        theme.play_song(1, gates(true), MusicOutputState::Idle, &mut ok);
        let action = theme.jol_lobby_music_rule(true, gates(true), MusicOutputState::Playing);
        assert!(!action.stop_output, "a playing non-INTRO song stays");
        assert_eq!(theme.current_song(), 1);
        let action = theme.jol_lobby_music_rule(false, gates(true), MusicOutputState::Playing);
        assert!(!action.stop_output);
        assert_eq!(theme.slots().pending, THEME_HOLD, "Queue(-3)");

        theme.jol_lobby_music_rule(true, gates(true), MusicOutputState::Ramping);
        assert_eq!(theme.current_song(), 1);

        let action = theme.jol_lobby_music_rule(true, gates(true), MusicOutputState::Idle);
        assert!(action.stop_output);
        assert_eq!(theme.slots().pending, THEME_AUTO);
    }

    #[test]
    fn catalog_is_index_keyed_in_themes_order_with_per_entry_repeat() {
        let theme = stock_runtime();
        let keys: Vec<&str> = theme.entries().iter().map(|e| e.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "INTRO",
                "SCORE",
                "LOADING",
                "CREDITS",
                "RA2Options",
                "BrainFreeze",
                "Drok",
                "Deceiver",
                "PhatAttack"
            ]
        );
        let intro = &theme.entries()[0];
        let drok = &theme.entries()[6];
        assert_eq!(intro.sound, "Drok");
        assert!(intro.repeat && !intro.normal);
        assert_eq!(drok.sound, "Drok");
        assert!(
            !drok.repeat && drok.normal,
            "Repeat= belongs to the entry, not the stem"
        );
        let options = &theme.entries()[4];
        assert_eq!(options.sound, "");
        assert!(options.normal && !options.available);
        assert_eq!(theme.entries()[7].sound, "Deceiver", "leading $ stripped");
        assert_eq!(theme.entries()[7].side_name.as_deref(), Some("Soviet"));
        assert_eq!(theme.entries()[8].scenario, 3);
        assert_eq!(theme.from_name("intro"), 0);
        assert_eq!(theme.from_name("Drok"), 6);
        assert_eq!(
            theme.from_name("BrainFre"),
            -1,
            "Sound= stems are not aliases"
        );
        assert_eq!(theme.from_name(""), -1);
    }

    #[test]
    fn a_prepared_song_decodes_one_piece_and_streams_the_whole_decode() {
        let dir = std::env::temp_dir().join(format!("jimao-theme-stream-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("test asset dir");
        let wav = |tag: u16, channels: u16, block_align: u16, bits: u16, data: &[u8]| {
            let mut file = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0".to_vec();
            file.extend(tag.to_le_bytes());
            file.extend(channels.to_le_bytes());
            file.extend(22_050u32.to_le_bytes());
            file.extend(0u32.to_le_bytes());
            file.extend(block_align.to_le_bytes());
            file.extend(bits.to_le_bytes());
            file.extend(b"data");
            file.extend((data.len() as u32).to_le_bytes());
            file.extend(data);
            file
        };

        let mut ima = Vec::with_capacity(3);
        for block in 0..3u8 {
            ima.extend([0x00, 0x10 * (block + 1), 10, 0, 0x00, 0xF0, 20, 0]);
            ima.extend((0..16u8).map(|i| block.wrapping_mul(37).wrapping_add(i * 11)));
        }
        ima.extend([0x34, 0x12, 30, 0, 0xCD, 0xAB, 40, 0, 0x5A, 0xA5, 0x3C, 0xC3]);

        let pcm: Vec<u8> = (0..5_001u32).map(|i| (i * 7) as u8).collect();
        for (name, file, first_piece, total) in [
            ("Ima", wav(0x11, 2, 24, 4, &ima), 34, 4 * 34),
            ("Pcm", wav(1, 1, 2, 16, &pcm), 2 * 2048, 2 * 2500),
        ] {
            std::fs::write(dir.join(format!("{name}.wav")), &file).expect("write wav");
            let assets = AssetManager::from_loose_root_for_test(&dir);
            let mut track = prepare_track(name, &assets, &BTreeSet::new()).expect("song prepares");
            assert_eq!(track.pcm.len(), first_piece, "{name} decodes one piece");
            let whole = crate::audio::sfx::decode_wav(&file, name).unwrap().samples;
            assert_eq!(whole.len(), total);
            for (index, &want) in whole.iter().enumerate() {
                assert!(!track.exhausted(), "{name} ended early at {index}");
                assert_eq!(track.next(), Some(want), "{name} sample {index}");
            }
            assert!(track.exhausted());
            assert_eq!(track.next(), None);
        }
        std::fs::remove_dir_all(dir).expect("remove theme test assets");
    }

    #[test]
    #[ignore = "slow; run when changing what it covers"]
    fn retail_ra2_music_reaches_catalog_and_shared_decoder() {
        let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let mut theme = ThemeRuntime::default();
        theme.initialize_catalog(&assets, gates(true));
        let yr_keys = [
            "INTRO",
            "SCORE",
            "LOADING",
            "CREDITS",
            "RA2Options",
            "BrainFreeze",
            "Drok",
            "Deceiver",
            "PhatAttack",
            "BullyKit",
            "DefendTheBase",
            "Tactics",
            "TranceLVania",
        ];
        let ra2_keys = [
            "Grinder",
            "Power",
            "Fortification",
            "InDeep",
            "Tension",
            "EagleHunter",
            "IndustroFunk",
            "200Meters",
            "BlowItUp",
            "Destroy",
            "Burn",
            "Motorized",
            "HM2",
        ];
        let keys: Vec<&str> = theme
            .entries()
            .iter()
            .map(|entry| entry.key.as_str())
            .collect();
        assert_eq!(&keys[..yr_keys.len()], &yr_keys);
        assert_eq!(&keys[yr_keys.len()..], &ra2_keys);
        assert_eq!(
            theme
                .entries()
                .iter()
                .enumerate()
                .filter(|(index, _)| theme.is_allowed(*index as i32))
                .count(),
            21,
        );
        assert_eq!(theme.entries()[0].sound, "Drok");
        assert_eq!(theme.entries()[1].sound, "ScoreX");
        assert_eq!(theme.entries()[2].sound, "Bully");
        assert_eq!(theme.entries()[3].sound, "OptionX");
        let csf = crate::assets::csf_file::CsfFile::from_bytes(
            assets.get_ref("ra2md.csf").expect("retail string table"),
        )
        .expect("retail CSF parses");

        for (offset, key) in ra2_keys.iter().enumerate() {
            let index = yr_keys.len() + offset;
            let entry = &theme.entries()[index];
            assert_eq!(theme.from_name(key), index as i32);
            assert!(
                theme.is_allowed(index as i32),
                "{key} reaches the Sound list"
            );
            assert!(entry.duration_seconds > 0, "{key} has retail WAV duration");
            assert!(
                csf.get(&entry.name_key).is_some(),
                "{key} has its retail display name"
            );
            assert_eq!(
                assets
                    .resolve_ref(&format!("{}.wav", entry.sound))
                    .unwrap()
                    .source_archive,
                "theme.mix",
                "{key} resolves from original RA2 music",
            );
            let prepared =
                prepare_track(&entry.sound, &assets, &BTreeSet::new()).expect("RA2 music decodes");
            assert_eq!(prepared.sample_rate, 22_050);
            let file = assets.get_ref(&format!("{}.wav", entry.sound)).unwrap();
            let whole = crate::audio::sfx::decode_wav(file, key).unwrap().samples;
            assert!(
                prepared.eq(whole.iter().copied()),
                "{key} streams its whole decode"
            );
        }
        let intro = assets
            .resolve_ref("Drok.wav")
            .expect("YR INTRO remains available");
        assert_eq!(intro.source_archive, "thememd.mix");
    }

    #[test]
    fn is_allowed_filters_availability_normal_side_and_campaign_scenario() {
        let mut theme = stock_runtime();
        assert!(theme.is_allowed(THEME_AUTO) && theme.is_allowed(THEME_HOLD));
        assert!(!theme.is_allowed(99));
        assert!(!theme.is_allowed(0), "Normal=no");
        assert!(!theme.is_allowed(4), "file unavailable");
        assert!(theme.is_allowed(5));

        theme.begin_scenario(
            ThemeAllowContext {
                local_side: Some(0),
                campaign_scenario: None,
            },
            |name| (name == "Soviet").then_some(1),
        );
        assert!(!theme.is_allowed(7));
        assert!(theme.is_allowed(8), "Scenario= ignored outside campaign");
        theme.begin_scenario(
            ThemeAllowContext {
                local_side: Some(1),
                campaign_scenario: Some(2),
            },
            |name| (name == "Soviet").then_some(1),
        );
        assert!(theme.is_allowed(7));
        assert!(!theme.is_allowed(8), "campaign scenario 2 < Scenario=3");
        theme.begin_scenario(
            ThemeAllowContext {
                local_side: Some(1),
                campaign_scenario: None,
            },
            |_| None,
        );
        assert!(!theme.is_allowed(7), "unknown Side= never matches");
        theme.begin_scenario(ThemeAllowContext::default(), |_| None);
        assert!(
            theme.is_allowed(7),
            "no player (shell) skips the Side= gate"
        );
    }

    #[test]
    fn cyclic_next_song_starts_after_prev_and_honors_repeat() {
        let mut theme = stock_runtime();
        assert_eq!(
            theme.next_song(-1, &mut no_draw),
            5,
            "first allowed after -1 is BrainFreeze"
        );
        assert_eq!(theme.next_song(5, &mut no_draw), 6);
        assert_eq!(
            theme.next_song(8, &mut no_draw),
            5,
            "wraps past the shell-only entries"
        );
        assert_eq!(theme.next_song(0, &mut no_draw), 0, "INTRO repeats");
        theme.set_score_options(true, false);
        assert_eq!(
            theme.next_song(5, &mut no_draw),
            5,
            "global repeat returns prev"
        );
        let empty = ThemeRuntime::with_entries(Vec::new());
        assert_eq!(empty.next_song(-1, &mut no_draw), 0);
    }

    #[test]
    fn start_scenario_hand_off_loading_then_fade_then_first_allowed() {
        let mut theme = stock_runtime();
        let mut ok = prepared;

        let action = theme.play_song(0, gates(true), MusicOutputState::Idle, &mut ok);
        assert_eq!(action.start.as_ref().map(|p| p.stem.as_str()), Some("Drok"));
        assert_eq!(
            theme.slots(),
            ThemeSlots {
                active: 0,
                retained: 0,
                pending: 0
            }
        );

        let loading = theme.from_name("LOADING");
        let action = theme.play_song(loading, gates(true), MusicOutputState::Playing, &mut ok);
        assert!(action.stop_output);
        assert_eq!(
            action.start.as_ref().map(|p| p.stem.as_str()),
            Some("Bully")
        );
        assert_eq!(
            theme.slots(),
            ThemeSlots {
                active: 2,
                retained: 2,
                pending: 2
            }
        );

        let action = theme.stop(gates(true), true, MusicOutputState::Playing);
        assert!(!action.stop_output && action.fade_out);
        assert!(theme.fading);
        assert_eq!(theme.slots(), ThemeSlots::default());

        theme.main_tick(true, gates(true), MusicOutputState::Playing);
        assert_eq!(theme.slots().pending, THEME_AUTO);

        let action = theme.ai(
            gates(true),
            MusicOutputState::Ramping,
            &mut ok,
            &mut no_draw,
        );
        assert!(!action.stop_output && action.start.is_none());

        let action = theme.ai(
            gates(true),
            MusicOutputState::Playing,
            &mut ok,
            &mut no_draw,
        );
        assert!(action.stop_output);
        assert_eq!(
            action.start.as_ref().map(|p| p.stem.as_str()),
            Some("BrainFre")
        );
        assert_eq!(
            theme.slots(),
            ThemeSlots {
                active: 5,
                retained: 5,
                pending: THEME_AUTO
            }
        );
        assert!(!theme.fading);

        let action = theme.ai(
            gates(true),
            MusicOutputState::Finished,
            &mut ok,
            &mut no_draw,
        );
        assert_eq!(action.start.as_ref().map(|p| p.stem.as_str()), Some("Drok"));
        assert_eq!(
            theme.slots(),
            ThemeSlots {
                active: 6,
                retained: 6,
                pending: THEME_AUTO
            }
        );
    }

    #[test]
    fn held_stream_moves_theme_on_without_starting_a_track() {
        let mut theme = stock_runtime();
        let mut ok = prepared;
        theme.queue_song(5, gates(true), MusicOutputState::Idle);
        theme.ai(gates(true), MusicOutputState::Idle, &mut ok, &mut no_draw);
        let mut refused = |_: &str| -> Option<PreparedTrack> { panic!("held: nothing decodes") };
        let action = theme.ai(
            gates(true),
            MusicOutputState::Held,
            &mut refused,
            &mut no_draw,
        );
        assert!(action.start.is_none());
        assert_eq!(
            theme.slots(),
            ThemeSlots {
                active: 6,
                retained: 6,
                pending: THEME_AUTO
            }
        );
        let action = theme.ai(
            gates(true),
            MusicOutputState::Playing,
            &mut ok,
            &mut no_draw,
        );
        assert!(action.start.is_none() && !action.stop_output);
    }

    #[test]
    fn scenario_with_basic_theme_queues_and_fades_the_loading_track() {
        let mut theme = stock_runtime();
        let mut ok = prepared;
        theme.play_song(2, gates(true), MusicOutputState::Idle, &mut ok);
        let action = theme.queue_song(7, gates(true), MusicOutputState::Playing);
        assert!(!action.stop_output);
        assert!(theme.fading);
        assert_eq!(theme.slots().pending, 7);
        let action = theme.ai(
            gates(true),
            MusicOutputState::Playing,
            &mut ok,
            &mut no_draw,
        );
        assert!(action.stop_output);
        assert_eq!(
            theme.slots(),
            ThemeSlots {
                active: 7,
                retained: 7,
                pending: THEME_AUTO
            }
        );
    }

    #[test]
    fn main_tick_in_game_music_off_holds_with_fade_and_minus_three() {
        let mut theme = stock_runtime();
        let mut ok = prepared;
        theme.play_song(5, gates(true), MusicOutputState::Idle, &mut ok);
        theme.main_tick(false, gates(true), MusicOutputState::Playing);
        assert!(theme.fading);
        assert_eq!(
            theme.slots(),
            ThemeSlots {
                active: -1,
                retained: -1,
                pending: THEME_HOLD
            }
        );
        let before = theme.slots();
        theme.main_tick(false, gates(true), MusicOutputState::Playing);
        assert_eq!(theme.slots(), before);
        let action = theme.ai(
            gates(true),
            MusicOutputState::Playing,
            &mut ok,
            &mut no_draw,
        );
        assert!(action.stop_output && action.start.is_none());
        assert_eq!(theme.slots().pending, THEME_HOLD, "-3 is never consumed");
    }

    #[test]
    fn queue_sentinels_and_same_retained_track_do_not_fade() {
        let mut theme = stock_runtime();
        theme.slots = ThemeSlots {
            active: 5,
            retained: 5,
            pending: THEME_HOLD,
        };
        for request in [THEME_NONE, THEME_AUTO, 5] {
            theme.queue_song(request, gates(true), MusicOutputState::Playing);
            assert_eq!(theme.slots().pending, request);
            assert!(!theme.fading);
        }
        let action = theme.queue_song(THEME_HOLD, gates(true), MusicOutputState::Playing);
        assert!(theme.fading && action.fade_out);
    }

    #[test]
    fn play_same_retained_while_playing_is_a_no_op_and_failed_gates_preserve_slots() {
        let mut theme = stock_runtime();
        let mut ok = prepared;
        theme.play_song(5, gates(true), MusicOutputState::Idle, &mut ok);
        let before = theme.slots();
        let action = theme.play_song(5, gates(true), MusicOutputState::Playing, &mut ok);
        assert!(action.start.is_none() && !action.stop_output);
        assert_eq!(theme.slots(), before);

        let action = theme.queue_song(7, gates(false), MusicOutputState::Playing);
        assert!(!action.stop_output && action.start.is_none());
        assert_eq!(theme.slots(), before);
        let suppressed = ThemeGates {
            launcher_audio_available: true,
            startup_suppressed: true,
        };
        theme.stop(suppressed, false, MusicOutputState::Playing);
        assert_eq!(theme.slots(), before);
    }

    #[test]
    fn play_sentinels_stop_and_auto_sets_pending() {
        let mut theme = stock_runtime();
        let mut ok = prepared;
        theme.play_song(5, gates(true), MusicOutputState::Idle, &mut ok);
        let action = theme.play_song(THEME_NONE, gates(true), MusicOutputState::Playing, &mut ok);
        assert!(action.stop_output);
        assert_eq!(theme.slots(), ThemeSlots::default());
        theme.play_song(5, gates(true), MusicOutputState::Idle, &mut ok);
        let action = theme.play_song(THEME_AUTO, gates(true), MusicOutputState::Playing, &mut ok);
        assert!(action.stop_output);
        assert_eq!(
            theme.slots(),
            ThemeSlots {
                active: -1,
                retained: -1,
                pending: THEME_AUTO
            }
        );
    }

    #[test]
    fn ai_ignores_none_hold_and_device_gate_and_restores_auto_after_failure() {
        let mut theme = stock_runtime();
        let mut ok = prepared;
        theme.slots = ThemeSlots {
            active: 5,
            retained: 5,
            pending: THEME_NONE,
        };
        theme.ai(
            gates(true),
            MusicOutputState::Finished,
            &mut ok,
            &mut no_draw,
        );
        assert_eq!(
            theme.slots(),
            ThemeSlots {
                active: 5,
                retained: 5,
                pending: THEME_NONE
            }
        );
        theme.slots.pending = THEME_HOLD;
        theme.ai(
            gates(true),
            MusicOutputState::Finished,
            &mut ok,
            &mut no_draw,
        );
        assert_eq!(theme.slots().pending, THEME_HOLD);
        theme.slots.pending = THEME_AUTO;
        theme.ai(
            gates(false),
            MusicOutputState::Unavailable,
            &mut ok,
            &mut no_draw,
        );
        assert_eq!(
            theme.slots(),
            ThemeSlots {
                active: 5,
                retained: 5,
                pending: THEME_AUTO
            }
        );

        let mut missing = |_stem: &str| None;
        theme.ai(
            gates(true),
            MusicOutputState::Finished,
            &mut missing,
            &mut no_draw,
        );

        assert_eq!(
            theme.slots(),
            ThemeSlots {
                active: 6,
                retained: 6,
                pending: THEME_AUTO
            }
        );
    }

    #[test]
    fn score_zero_is_queue_then_stop_not_unconditional_reset() {
        let mut theme = stock_runtime();
        theme.slots = ThemeSlots {
            active: 5,
            retained: 6,
            pending: THEME_HOLD,
        };
        let action = theme.queue_then_stop_score_zero(gates(true), MusicOutputState::Playing);
        assert!(action.stop_output);
        assert_eq!(theme.slots(), ThemeSlots::default());

        theme.slots = ThemeSlots {
            active: -1,
            retained: 6,
            pending: THEME_HOLD,
        };
        let action = theme.queue_then_stop_score_zero(gates(true), MusicOutputState::Idle);
        assert!(!action.stop_output);
        assert_eq!(
            theme.slots(),
            ThemeSlots {
                active: -1,
                retained: 6,
                pending: 6
            }
        );
    }

    #[test]
    fn sound_play_and_stop_preserve_theme_queue_and_fade_authority() {
        let mut theme = stock_runtime();
        let mut prepare = prepared;
        theme.play_song(5, gates(true), MusicOutputState::Idle, &mut prepare);
        let same = theme.play_selection(5, gates(true), MusicOutputState::Playing);
        assert!(same.start.is_none() && !same.stop_output && !theme.fading);
        assert_eq!(theme.slots.active, 5);

        let next = theme.play_selection(6, gates(true), MusicOutputState::Playing);
        assert!(next.start.is_none() && !next.stop_output && next.fade_out);
        assert!(theme.fading);
        assert_eq!(
            theme.slots,
            ThemeSlots {
                active: -1,
                retained: -1,
                pending: 6
            }
        );
        let during = theme.ai(
            gates(true),
            MusicOutputState::Ramping,
            &mut prepare,
            &mut no_draw,
        );
        assert!(during.start.is_none() && !during.stop_output);
        let finished = theme.ai(
            gates(true),
            MusicOutputState::Playing,
            &mut prepare,
            &mut no_draw,
        );
        assert!(finished.stop_output);
        assert_eq!(
            finished.start.as_ref().map(|track| track.stem.as_str()),
            Some("Drok")
        );
        assert_eq!(theme.current_song(), 6);

        let stopped = theme.stop_selection(gates(true), MusicOutputState::Playing);
        assert!(!stopped.stop_output && stopped.start.is_none());
        assert_eq!(theme.current_song(), THEME_HOLD);
        theme.main_tick(false, gates(true), MusicOutputState::Playing);
        let finished = theme.ai(
            gates(true),
            MusicOutputState::Playing,
            &mut prepare,
            &mut no_draw,
        );
        assert!(finished.stop_output && finished.start.is_none());
        assert_eq!(
            theme.slots.pending, THEME_HOLD,
            "Stop must not auto-restart music"
        );
    }

    #[test]
    fn a_muted_play_keeps_its_pending_song_through_the_scenario_reset() {
        let mut theme = stock_runtime();
        theme.score_volume = 0;

        theme.scenario_owns_pending = true;
        let action = theme.play_song(5, gates(true), MusicOutputState::Idle, &mut prepared);
        assert!(action.start.is_none());
        assert_eq!(theme.slots().pending, 5);
        theme.cancel_scenario_theme_request();
        assert_eq!(theme.slots().pending, 5);
    }

    #[test]
    fn scenario_cancel_clears_only_scenario_owned_pending() {
        let mut theme = stock_runtime();
        theme.slots.pending = THEME_AUTO;
        theme.cancel_scenario_theme_request();
        assert_eq!(theme.slots().pending, THEME_AUTO);

        theme.queue_song(7, gates(true), MusicOutputState::Playing);
        theme.scenario_owns_pending = true;
        theme.cancel_scenario_theme_request();
        assert_eq!(theme.slots().pending, THEME_NONE);
    }

    fn custom_runtime(exclusive: bool) -> ThemeRuntime {
        let mut theme = stock_runtime();
        theme.set_custom_music(Some(
            crate::audio::custom_music::CustomMusicLibrary::for_test(exclusive, 2),
        ));
        theme.custom_music_in_match = true;
        theme
    }

    #[test]
    fn custom_music_defaults_to_the_retail_playlist() {
        let theme = stock_runtime();
        let retail_len = theme.entries().len() as i32;
        assert_eq!(theme.in_match_playlist(), (0, retail_len));

        let mut theme = custom_runtime(false);
        theme.custom_music_in_match = false;
        assert_eq!(theme.in_match_playlist(), (0, retail_len));
    }

    #[test]
    fn custom_music_appends_to_the_in_match_playlist() {
        let theme = custom_runtime(false);
        let retail_len = theme.entries().len() as i32;
        assert_eq!(theme.in_match_playlist(), (0, retail_len + 2));

        let first_custom = theme.entry(retail_len).expect("first custom index");
        assert_eq!(first_custom.sound, "\u{1}jim:0");
        assert!(first_custom.available && first_custom.normal && !first_custom.repeat);
        assert!(theme.entry(retail_len + 2).is_none(), "past the end");
    }

    #[test]
    fn exclusive_custom_music_removes_the_retail_half() {
        let theme = custom_runtime(true);
        let retail_len = theme.entries().len() as i32;
        assert_eq!(theme.in_match_playlist(), (retail_len, retail_len + 2));

        let index =
            theme.next_song_in(retail_len, retail_len, retail_len + 2, &mut |_low, high| {
                high
            });
        assert!(index >= retail_len && index < retail_len + 2);
    }
}
