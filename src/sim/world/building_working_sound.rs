use super::{FrameEffects, SimSoundEvent, Simulation};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::AnimWorldCoord;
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

const WORKING_SOUND_TAG: u64 = 1 << 57;

pub(crate) const fn working_sound_owner(building: u64) -> u64 {
    building | WORKING_SOUND_TAG
}

pub const fn working_sound_building(owner: u64) -> Option<u64> {
    if owner & WORKING_SOUND_TAG != 0 {
        Some(owner & !WORKING_SOUND_TAG)
    } else {
        None
    }
}

pub(super) fn update_building_working_sound(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    id: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    if object.working_sound.is_some() || object.not_working_sound.is_some() {
        effects.update_looping_sound(
            || {
                client_world(
                    session,
                    interner,
                    houses,
                    alliances,
                    fog,
                    terrain,
                    entities,
                    sounds,
                    super_weapons,
                )
            },
            rules,
            working_sound_owner(id),
            crate::sim::world::Simulation::movement_sound_world(entity),
        );
    }
}

pub(super) fn building_working_sound_edge(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    id: u64,
    operational: bool,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    if object.working_sound.is_none() && object.not_working_sound.is_none() {
        return;
    }
    let sound = if operational {
        &object.working_sound
    } else {
        &object.not_working_sound
    };
    let world = crate::sim::world::Simulation::movement_sound_world(entity);
    let owner = working_sound_owner(id);
    sounds.emit(SimSoundEvent::ObjectSoundDetached { owner });
    if let Some(sound_id) = sound.as_deref().map(|sound| rules.sound_name(sound)) {
        sounds.emit(SimSoundEvent::AnimationStarted {
            anim_id: owner,
            sound_id,
            world,
        });
    }
    effects.flush_sound(
        || {
            client_world(
                session,
                interner,
                houses,
                alliances,
                fog,
                terrain,
                entities,
                &*sounds,
                super_weapons,
            )
        },
        rules,
    );
}

pub(super) fn working_sound_owner_coord(
    entities: &EntityStore,
    owner: u64,
) -> Option<AnimWorldCoord> {
    entities
        .get(working_sound_building(owner)?)
        .map(crate::sim::world::Simulation::movement_sound_world)
}

impl Simulation {

    pub(super) fn release_building_working_sound(
        interner: &StringInterner,
        substrate: &ObjectSubstrate,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        id: u64,
        rules: &RuleSet,
    ) {
        let Some(entity) = substrate.entities.get(id) else {
            return;
        };
        if entity.category() != EntityCategory::Structure {
            return;
        }
        let authored = interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| {
                object.working_sound.is_some() || object.not_working_sound.is_some()
            });
        if authored {
            sound_events.emit(SimSoundEvent::ObjectSoundReleased {
                owner: working_sound_owner(id),
            });
        }
    }
}

#[cfg(all(test, tests_sim_world_a_b))]
#[path = "building_working_sound_tests.rs"]
mod tests;
