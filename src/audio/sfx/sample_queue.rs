use std::collections::BTreeMap;

use super::{DecodedAudio, LoadedPlayback, LoadedSampleIndices, SampleRng};
use crate::rules::sound_ini::{SoundEntry, control};

#[derive(Debug, Default, Clone)]
pub(super) struct SampleQueue {
    queue: Vec<i32>,
    pass: i32,
    cursor: i32,
    random_pick: i32,
}

impl SampleQueue {

    pub(super) fn count(&self) -> i32 {
        self.queue.len() as i32
    }

    fn select_next(
        &mut self,
        entry: &SoundEntry,
        plays_attack: bool,
        rng: &mut impl SampleRng,
    ) -> Option<usize> {
        let count = entry.sounds.len() as i32;
        let heads_attack = entry.attack != 0 && plays_attack;
        if self.count() == self.cursor {
            let looping = entry.control & control::LOOP != 0;
            if (!looping && self.pass == 1)
                || (looping && entry.loop_count != 0 && entry.loop_count <= self.pass)
            {
                return None;
            }
            self.queue.clear();
            if heads_attack {
                self.queue.push(rng.ranged(0, entry.attack - 1));
            }
            if entry.control & control::ALL != 0 {
                self.queue.extend(entry.attack..count - entry.decay);
            } else if entry.control & control::RANDOM != 0 {
                if self.pass == 0 {
                    self.random_pick = rng.ranged(entry.attack, count - entry.decay - 1);
                }
                self.queue.push(self.random_pick);
            } else {
                self.queue.push(entry.attack);
            }
            self.cursor = 0;
            self.pass += 1;
        }
        let index = if entry.control & control::RANDOM != 0 && !(heads_attack && self.cursor < 1) {
            let pick = rng.ranged(i32::from(heads_attack), self.count() - 1);

            let index = usize::try_from(pick)
                .ok()
                .filter(|pick| *pick < self.queue.len())?;
            self.queue.remove(index)
        } else {
            let index = *self.queue.get(usize::try_from(self.cursor).ok()?)?;
            self.cursor += 1;
            index
        };
        usize::try_from(index).ok()
    }
}

impl LoadedPlayback {

    pub(super) fn load_delayed(
        entry: &SoundEntry,
        queue: &mut SampleQueue,
        plays_attack: bool,
        decay_used: &mut bool,
        rng: &mut impl SampleRng,
        mut load: impl FnMut(&str) -> Option<DecodedAudio>,
    ) -> Option<Self> {
        let count = entry.sounds.len() as i32;
        let decay = (entry.decay != 0 && entry.control & control::DECAY != 0)
            .then(|| rng.ranged(count - entry.decay, count - 1));
        let body = queue.select_next(entry, plays_attack, rng);
        let mut loaded = Vec::new();
        let mut clips = BTreeMap::new();

        let mut take = |index: i32| {
            let Ok(index) = usize::try_from(index) else {
                return;
            };
            if let Some(clip) = entry.sounds.get(index).and_then(|name| load(name)) {
                clips.insert(index, clip);
                loaded.push(index);
            }
        };
        match (body, decay) {
            (Some(body), decay) => {
                take(body as i32);
                if let Some(decay) = decay {
                    take(decay);
                }
            }
            (None, Some(decay)) if !*decay_used => {
                take(decay);
                *decay_used = true;
            }
            (None, _) => {}
        }
        let first = *loaded.first()?;
        let selected = LoadedSampleIndices {
            attack: None,
            middle: vec![first],
            decay: (entry.control & control::DECAY != 0)
                .then(|| loaded.last().copied())
                .flatten(),
        };
        Some(Self { selected, clips })
    }
}
