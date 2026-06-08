use crate::audio::events::SoundEventQueue;
use crate::sim::intern::InternedId;
use crate::sim::world::SimSoundEvent;
use crate::util::fixed_math::SimFixed;

#[derive(Default)]
pub(crate) struct MatchAudioState {

    pub(crate) sound_events: SoundEventQueue,

    pub(crate) quiet: QuietSounds,
}

impl MatchAudioState {

    pub(crate) fn reset_for_new_match(&mut self) {
        *self = Self::default();
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum QuietSound {

    Repairing {
        owner: InternedId,
        type_id: InternedId,
    },

    VocAt {
        sound_id: crate::rules::ruleset::SoundName,
        rx: u16,
        ry: u16,
        sub_x: SimFixed,
        sub_y: SimFixed,
    },

    HouseEva {
        owner: InternedId,
        event: &'static str,
    },
}

impl QuietSound {
    fn matches(&self, event: &SimSoundEvent) -> bool {
        match (self, event) {
            (
                Self::Repairing { owner, type_id },
                SimSoundEvent::Repairing {
                    owner: event_owner,
                    type_id: event_type,
                },
            ) => owner == event_owner && type_id == event_type,
            (
                Self::VocAt {
                    sound_id,
                    rx,
                    ry,
                    sub_x,
                    sub_y,
                },
                SimSoundEvent::VocAt {
                    sound_id: event_sound,
                    rx: event_rx,
                    ry: event_ry,
                    sub_x: event_sub_x,
                    sub_y: event_sub_y,
                    ..
                },
            ) => {
                sound_id == event_sound
                    && (rx, ry, sub_x, sub_y) == (event_rx, event_ry, event_sub_x, event_sub_y)
            }
            (
                Self::HouseEva { owner, event },
                SimSoundEvent::HouseEva {
                    owner: event_owner,
                    event: event_line,
                },
            ) => owner == event_owner && event == event_line,
            _ => false,
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct QuietSounds {

    expected: Vec<(QuietSound, u64)>,
}

impl QuietSounds {

    pub(crate) fn expect(&mut self, sound: QuietSound, now: u64, until: u64) {
        self.expected.retain(|&(_, last)| last >= now);
        self.expected.push((sound, until));
    }

    pub(crate) fn admit(&mut self, event: &SimSoundEvent, now: u64) -> bool {
        if self.expected.is_empty() {
            return true;
        }
        let Some(at) = self
            .expected
            .iter()
            .position(|(sound, last)| *last >= now && sound.matches(event))
        else {
            return true;
        };
        self.expected.remove(at);
        false
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::{MatchAudioState, QuietSound, QuietSounds};
    use crate::sim::intern::InternedId;
    use crate::sim::world::SimSoundEvent;

    #[test]
    fn new_match_reset_clears_queued_events() {
        let mut audio = MatchAudioState::default();
        audio
            .sound_events
            .push(crate::audio::events::GameSoundEvent::UiSound {
                sound_id: crate::rules::ruleset::SoundName::Unlisted("leftover".into()),
            });

        audio.reset_for_new_match();

        assert!(
            audio.sound_events.drain().is_empty(),
            "queued events dropped"
        );
    }

    #[test]
    fn a_quiet_entry_skips_one_matching_sound_until_its_last_frame() {
        let (owner, power, barracks) = (
            InternedId::from_index(0),
            InternedId::from_index(1),
            InternedId::from_index(2),
        );
        let repairing = |type_id| SimSoundEvent::Repairing { owner, type_id };
        let mut quiet = QuietSounds::default();
        quiet.expect(
            QuietSound::Repairing {
                owner,
                type_id: power,
            },
            10,
            100,
        );
        assert!(quiet.admit(&repairing(barracks), 11));
        assert!(!quiet.admit(&repairing(power), 11));
        assert!(quiet.admit(&repairing(power), 11));

        quiet.expect(
            QuietSound::Repairing {
                owner,
                type_id: power,
            },
            20,
            100,
        );
        assert!(quiet.admit(&repairing(power), 101));
    }
}
