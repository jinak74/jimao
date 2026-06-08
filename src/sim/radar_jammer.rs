use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::intern::StringInterner;
use crate::sim::power_system::PowerStates;
#[cfg(all(test, tests_sim_p_s))]
use crate::sim::world::Simulation;
use crate::sim::world::entity_object_type;

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
struct RadarJammer {
    last_scan: i32,
    registered: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct RadarJamState {
    jammer: Option<RadarJammer>,
    registered_jammers: Vec<u64>,
}

impl RadarJamState {

    pub(crate) fn is_jammed(&self) -> bool {
        !self.registered_jammers.is_empty()
    }

    pub(crate) fn is_default(&self) -> bool {
        self.jammer.is_none() && self.registered_jammers.is_empty()
    }

    #[cfg(test)]
    pub(crate) fn registered_jammers(&self) -> &[u64] {
        &self.registered_jammers
    }
}

const SCAN_INTERVAL: i32 = 30;

pub(crate) fn update_ares_radar_jammer(
    entities: &mut EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    terrain: Option<&ResolvedTerrainGrid>,
    power_states: &mut PowerStates,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    if entity.deactivated.is_offline() {
        if entity.seldom.ares.radar_jam.jammer.is_some() {
            unjam_all(entities, power_states, id);
        }
        return;
    }
    let radius = entity_object_type(interner, entity, rules)
        .map_or(0, |object| object.cloak_power().radar_jam_radius());
    if radius == 0 {
        return;
    }
    let frame = binary_frame as i32;
    let entity = entities.get_mut(id).expect("same jammer");
    let jammer = entity.seldom.ares.radar_jam.jammer.get_or_insert_default();
    if frame.wrapping_sub(jammer.last_scan) < SCAN_INTERVAL {
        return;
    }
    jammer.last_scan = frame;
    let owner = entity.owner();
    let location = crate::sim::movement::ground_pose::object_location(entity, terrain);

    let reach = i128::from(radius) * 256;
    let buildings: Vec<u64> = entities
        .iter_sorted()
        .filter(|&(_, target)| {
            target.category() == EntityCategory::Structure

                && !crate::sim::combat::combat_weapon::is_ally_by_object(
                    Some(alliances),
                    interner,
                    owner,
                    target.owner(),
                )
                && entity_object_type(interner, target, rules)
                    .is_some_and(|object| object.radar || object.spy_sat)
        })
        .map(|(building, _)| building)
        .collect();
    for building in buildings {
        let target = entities.get(building).expect("listed above");
        let at = crate::sim::movement::ground_pose::object_location(target, terrain);
        let [dx, dy, dz] = [at.x - location.x, at.y - location.y, at.z - location.z]
            .map(|delta| i128::from(delta));
        let in_range = reach >= 0 && dx * dx + dy * dy + dz * dz <= reach * reach;
        if in_range {
            jam(entities, power_states, id, building);
        } else {
            unjam(entities, power_states, id, building);
        }
    }
}

fn jam(entities: &mut EntityStore, power_states: &mut PowerStates, jammer: u64, building: u64) {
    let Some(target) = entities.get_mut(building) else {
        return;
    };
    if target
        .seldom
        .ares
        .radar_jam
        .registered_jammers
        .contains(&jammer)
    {
        return;
    }
    target.seldom.ares.radar_jam.registered_jammers.push(jammer);
    let first = target.seldom.ares.radar_jam.registered_jammers.len() == 1;
    let owner = target.owner();
    if first {
        power_states.house_mut(owner).recheck_radar();
    }
    if let Some(state) = entities
        .get_mut(jammer)
        .and_then(|entity| entity.seldom.ares.radar_jam.jammer.as_mut())
    {
        state.registered = true;
    }
}

fn unjam(entities: &mut EntityStore, power_states: &mut PowerStates, jammer: u64, building: u64) {
    let Some(target) = entities.get_mut(building) else {
        return;
    };
    let Some(index) = target
        .seldom
        .ares
        .radar_jam
        .registered_jammers
        .iter()
        .position(|&registered| registered == jammer)
    else {
        return;
    };
    target
        .seldom
        .ares
        .radar_jam
        .registered_jammers
        .remove(index);
    if target.seldom.ares.radar_jam.registered_jammers.is_empty() {
        let owner = target.owner();
        power_states.house_mut(owner).recheck_radar();
    }
}

pub(crate) fn unjam_all(entities: &mut EntityStore, power_states: &mut PowerStates, jammer: u64) {
    let Some(state) = entities
        .get_mut(jammer)
        .and_then(|entity| entity.seldom.ares.radar_jam.jammer.as_mut())
    else {
        return;
    };
    if !state.registered {
        return;
    }
    state.registered = false;

    let buildings = entities.ids_of_categories(|category| category == EntityCategory::Structure);
    for building in buildings {
        unjam(entities, power_states, jammer, building);
    }
}

pub(crate) fn remove_radar_jammer(
    entities: &mut EntityStore,
    power_states: &mut PowerStates,
    jammer: u64,
) {
    unjam_all(entities, power_states, jammer);
    if let Some(entity) = entities.get_mut(jammer) {
        entity.seldom.ares.radar_jam.jammer = None;
    }
}

pub(crate) fn clear_registered_jammers(entities: &mut EntityStore, building: u64) {
    if let Some(entity) = entities.get_mut(building) {
        entity.seldom.ares.radar_jam.registered_jammers.clear();
    }
}

#[cfg(all(test, tests_sim_p_s))]
#[path = "radar_jammer_tests.rs"]
mod tests;
