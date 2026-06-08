use crate::rules::ruleset::{SoundName, SoundNames};
use std::sync::Once;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SoundSource {
    pub screen_x: f32,
    pub screen_y: f32,
    pub rx: u16,
    pub ry: u16,
}

impl SoundSource {
    pub fn new(screen: (f32, f32), cell: (u16, u16)) -> Self {
        Self {
            screen_x: screen.0,
            screen_y: screen.1,
            rx: cell.0,
            ry: cell.1,
        }
    }

    pub fn from_coordinate(coordinate: [i32; 3]) -> Self {
        let [x, y, z] = coordinate;
        Self::new(
            crate::util::lepton::absolute_leptons_to_screen(x, y, z),
            ((x >> 8) as u16, (y >> 8) as u16),
        )
    }

    pub fn screen_pos(&self) -> (f32, f32) {
        (self.screen_x, self.screen_y)
    }

    pub fn cell(&self) -> (u16, u16) {
        (self.rx, self.ry)
    }
}

#[derive(Debug, Clone)]
pub enum GameSoundEvent {

    TriggerAudio {
        reference: crate::rules::sound_ini::SoundReference,
        target: crate::sim::world::TriggerSoundTarget,
    },

    Eva {
        event: String,
        type_override: Option<crate::rules::sound_ini::EvaType>,
    },

    TriggerEva { index: i32 },

    VocIndex { index: i32 },

    EvaRemove { event: String },

    AnimationStarted {
        anim_id: u64,
        sound_id: SoundName,
        source: Option<SoundSource>,
    },

    AnimationStopped {
        anim_id: u64,
        stop_sound_id: Option<SoundName>,
        source: Option<SoundSource>,
    },

    AnimationReleased { anim_id: u64 },

    AnimationDetached { anim_id: u64 },

    UnitSelected {

        speaker_id: u64,

        sound_id: SoundName,
    },

    UnitMoveOrder {

        speaker_id: u64,

        sound_id: SoundName,
    },

    UnitAttackOrder {

        speaker_id: u64,

        sound_id: SoundName,
    },

    UnitVoiceRequested {
        speaker_id: u64,
        sound_id: SoundName,
    },

    UnitVoiceVisit { owner: u64 },

    UnitVoiceDestroyed { owner: u64 },

    UnitVoiceMoved { from: u64, to: u64 },

    EntityDestroyed {

        sound_id: SoundName,

        source: Option<SoundSource>,
    },

    EntityCrushed {

        sound_id: SoundName,

        source: Option<SoundSource>,
    },

    AircraftPhase {
        sound_id: SoundName,
        source: Option<SoundSource>,
    },

    EntityDeployed {

        sound_id: SoundName,

        source: Option<SoundSource>,
    },

    EntityUndeployed {

        sound_id: SoundName,

        source: Option<SoundSource>,
    },

    ChronoTeleport {

        sound_id: SoundName,

        source: Option<SoundSource>,
    },

    UnitPromoted {
        sound_id: SoundName,
        source: Option<SoundSource>,
    },

    CloakSound {
        sound_id: SoundName,
        source: Option<SoundSource>,
    },

    WallCrushed {
        sound_id: SoundName,
        source: Option<SoundSource>,
    },

    VocAt {
        sound_id: SoundName,
        source: Option<SoundSource>,
    },

    VocAtCoord {
        sound_id: SoundName,

        coordinate: [i32; 3],

        flags: u32,
        source: SoundSource,
    },

    VocStopAtCoord { coordinate: [i32; 3], flags: u32 },

    BuildingGarrisonedSfx {

        sound_id: SoundName,

        source: Option<SoundSource>,
    },

    BunkerWalls {

        sound_id: SoundName,

        source: Option<SoundSource>,
    },

    ChuteSound {

        sound_id: SoundName,

        source: Option<SoundSource>,
    },

    BridgeRepaired {

        sound_id: SoundName,

        source: Option<SoundSource>,

        eva_event: Option<String>,
    },

    BaseUnderAttackSfx {

        sound_id: SoundName,
    },

    SuperWeaponActivated {

        sound_id: SoundName,

        source: Option<SoundSource>,

        eva_event: Option<String>,
    },

    UiSound {

        sound_id: SoundName,
    },

    CreditTick {

        sound_id: SoundName,
    },
}

impl GameSoundEvent {

    pub(crate) fn resolve_trigger_audio(
        &self,
        sounds: &crate::rules::sound_ini::SoundRegistry,
        eva: &crate::rules::sound_ini::EvaRegistry,
    ) -> Option<Self> {
        let Self::TriggerAudio { reference, target } = self else {
            return None;
        };
        use crate::sim::world::TriggerSoundTarget;
        if matches!(target, TriggerSoundTarget::Eva) {
            return Some(Self::TriggerEva {
                index: reference.eva_index(eva)?,
            });
        }
        let Some(sound_id) = reference
            .sound(sounds)
            .map(|name| SoundName::Unlisted(name.into()))
        else {

            return match target {
                TriggerSoundTarget::Object { owner, .. } => Some(Self::AnimationStopped {
                    anim_id: *owner,
                    stop_sound_id: None,
                    source: None,
                }),
                _ => None,
            };
        };
        Some(match target {
            TriggerSoundTarget::Centered => Self::VocAt {
                sound_id,
                source: None,
            },
            TriggerSoundTarget::Coordinate { coordinate, flags } => {
                let coordinate = [coordinate.x, coordinate.y, coordinate.z];
                Self::VocAtCoord {
                    sound_id,
                    coordinate,
                    flags: *flags,
                    source: SoundSource::from_coordinate(coordinate),
                }
            }
            TriggerSoundTarget::Object { owner, world } => Self::AnimationStarted {
                anim_id: *owner,
                sound_id,
                source: Some(SoundSource::from_coordinate([world.x, world.y, world.z])),
            },
            TriggerSoundTarget::Eva => return None,
        })
    }

    pub fn sound_id<'a>(&'a self, names: Option<&'a SoundNames>) -> &'a str {
        let sound = match self {
            Self::AnimationStarted { sound_id, .. }
            | Self::UnitSelected { sound_id, .. }
            | Self::UnitMoveOrder { sound_id, .. }
            | Self::UnitAttackOrder { sound_id, .. }
            | Self::UnitVoiceRequested { sound_id, .. }
            | Self::EntityDestroyed { sound_id, .. }
            | Self::EntityCrushed { sound_id, .. }
            | Self::AircraftPhase { sound_id, .. }
            | Self::EntityDeployed { sound_id, .. }
            | Self::EntityUndeployed { sound_id, .. }
            | Self::ChronoTeleport { sound_id, .. }
            | Self::UnitPromoted { sound_id, .. }
            | Self::CloakSound { sound_id, .. }
            | Self::WallCrushed { sound_id, .. }
            | Self::VocAt { sound_id, .. }
            | Self::VocAtCoord { sound_id, .. }
            | Self::UiSound { sound_id }
            | Self::CreditTick { sound_id }
            | Self::BaseUnderAttackSfx { sound_id }
            | Self::BuildingGarrisonedSfx { sound_id, .. }
            | Self::BunkerWalls { sound_id, .. }
            | Self::ChuteSound { sound_id, .. }
            | Self::BridgeRepaired { sound_id, .. }
            | Self::SuperWeaponActivated { sound_id, .. } => sound_id,
            Self::AnimationStopped { stop_sound_id, .. } => match stop_sound_id {
                Some(sound_id) => sound_id,
                None => return "",
            },
            Self::AnimationReleased { .. }
            | Self::AnimationDetached { .. }
            | Self::VocStopAtCoord { .. }
            | Self::UnitVoiceVisit { .. }
            | Self::UnitVoiceDestroyed { .. }
            | Self::UnitVoiceMoved { .. }
            | Self::TriggerEva { .. }
            | Self::VocIndex { .. }
            | Self::TriggerAudio { .. } => return "",

            Self::Eva { event, .. } | Self::EvaRemove { event } => return event,
        };
        match sound.resolve(names) {
            Some(name) => name,
            None => {
                report_unread_sound(sound, names);
                ""
            }
        }
    }

    pub fn source(&self) -> Option<SoundSource> {
        match self {
            Self::AnimationStarted { source, .. }
            | Self::AnimationStopped { source, .. }
            | Self::EntityDestroyed { source, .. }
            | Self::EntityCrushed { source, .. }
            | Self::AircraftPhase { source, .. }
            | Self::EntityDeployed { source, .. }
            | Self::EntityUndeployed { source, .. }
            | Self::ChronoTeleport { source, .. }
            | Self::UnitPromoted { source, .. }
            | Self::CloakSound { source, .. }
            | Self::WallCrushed { source, .. }
            | Self::VocAt { source, .. }
            | Self::BuildingGarrisonedSfx { source, .. }
            | Self::BunkerWalls { source, .. }
            | Self::ChuteSound { source, .. }
            | Self::BridgeRepaired { source, .. }
            | Self::SuperWeaponActivated { source, .. } => *source,
            Self::VocAtCoord { source, .. } => Some(*source),
            _ => None,
        }
    }

    pub fn screen_pos(&self) -> Option<(f32, f32)> {
        self.source().map(|source| source.screen_pos())
    }
}

#[derive(Debug, Default)]
pub struct SoundEventQueue {
    events: Vec<GameSoundEvent>,
}

impl SoundEventQueue {
    pub fn new() -> Self {
        Self { events: Vec::new() }
    }

    pub fn push(&mut self, event: GameSoundEvent) {
        self.events.push(event);
    }

    pub fn iter(&self) -> impl Iterator<Item = &GameSoundEvent> {
        self.events.iter()
    }

    pub fn drain(&mut self) -> Vec<GameSoundEvent> {
        std::mem::take(&mut self.events)
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }
}

fn report_unread_sound(sound: &SoundName, names: Option<&SoundNames>) {
    static WARNED: Once = Once::new();
    let SoundName::Listed(id) = sound else {
        return;
    };
    let (made, read) = (id.generation(), names.map_or(0, SoundNames::generation));
    WARNED.call_once(|| {
        log::warn!(
            "a sound name of table {made} was read against table {read}: those sounds play nothing"
        );
    });
    debug_assert!(
        false,
        "sound name of table {made} read against table {read}"
    );
}

#[cfg(all(test, tests_audio))]
mod trigger_audio_tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::sound_ini::{EvaRegistry, SoundReference, SoundRegistry};
    use crate::sim::world::TriggerSoundTarget;

    #[test]
    fn trigger_references_resolve_only_against_the_listeners_catalog() {
        let sounds = SoundRegistry::from_ini(&IniFile::from_str("[SoundList]\n0=Other\n1=Alert\n"));
        let eva = EvaRegistry::from_ini(&IniFile::from_str("[DialogList]\n0=Other\n1=Alert\n"));
        let named = GameSoundEvent::TriggerAudio {
            reference: SoundReference::Name("ALERT".into()),
            target: TriggerSoundTarget::Eva,
        };
        assert!(matches!(
            named.resolve_trigger_audio(&sounds, &eva),
            Some(GameSoundEvent::TriggerEva { index: 1 })
        ));
        assert!(
            named
                .resolve_trigger_audio(&sounds, &EvaRegistry::default())
                .is_none()
        );
        let indexed = GameSoundEvent::TriggerAudio {
            reference: SoundReference::Index(1),
            target: TriggerSoundTarget::Coordinate {
                coordinate: crate::sim::components::DriveCoord {
                    x: 256,
                    y: 512,
                    z: 0,
                },
                flags: 1,
            },
        };
        assert!(
            matches!(indexed.resolve_trigger_audio(&sounds, &eva), Some(GameSoundEvent::VocAtCoord { sound_id, coordinate: [256, 512, 0], flags: 1, .. }) if sound_id.resolve(None) == Some("Alert"))
        );
        assert!(
            indexed
                .resolve_trigger_audio(&SoundRegistry::default(), &eva)
                .is_none()
        );

        let custom = |index| GameSoundEvent::TriggerAudio {
            reference: SoundReference::Index(index),
            target: TriggerSoundTarget::Object {
                owner: 44,
                world: crate::sim::anim_class::AnimWorldCoord {
                    x: 256,
                    y: 512,
                    z: 0,
                },
            },
        };
        assert!(matches!(custom(1).resolve_trigger_audio(&sounds, &eva),
            Some(GameSoundEvent::AnimationStarted { anim_id: 44, sound_id, .. }) if sound_id.resolve(None) == Some("Alert")));
        assert!(matches!(
            custom(99).resolve_trigger_audio(&sounds, &eva),
            Some(GameSoundEvent::AnimationStopped {
                anim_id: 44,
                stop_sound_id: None,
                source: None
            })
        ));
    }
}
