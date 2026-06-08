use std::borrow::Cow;
use std::collections::HashMap;

use super::{DecodedAudio, decode_archive_clip, decode_index_clip, decode_opus_clip};
use crate::assets::asset_manager::AssetManager;
use crate::assets::audio_bag::AudioIndex;

const MAX_BYTES: usize = 16 << 20;

#[derive(Default)]
pub(super) struct ClipCache {

    index: u64,
    clips: HashMap<String, CachedClip>,

    bytes: usize,

    loads: u64,

    overrides: HashMap<String, bool>,
}

struct CachedClip {
    clip: DecodedAudio,
    last_load: u64,
}

impl ClipCache {

    pub(super) fn load(
        &mut self,
        name: &str,
        assets: &AssetManager,
        index: Option<&AudioIndex>,
    ) -> Option<DecodedAudio> {
        if let Some(clip) = self.load_override(name, |file| assets.get_ref(file).map(Cow::Borrowed))
        {
            return Some(clip);
        }
        index
            .and_then(|index| self.load_from_index(name, index))
            .or_else(|| decode_archive_clip(name, assets))
    }

    pub(super) fn load_override<'a>(
        &mut self,
        name: &str,
        read: impl FnOnce(&str) -> Option<Cow<'a, [u8]>>,
    ) -> Option<DecodedAudio> {
        let decode = |name: &str| {
            let file = read(&crate::assets::opus_file::override_name(name))?;
            decode_opus_clip(&file, name)
        };
        match self.overrides.get(name).copied() {
            Some(false) => None,
            Some(true) => {
                let clip = self.cached_or_decode(name, decode);
                if clip.is_none() {
                    self.overrides.insert(name.to_owned(), false);
                }
                clip
            }
            None => {
                let clip = decode(name);
                self.overrides.insert(name.to_owned(), clip.is_some());
                if let Some(clip) = &clip {
                    log::info!("Sound {name} plays its .opus override");
                    self.loads += 1;
                    self.keep(name, clip);
                }
                clip
            }
        }
    }

    fn load_from_index(&mut self, name: &str, index: &AudioIndex) -> Option<DecodedAudio> {
        if self.index != index.id() {

            *self = Self {
                index: index.id(),
                overrides: std::mem::take(&mut self.overrides),
                ..Self::default()
            };
        }
        self.cached_or_decode(name, |name| decode_index_clip(name, index))
    }

    fn cached_or_decode(
        &mut self,
        name: &str,
        decode: impl FnOnce(&str) -> Option<DecodedAudio>,
    ) -> Option<DecodedAudio> {
        self.loads += 1;
        if let Some(cached) = self.clips.get_mut(name) {
            cached.last_load = self.loads;
            return Some(cached.clip.clone());
        }
        let clip = decode(name)?;
        self.keep(name, &clip);
        Some(clip)
    }

    fn keep(&mut self, name: &str, clip: &DecodedAudio) {
        let bytes = size_of_val(&*clip.samples);
        if bytes <= MAX_BYTES {
            while self.bytes + bytes > MAX_BYTES && self.drop_least_recently_loaded() {}
            self.bytes += bytes;
            let cached = CachedClip {
                clip: clip.clone(),
                last_load: self.loads,
            };
            self.clips.insert(name.to_owned(), cached);
        }
    }

    fn drop_least_recently_loaded(&mut self) -> bool {
        let Some(name) = self
            .clips
            .iter()
            .min_by_key(|(_, cached)| cached.last_load)
            .map(|(name, _)| name.clone())
        else {
            return false;
        };
        if let Some(cached) = self.clips.remove(&name) {
            self.bytes -= size_of_val(&*cached.clip.samples);
        }
        true
    }
}

#[cfg(all(test, tests_audio))]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use super::super::{
        PAN_CENTRE, PendingPlayback, PendingSampleService, PlayRequest, PlaybackDraws,
        PlaybackService, SfxChannel, SfxOutputScales, SoundArbiter, SoundRegistry, VOLUME_SCALE,
        entry_facts, load_sfx, registry_key,
    };
    use super::*;
    use crate::assets::asset_manager::test_support::TestDirectory;
    use crate::assets::audio_bag::test_support::build_idx;
    use crate::rules::ini_parser::IniFile;

    fn index_of(clips: &[(&str, usize)]) -> AudioIndex {
        let mut bag = Vec::new();
        let mut entries = Vec::new();
        for (fill, &(name, frames)) in (1u8..).zip(clips) {
            entries.push((name, bag.len() as u32, frames as u32, 22_050, 0));
            bag.resize(bag.len() + frames, fill);
        }
        AudioIndex::from_idx_bag(&build_idx(&entries), bag).unwrap()
    }

    #[test]
    fn a_second_start_of_a_sound_plays_the_first_decode() {
        let registry = SoundRegistry::from_ini(&IniFile::from_str(
            "[SoundList]\n1=Shot\n[Shot]\nSounds=shot\n",
        ));
        let dir = TestDirectory::new("clip-cache-start");
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        let mut arbiter = SoundArbiter::new(0);
        let mut pending = BTreeMap::new();
        let mut clips = ClipCache::default();
        let mut start = |index: &AudioIndex| {
            let request = PlayRequest {
                key: registry_key("Shot"),
                facts: entry_facts("Shot", &registry),
                volume_linear: VOLUME_SCALE,
                pan: PAN_CENTRE,
            };
            let event = arbiter.submit(&request, 0).unwrap();
            let token = arbiter.event_token(event).unwrap();
            pending.insert(
                event,
                PendingPlayback::new(token, request.key, SfxChannel::Sound),
            );
            let mut service = PendingSampleService {
                pending: &mut pending,
                live: &BTreeMap::new(),
                scales: SfxOutputScales {
                    sound_volume: 1.0,
                    voice_volume: 1.0,
                    sound_master_linear: VOLUME_SCALE,
                    eva_master_linear: VOLUME_SCALE,
                    focus_output_scale: 1.0,
                    many_sounds_linear: VOLUME_SCALE,
                },
                registry: &registry,
                assets: &assets,
                audio_index: Some(index),
                clips: &mut clips,
                rng: &mut PlaybackDraws::new(|low, _| low),
                observer: None,
            };
            assert!(service.load_samples(event, true));
            pending[&event].loaded.as_ref().unwrap().clips[&0]
                .samples
                .clone()
        };
        let index = index_of(&[("shot", 64)]);
        let first = start(&index);
        assert!(Arc::ptr_eq(&first, &start(&index)), "one decode");
        let fresh = load_sfx("shot", &assets, Some(&index)).unwrap();
        assert_eq!(*first, *fresh.samples);

        let other = index_of(&[("other", 8), ("shot", 32)]);
        let fresh = load_sfx("shot", &assets, Some(&other)).unwrap();
        assert_eq!(*start(&other), *fresh.samples);
    }

    #[test]
    fn past_its_bytes_the_cache_drops_the_least_recently_loaded_clip() {

        let frames = MAX_BYTES * 3 / 8 / 8;
        let index = index_of(&[("a", frames), ("b", frames), ("c", frames)]);
        let dir = TestDirectory::new("clip-cache-bound");
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        let mut cache = ClipCache::default();
        let mut load = |name| cache.load(name, &assets, Some(&index)).unwrap().samples;
        let a = load("a");
        let b = load("b");
        load("a");
        load("c");
        assert!(Arc::ptr_eq(&a, &load("a")), "a stays");
        assert!(!Arc::ptr_eq(&b, &load("b")), "b was loaded longest ago");
    }
}
