use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{AresTrenchRedirectRecord, MegaMissionTarget};
use crate::sim::control_authority::CommandCapability;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::announce_building_capture;
use crate::sim::world::control_scope_for_source;
use crate::sim::world::{CallFollowUp, FrameEffects, Simulation};

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub(crate) struct RaidState {
    owner_before_raid: Option<InternedId>,
}

impl RaidState {

    pub(crate) fn raided(self) -> bool {
        self.owner_before_raid.is_some()
    }

    pub(crate) fn hash_state(&self, hasher: &mut impl std::hash::Hasher) {
        if let Some(owner) = self.owner_before_raid {
            std::hash::Hash::hash(b"ares-owner-before-raid-v1", hasher);
            std::hash::Hash::hash(&owner, hasher);
        }
    }
}

pub(crate) fn ares_occupier_entered(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    type_tech_levels: &TypeTechLevels,
    session: &ScenarioSession,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    building_id: u64,
    occupier_owner: InternedId,
    rules: &RuleSet,
) {
    let Some(building) = entities.get(building_id) else {
        return;
    };
    let owner = building.owner();
    if owner == occupier_owner || building.seldom.ares.ares_raid.raided() {
        return;
    }
    let Some(object) = interner.object_type(building.type_ref(), rules) else {
        return;
    };
    let civilian = type_tech_levels.get(object) == -1
        && houses
            .get(&owner)
            .is_some_and(|house| house.multiplay_passive());
    if civilian {
        return;
    }
    if let Some(building) = entities.get_mut(building_id) {
        building.seldom.ares.ares_raid.owner_before_raid = Some(owner);
    }
    announce_building_capture(
        &*entities,
        &mut *interner,
        session,
        &mut *sounds,
        houses,
        building_id,
        occupier_owner,
        rules,
    );
    call_follow_ups.push(CallFollowUp::ChangeOwner {
        id: building_id,
        owner: occupier_owner,
    });
}

pub(crate) fn ares_eval_raid_status(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    houses: &Houses,
    building_id: u64,
) {
    let Some(building) = entities.get(building_id) else {
        return;
    };
    let Some(owner) = building.seldom.ares.ares_raid.owner_before_raid else {
        return;
    };
    if !building.passenger_role().occupants().is_empty() {
        return;
    }
    if houses.get(&owner).is_some_and(|house| !house.is_defeated()) {
        call_follow_ups.push(CallFollowUp::ChangeOwner {
            id: building_id,
            owner,
        });
    }
    call_follow_ups.push(CallFollowUp::RaidOver {
        building: building_id,
    });
}

pub(crate) fn end_raid(entities: &mut EntityStore, building: u64) {
    if let Some(building) = entities.get_mut(building) {
        building.seldom.ares.ares_raid.owner_before_raid = None;
    }
}

impl Simulation {

    pub fn ares_can_traverse_to(&self, source_id: u64, target_id: u64, rules: &RuleSet) -> bool {
        ares_can_traverse_to(
            &self.substrate.entities,
            &self.interner,
            self.resolved_terrain.as_ref(),
            source_id,
            target_id,
            rules,
        )
    }
}

pub fn ares_can_traverse_to(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    source_id: u64,
    target_id: u64,
    rules: &RuleSet,
) -> bool {
    ares_traversing_occupants(entities, interner, terrain, source_id, target_id, rules).is_some()
}

fn ares_traversing_occupants<'w>(
    entity_store: &'w EntityStore,
    interner: &'w StringInterner,
    resolved_terrain: Option<&'w ResolvedTerrainGrid>,
    source_id: u64,
    target_id: u64,
    rules: &RuleSet,
) -> Option<&'w [u64]> {
    if source_id == target_id {
        return None;
    }
    let entities = entity_store;
    let source = entities.get(source_id)?;
    let target = entities.get(target_id)?;
    let structure = crate::map::entities::EntityCategory::Structure;
    if source.category() != structure || target.category() != structure {
        return None;
    }
    let source_type = interner.object_type(source.type_ref(), rules)?;
    let target_type = interner.object_type(target.type_ref(), rules)?;
    let occupants = source.passenger_role().occupants().ids();
    let free = i64::from(target_type.max_number_occupants)
        - i64::from(target.passenger_role().occupants().count());
    if free <= 0
        || occupants.is_empty()
        || !target_type.can_be_occupied
        || !source_type
            .building_type_ext()
            .same_trench(target_type.building_type_ext())
    {
        return None;
    }

    let terrain = resolved_terrain;
    let from = crate::sim::movement::ground_pose::object_location(source, terrain);
    let to = crate::sim::movement::ground_pose::object_location(target, terrain);
    let [dx, dy, dz] = [to.x - from.x, to.y - from.y, to.z - from.z].map(i64::from);
    if dx * dx + dy * dy + dz * dz > 256 * 256 {
        return None;
    }
    let moving = &occupants[..occupants.len().min(free as usize)];
    (!moving.iter().any(|&id| {
        entities
            .get(id)
            .is_some_and(|occupant| occupant.seldom.slave.owner().is_some())
    }))
    .then_some(moving)
}

impl Simulation {

    fn ares_do_traverse_to(
        &mut self,
        source_id: u64,
        target_id: u64,
        moved: usize,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        for _ in 0..moved {
            if !self.substrate.transfer_garrison_head(source_id, target_id) {
                break;
            }
        }
        if let Some(source) = self.substrate.entities.get_mut(source_id) {
            source
                .passenger_role_mut()
                .occupants_mut()
                .repair_fire_index();
        }
        ares_eval_raid_status(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.houses,
            source_id,
        );
        self.apply_call_follow_ups(rules, effects);
        true
    }
}

fn ares_trench_redirect_transfer(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    sender: Option<i8>,
    event: &AresTrenchRedirectRecord,
    rules: &RuleSet,
) -> Option<(u64, u64, usize)> {
    let (MegaMissionTarget::Cell { x, y }, MegaMissionTarget::Object { id }) =
        (event.target, event.source)
    else {
        return None;
    };
    let source_id = u64::try_from(id).ok()?;
    let target_id = occupancy.first_building_on_layer(
        u16::try_from(x).ok()?,
        u16::try_from(y).ok()?,
        crate::sim::movement::locomotor::MovementLayer::Ground,
    )?;
    let moving =
        ares_traversing_occupants(entities, interner, terrain, source_id, target_id, rules)?;
    if session.has_custom_control_grants() {
        let sender = sender?;

        if moving.iter().any(|&id| {
            entities.get(id).is_some_and(|occupant| {
                !control_scope_for_source(session, houses, sender, occupant.owner())
                    .permits(CommandCapability::Tactical)
            })
        }) {
            return None;
        }
    }
    Some((source_id, target_id, moving.len()))
}

pub(crate) fn ares_trench_redirect_admits(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    sender: Option<i8>,
    event: &AresTrenchRedirectRecord,
    rules: &RuleSet,
) -> bool {
    ares_trench_redirect_transfer(
        occupancy, entities, interner, session, houses, terrain, sender, event, rules,
    )
    .is_some()
}

impl Simulation {
    pub(crate) fn ares_respond_to_trench_redirect(
        &mut self,
        sender: Option<i8>,
        event: &AresTrenchRedirectRecord,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some((source, target, moved)) = ares_trench_redirect_transfer(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            self.resolved_terrain.as_ref(),
            sender,
            event,
            rules,
        ) else {
            return false;
        };
        self.ares_do_traverse_to(source, target, moved, rules, effects)
    }
}

pub(crate) fn occupier_admitted(
    type_tech_levels: &TypeTechLevels,
    passenger: &crate::sim::game_entity::GameEntity,
    building: &crate::sim::game_entity::GameEntity,
    passenger_obj: &crate::rules::object_type::ObjectType,
    building_obj: &crate::rules::object_type::ObjectType,
    occupants: i32,
    passive: bool,
    red_health: bool,
) -> bool {
    let ext = building_obj.building_type_ext();
    if !passenger_obj.occupier || !ext.can_be_occupied_by(&passenger_obj.id) {
        return false;
    }
    let full = occupants as u32 == building_obj.max_number_occupants;
    let ineligible = (type_tech_levels.get(building_obj) == -1 && red_health)
        || passenger.seldom.mind_control.is_mind_controlled();
    if full || ineligible {
        return false;
    }
    passenger.owner() == building.owner() || passive || (ext.bunker_raidable && occupants == 0)
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "ares_garrison_tests.rs"]
mod tests;
