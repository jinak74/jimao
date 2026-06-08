use super::{FrameEffects, SimSoundEvent, Simulation};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::vision::FogState;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::client_world;

const TURRET_ROTATE_SOUND_TAG: u64 = 1 << 60;

pub(crate) const fn turret_rotate_sound_owner(techno: u64) -> u64 {
    techno | TURRET_ROTATE_SOUND_TAG
}

pub const fn turret_rotate_sound_techno(owner: u64) -> Option<u64> {
    if owner & TURRET_ROTATE_SOUND_TAG != 0 {
        Some(owner & !TURRET_ROTATE_SOUND_TAG)
    } else {
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct TurretRotateLatch {
    armed: bool,
}

impl Default for TurretRotateLatch {

    fn default() -> Self {
        Self { armed: true }
    }
}

impl TurretRotateLatch {

    pub(crate) const fn is_armed(self) -> bool {
        self.armed
    }

    fn arm(&mut self) {
        self.armed = true;
    }

    fn disarm(&mut self) {
        self.armed = false;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_for_test(&mut self, armed: bool) {
        self.armed = armed;
    }
}

pub(crate) fn sample_building_turret_rotation(
    entities: &EntityStore,
    interner: &StringInterner,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    if entity.category() != EntityCategory::Structure {
        return false;
    }
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    object.has_turret && entity.body_facing.is_rotating(binary_frame)
}

pub(crate) fn visit_turret_rotate_sound(
    entities: &mut EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    id: u64,
    sample: bool,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let Some((has_turret, armed)) = entities.get(id).and_then(|entity| {
        let object = interner.object_type(entity.type_ref(), rules)?;
        Some((object.has_turret, entity.turret_rotate_latch.is_armed()))
    }) else {
        return;
    };
    if !has_turret {
        return;
    }
    if !sample {
        if !armed {

            sounds.emit(SimSoundEvent::ObjectSoundReleased {
                owner: turret_rotate_sound_owner(id),
            });
            effects.flush_sound(
                || {
                    client_world(
                        session,
                        interner,
                        houses,
                        alliances,
                        fog,
                        terrain,
                        &*entities,
                        &*sounds,
                        super_weapons,
                    )
                },
                rules,
            );
            if let Some(entity) = entities.get_mut(id) {
                entity.turret_rotate_latch.arm();
            }
        }
        return;
    }
    if !armed {

        return;
    }

    let owner = turret_rotate_sound_owner(id);
    let entity = entities.get(id).expect("turret actor remains resident");
    let sound_id = interner
        .object_type(entity.type_ref(), rules)
        .and_then(|object| object.turret_rotate_sound.as_deref())
        .map(|sound| rules.sound_name(sound));
    let world = crate::sim::world::Simulation::movement_sound_world(entity);
    sounds.emit(SimSoundEvent::AnimationStopped {
        anim_id: owner,
        stop_sound_id: None,
        world,
    });
    effects.flush_sound(
        || {
            client_world(
                session,
                interner,
                houses,
                alliances,
                fog,
                terrain,
                &*entities,
                &*sounds,
                super_weapons,
            )
        },
        rules,
    );
    if let Some(sound_id) = sound_id {
        sounds.emit(SimSoundEvent::AnimationStarted {
            anim_id: owner,
            sound_id,
            world,
        });
        effects.flush_sound(
            || {
                client_world(
                    session,
                    interner,
                    houses,
                    alliances,
                    fog,
                    terrain,
                    &*entities,
                    &*sounds,
                    super_weapons,
                )
            },
            rules,
        );
    }
    if let Some(entity) = entities.get_mut(id) {
        entity.turret_rotate_latch.disarm();
    }
}

pub(crate) fn turret_rotate_sound_limbo(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    id: u64,
    effects: &mut FrameEffects<'_>,
    rules: &RuleSet,
) {
    if !crate::sim::world::Simulation::turret_rotate_loop_live(&*substrate, id) {
        return;
    }
    sounds.emit(SimSoundEvent::ObjectSoundReleased {
        owner: turret_rotate_sound_owner(id),
    });
    effects.flush_sound(
        || {
            client_world(
                session,
                interner,
                houses,
                alliances,
                fog,
                terrain,
                &substrate.entities,
                &*sounds,
                super_weapons,
            )
        },
        rules,
    );
    if let Some(entity) = substrate.entities.get_mut(id) {
        entity.turret_rotate_latch.arm();
    }
}

impl Simulation {

    fn turret_rotate_loop_live(substrate: &ObjectSubstrate, id: u64) -> bool {
        substrate
            .entities
            .get(id)
            .is_some_and(|entity| !entity.turret_rotate_latch.is_armed())
    }
}

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "turret_rotate_sound_tests.rs"]
mod tests;
