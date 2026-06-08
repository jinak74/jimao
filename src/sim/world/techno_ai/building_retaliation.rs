use super::building_missions::building_weapon0_aims;
use super::target_scan::{can_fire_at, select_weapon};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::combat_weapon::is_ally_by_object;
use crate::sim::combat::damage::DamageState;
use crate::sim::combat::{TargetKind, UnderAttackEvent, resolve_target_coords};
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::mission::authority::leave_target_represented;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::gap_generator::building_operational_state;
use crate::sim::world::sim_combat_commit::notify_house_under_attack;
use crate::sim::world::sim_house_ownership::owner_is_human;
use crate::sim::world::{FrameEffects, Simulation};

pub(crate) fn building_c4_alarm(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    id: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let Some(building) = entities.get(id) else {
        return;
    };
    let Some(obj) = interner.object_type(building.type_ref(), rules) else {
        return;
    };
    if obj.insignificant || obj.is_1x1_with_undeploy() {
        return;
    }
    let Some((rx, ry, _, _)) =
        resolve_target_coords(&TargetKind::Entity(id), entities, terrain_objects, terrain)
    else {
        return;
    };
    let ping = UnderAttackEvent {
        rx,
        ry,
        owner: building.owner(),
        victim_type: building.type_ref(),
        own_alert: true,
        line: crate::sim::combat::UnderAttackLine::House { allies: true },
    };
    notify_house_under_attack(
        entities,
        call_follow_ups,
        interner,
        session,
        fog,
        alliances,
        sounds,
        houses,
        terrain,
        super_weapons,
        ping,
        rules,
        effects,
    );
}

impl Simulation {

    pub(crate) fn building_hit_response(
        &mut self,
        id: u64,
        source: Option<u64>,
        result: DamageState,
        malicious: bool,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Option<UnderAttackEvent> {
        building_hit_response(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.fog,
            &self.house_alliances,
            &mut self.sound_events,
            &self.houses,
            self.resolved_terrain.as_ref(),
            &self.super_weapons,
            id,
            source,
            result,
            malicious,
            rules,
            effects,
        )
    }
}

pub(crate) fn building_hit_response(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    id: u64,
    source: Option<u64>,
    result: DamageState,
    malicious: bool,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> Option<UnderAttackEvent> {

    let source = source.filter(|&source| entities.contains(source))?;
    if result == DamageState::Unaffected {
        return None;
    }
    let building = entities.get(id)?;
    let obj = interner.object_type(building.type_ref(), rules)?;

    let (rx, ry, _, _) =
        resolve_target_coords(&TargetKind::Entity(id), entities, terrain_objects, terrain)?;
    let ping = (!obj.insignificant && !obj.is_1x1_with_undeploy()).then(|| UnderAttackEvent {
        rx,
        ry,
        owner: building.owner(),
        victim_type: building.type_ref(),
        own_alert: malicious,
        line: crate::sim::combat::UnderAttackLine::House { allies: true },
    });

    if let Some(ping) = ping {
        notify_house_under_attack(
            entities,
            call_follow_ups,
            interner,
            session,
            fog,
            alliances,
            sounds,
            houses,
            terrain,
            super_weapons,
            ping,
            rules,
            effects,
        );
    }
    call_follow_ups.push(crate::sim::world::CallFollowUp::BuildingHitTail { id, source });
    ping
}

pub(crate) fn building_hit_retaliation(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    id: u64,
    source: u64,
    rules: &RuleSet,
) {
    let Some(source_entity) = entities.get(source) else {
        return;
    };
    let source_owner = source_entity.owner();
    let source_category = source_entity.category();

    if let Some(index) = houses.index_of(source_owner)
        && let Some(building) = entities.get_mut(id)
    {
        building.record_building_damage_house_index(index as i32);
    }
    let Some(building) = entities.get(id) else {
        return;
    };
    if building.mission.current().known() == Some(MissionType::Selling)
        || is_ally_by_object(Some(alliances), interner, building.owner(), source_owner)
        || !building_weapon0_aims(&*entities, interner, rules, id)
        || building.attack_target.target().is_some_and(|attack| {
            let weapon = select_weapon(
                &*entities,
                interner,
                terrain_objects,
                alliances,
                terrain,
                overlays,
                session.binary_frame(),
                rules,
                id,
                Some(attack),
            );
            can_fire_at(
                occupancy,
                &*entities,
                voxel_anims,
                interner,
                terrain_objects,
                session,
                fog,
                alliances,
                active_wave_links,
                houses,
                terrain,
                overlays,
                power_states,
                rules,
                id,
                attack,
                weapon,
            )
        })
    {
        return;
    }
    let human = owner_is_human(session, houses, building.owner());
    if source_category == EntityCategory::Aircraft || (human && !rules.general.player_return_fire) {
        let frame = session.binary_frame();
        let rotating = building.body_facing.is_rotating(frame);
        if !rotating
            && building_operational_state(
                &*entities,
                interner,
                power_states,
                session.binary_frame(),
                id,
                rules,
            ) == Some(true)
        {
            let direction = ((rng.next_u32() & 0xFF) as u16) << 8;
            if let Some(building) = entities.get_mut(id) {
                building.body_facing.set(direction, frame);
            }
        }
    } else {
        let _ = leave_target_represented(
            &*entities,
            call_follow_ups,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            terrain,
            overlays,
            id,
            Some(TargetKind::Entity(source)),
            rules,
            true,
        );
    }
}

#[cfg(all(test, tests_sim_world_techno))]
#[path = "building_retaliation_tests.rs"]
mod tests;
