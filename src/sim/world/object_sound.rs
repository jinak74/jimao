use super::{FrameEffects, SimSoundEvent, Simulation, TriggerSoundTarget};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::{RuleSet, SoundName};
use crate::rules::sound_ini::SoundReference;
use crate::sim::anim_class::AnimWorldCoord;
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::world::FrameChannel;
use crate::sim::world::client_world;
use crate::sim::world::trigger_camera::trigger_waypoint_location;

const AMBIENT_SOUND_TAG: u64 = 1 << 59;
const CUSTOM_SOUND_TAG: u64 = 1 << 58;

pub const fn ambient_sound_owner(object: u64) -> u64 {
    object | AMBIENT_SOUND_TAG
}

pub(crate) const fn custom_sound_owner(object: u64) -> u64 {
    object | CUSTOM_SOUND_TAG
}

pub const fn object_sound_object(owner: u64) -> Option<u64> {
    if owner & (AMBIENT_SOUND_TAG | CUSTOM_SOUND_TAG) != 0 {
        Some(owner & !(AMBIENT_SOUND_TAG | CUSTOM_SOUND_TAG))
    } else {
        None
    }
}

pub(crate) fn emit_trigger_sound(
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    reference: &SoundReference,
    target: TriggerSoundTarget,
) {
    let SoundReference::Name(sound_id) = reference else {
        sounds.emit(SimSoundEvent::TriggerAudio {
            reference: reference.clone(),
            target,
        });
        return;
    };
    sounds.emit(match target {
        TriggerSoundTarget::Centered => SimSoundEvent::VocCentered {
            sound_id: SoundName::Unlisted(sound_id.as_str().into()),
        },
        TriggerSoundTarget::Coordinate { coordinate, flags } => SimSoundEvent::VocAtCoord {
            sound_id: SoundName::Unlisted(sound_id.as_str().into()),
            coordinate,
            flags,
        },
        TriggerSoundTarget::Object { owner, world } => SimSoundEvent::AnimationStarted {
            anim_id: owner,
            sound_id: SoundName::Unlisted(sound_id.as_str().into()),
            world,
        },
        TriggerSoundTarget::Eva => SimSoundEvent::TriggerAudio {
            reference: reference.clone(),
            target,
        },
    });
}

pub(crate) fn object_ai_sounds(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    object_custom_sounds: &std::collections::BTreeMap<u64, SoundReference>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    id: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {

    let ambient = object_ambient_sound(entities, interner, terrain_objects, id, rules);
    if ambient.is_none() && !object_custom_sounds.contains_key(&id) {
        return;
    }
    let Some(world) = object_sound_location(entities, terrain_objects, id) else {
        return;
    };
    if let Some(sound_id) = ambient {
        sounds.emit(SimSoundEvent::AnimationStarted {
            anim_id: ambient_sound_owner(id),
            sound_id: rules.sound_name(sound_id),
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
                    entities,
                    &*sounds,
                    super_weapons,
                )
            },
            rules,
        );
    }
    if let Some(sound_id) = object_custom_sounds.get(&id).cloned() {
        emit_trigger_sound(
            &mut *sounds,
            &sound_id,
            TriggerSoundTarget::Object {
                owner: custom_sound_owner(id),
                world,
            },
        );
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
}

pub(crate) fn trigger_play_sound_at_random_waypoint(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    sound: Option<&SoundReference>,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> bool {

    let ares = rules.ares();
    let limit = if ares { usize::MAX } else { 400 };
    let candidates: Vec<_> = session.defined_waypoint_cells().take(limit).collect();
    if ares && candidates.is_empty() {
        return true;
    }
    let selected = rng.next_range_i32_inclusive(0, candidates.len() as i32 - 1);
    let cell = if candidates.is_empty() && selected == 0 {

        (0, 0)
    } else if let Some(cell) = usize::try_from(selected)
        .ok()
        .and_then(|index| candidates.get(index))
    {
        *cell
    } else {

        return true;
    };
    let coordinate = crate::sim::cell_kernel::cell_center(
        crate::sim::cell_kernel::CellCoordinate {
            x: i32::from(cell.0),
            y: i32::from(cell.1),
        },
        0,
    );
    if let Some(sound_id) = sound {
        emit_trigger_sound(
            &mut *sounds,
            sound_id,
            TriggerSoundTarget::Coordinate {
                coordinate: DriveCoord {
                    x: coordinate.x,
                    y: coordinate.y,
                    z: 0,
                },
                flags: 0,
            },
        );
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
    true
}

impl Simulation {

    pub(crate) fn trigger_play_sound_at_waypoint(
        &mut self,
        sound: Option<&SoundReference>,
        waypoint: Option<u32>,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        trigger_play_sound_at_waypoint(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.fog,
            &self.house_alliances,
            &mut self.sound_events,
            &mut self.object_custom_sounds,
            &self.houses,
            self.resolved_terrain.as_ref(),
            &self.super_weapons,
            sound,
            waypoint,
            rules,
            effects,
        )
    }
}

pub(crate) fn trigger_play_sound_at_waypoint(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    object_custom_sounds: &mut std::collections::BTreeMap<u64, SoundReference>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    sound: Option<&SoundReference>,
    waypoint: Option<u32>,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let Some([x, y, z]) =
        waypoint.and_then(|index| trigger_waypoint_location(session, terrain, index as i32))
    else {
        return false;
    };
    let cell = ((x / 256) as i16, (y / 256) as i16);
    if cell != (0, 0)
        && let Some(object) =
            waypoint_sound_object(occupancy, terrain_objects, (cell.0 as u16, cell.1 as u16))
    {
        set_custom_sound(
            &mut *entities,
            &mut *sounds,
            &mut *object_custom_sounds,
            object,
            sound,
        );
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
        return true;
    }
    if let Some(sound_id) = sound {
        emit_trigger_sound(
            &mut *sounds,
            sound_id,
            TriggerSoundTarget::Coordinate {
                coordinate: DriveCoord { x, y, z },
                flags: 1,
            },
        );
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
    true
}

impl Simulation {

    pub(crate) fn trigger_stop_sound_at_waypoint(
        &mut self,
        waypoint: Option<u32>,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        trigger_stop_sound_at_waypoint(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.fog,
            &self.house_alliances,
            &mut self.sound_events,
            &mut self.object_custom_sounds,
            &self.houses,
            self.resolved_terrain.as_ref(),
            &self.super_weapons,
            waypoint,
            rules,
            effects,
        )
    }
}

pub(crate) fn trigger_stop_sound_at_waypoint(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    object_custom_sounds: &mut std::collections::BTreeMap<u64, SoundReference>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    waypoint: Option<u32>,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let Some([x, y, z]) =
        waypoint.and_then(|index| trigger_waypoint_location(session, terrain, index as i32))
    else {
        return false;
    };
    let cell = ((x / 256) as i16, (y / 256) as i16);
    if cell != (0, 0)
        && let Some(object) =
            waypoint_sound_object(occupancy, terrain_objects, (cell.0 as u16, cell.1 as u16))
    {
        set_custom_sound(
            &mut *entities,
            &mut *sounds,
            &mut *object_custom_sounds,
            object,
            None,
        );
    } else {
        sounds.emit(SimSoundEvent::VocStopAtCoord {
            coordinate: DriveCoord { x, y, z },
            flags: 1,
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
                &*entities,
                &*sounds,
                super_weapons,
            )
        },
        rules,
    );
    true
}

pub(crate) fn object_sound_conceal(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    object_custom_sounds: &std::collections::BTreeMap<u64, SoundReference>,
    id: u64,
    rules: &RuleSet,
) {
    if object_ambient_sound(entities, interner, terrain_objects, id, rules).is_some()
        && let Some(world) = object_sound_location(entities, terrain_objects, id)
    {
        sounds.emit(SimSoundEvent::AnimationStopped {
            anim_id: ambient_sound_owner(id),
            stop_sound_id: None,
            world,
        });
    }
    detach_custom_sound(sounds, object_custom_sounds, id);
}

pub(crate) fn detach_custom_sound(
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    object_custom_sounds: &std::collections::BTreeMap<u64, SoundReference>,
    id: u64,
) {
    if object_custom_sounds.contains_key(&id) {
        sounds.emit(SimSoundEvent::ObjectSoundDetached {
            owner: custom_sound_owner(id),
        });
    }
}

impl Simulation {

    pub fn object_sound_owner_alive(&self, owner: u64) -> Option<bool> {
        object_sound_owner_alive(&self.substrate.entities, &self.terrain_objects, owner)
    }
}

pub fn object_sound_owner_alive(
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    owner: u64,
) -> Option<bool> {
    Some(object_sound_location(entities, terrain_objects, object_sound_object(owner)?).is_some())
}

pub(crate) fn drop_object_custom_sound(
    object_custom_sounds: &mut std::collections::BTreeMap<u64, SoundReference>,
    id: u64,
) {
    object_custom_sounds.remove(&id);
}

fn set_custom_sound(
    entities: &mut EntityStore,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    object_custom_sounds: &mut std::collections::BTreeMap<u64, SoundReference>,
    object: u64,
    sound: Option<&SoundReference>,
) {

    entities.wake(object);
    match sound {
        Some(sound_id) => {
            object_custom_sounds.insert(object, sound_id.to_owned());
        }
        None => {
            detach_custom_sound(sounds, &*object_custom_sounds, object);
            object_custom_sounds.remove(&object);
        }
    }
}

fn waypoint_sound_object(
    occupancy: &OccupancyGrid,
    terrain_objects: &TerrainObjectStore,
    cell: (u16, u16),
) -> Option<u64> {
    occupancy
        .first_building_on_layer(cell.0, cell.1, MovementLayer::Ground)
        .or_else(|| terrain_objects.cell_index().get(&cell).copied())
}

fn object_sound_location(
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    id: u64,
) -> Option<AnimWorldCoord> {
    if let Some(entity) = entities.get(id) {
        return (!entity.lifecycle.in_limbo())
            .then(|| crate::sim::world::Simulation::movement_sound_world(entity));
    }
    let terrain = terrain_objects
        .objects()
        .get(&id)
        .filter(|terrain| terrain.is_live())?;
    let coord = terrain.world_coord();
    Some(AnimWorldCoord {
        x: coord.x,
        y: coord.y,
        z: coord.z,
    })
}

fn object_ambient_sound<'r>(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    id: u64,
    rules: &'r RuleSet,
) -> Option<&'r str> {
    if let Some(entity) = entities.get(id) {
        return interner
            .object_type(entity.type_ref(), rules)?
            .ambient_sound
            .as_deref();
    }

    let terrain = terrain_objects.get(id)?;
    rules
        .terrain_object_type_case_insensitive(interner.resolve(terrain.type_ref()))?
        .ambient_sound()
}

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "object_sound_tests.rs"]
mod tests;
