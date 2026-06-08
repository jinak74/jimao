use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::components::NavTargetRef;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::ground_pose::object_location;
#[cfg(all(test, tests_sim_world_t_z))]
use crate::sim::radio::transmit;
use crate::sim::radio::{RadioMessage, RadioPayload, RadioResponse};
use crate::util::native_x87::{X87Chop53, distance_3d_leptons, sqrt_approx_f32};

use super::{FrameEffects, Simulation};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::production::ProductionState;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::house_base::house_unit_repair_stations;
use std::ops::ControlFlow;

pub(crate) fn unit_mission_repair_rate(entities: &EntityStore, id: u64, rules: &RuleSet) -> i32 {
    let mission = entities
        .get(id)
        .and_then(|unit| unit.mission.current().known());
    rules
        .mission_control
        .rate_frames(mission.unwrap_or(MissionType::Repair))
}

fn unit_repair_reach() -> i32 {
    let diagonal = sqrt_approx_f32(X87Chop53::load_i32(2 * 256 * 256))
        .and_then(X87Chop53::load_f32)
        .expect("Sqrt_Approx of a finite square is finite");
    X87Chop53::ftol_i32_low_masked(X87Chop53::mul(diagonal, X87Chop53::load_i32(20)))
}

pub(crate) fn unit_mission_repair(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    production: &ProductionState,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    ares_tunnels: &AresTunnels,
    id: u64,
    rules: &RuleSet,
) -> ControlFlow<i32> {
    use crate::sim::miner::miner_system::find_docking_bay;

    let bay = find_docking_bay(
        playfield_bounds,
        playfield_size_height,
        &mut *substrate,
        interner,
        production,
        terrain_objects,
        session,
        alliances,
        &mut *lifecycle_test_events,
        houses,
        zone_grid,
        terrain,
        ares_tunnels,
        rules,
        id,
        &rules.repair_bay_types,
        false,
        false,
    );
    crate::sim::miner::miner_system::unit_ai_clear_harvesting(&mut *substrate, id);
    if let Some(bay) = bay {
        if crate::sim::radio::transmit_object_message(
            &mut *substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            session.binary_frame(),
            &mut *lifecycle_test_events,
            id,
            bay,
            RadioMessage::Hello,
            RadioPayload::default(),
            rules,
        ) == RadioResponse::Roger
        {
            let _ = mission_queue_exact(
                &substrate.occupancy,
                &mut substrate.entities,
                interner,
                houses,
                terrain,
                session.binary_frame(),
                id,
                MissionId::from_known(MissionType::Enter),
                0,
                session.binary_frame(),
                &LiveReadyInputProvider { rules },
            );
            return ControlFlow::Break(1);
        }
    } else if find_docking_bay(
        playfield_bounds,
        playfield_size_height,
        &mut *substrate,
        interner,
        production,
        terrain_objects,
        session,
        alliances,
        &mut *lifecycle_test_events,
        houses,
        zone_grid,
        terrain,
        ares_tunnels,
        rules,
        id,
        &rules.repair_bay_types,
        true,
        false,
    )
    .is_some()
    {
        substrate.call_follow_ups.idle(id);
    }
    ControlFlow::Continue(())
}

impl Simulation {

    pub(crate) fn unit_ai_seek_repair(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        if self.session.binary_frame() & 0xF != 0 {
            return;
        }
        let Some(unit) = self.substrate.entities.get(id) else {
            return;
        };
        let current = unit.mission.current();
        let area_guard = current == MissionId::from_known(MissionType::AreaGuard);
        if unit.category() != EntityCategory::Unit
            || !(area_guard || current == MissionId::from_known(MissionType::Guard))
            || self
                .houses
                .get(&unit.owner())
                .is_none_or(|house| house.is_controlled_by_human(self.session.rule_policy()))
            || unit.mission.queued() != MissionId::NONE
        {
            return;
        }
        let Some(object) = self.object_type(unit.type_ref(), rules) else {
            return;
        };
        if unit.health.current() >= object.strength
            || (unit.archive_target().is_some() && !area_guard)
            || object.harvester
            || object.weeder
        {
            return;
        }
        let Some(station) = nearest_unit_repair_station(
            &mut self.substrate,
            &self.interner,
            &self.terrain_objects,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &self.houses,
            self.resolved_terrain.as_ref(),
            &self.ares_tunnels,
            self.session.binary_frame(),
            id,
            rules,
        ) else {
            return;
        };
        let Some(unit) = self.substrate.entities.get_mut(id) else {
            return;
        };
        if unit.archive_target().is_none() {
            let post = TargetKind::Cell(unit.position.rx(), unit.position.ry());
            unit.set_archive_target(Some(post));
        }
        let now = self.session.binary_frame();
        let _ = mission_queue_exact(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.interner,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            id,
            MissionId::from_known(MissionType::Enter),
            0,
            now,
            &LiveReadyInputProvider { rules },
        );
        let _ = self.assign_target_represented(id, None, rules, effects);
        let _ = self.assign_destination_represented(
            id,
            Some(NavTargetRef::object(station)),
            rules,
            effects,
        );
    }
}

fn nearest_unit_repair_station(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    ares_tunnels: &AresTunnels,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> Option<u64> {
    let owner = substrate.entities.get(id)?.owner();
    let reach = unit_repair_reach();
    let mut best = None;
    let mut best_distance = i32::MAX;
    for station in house_unit_repair_stations(&substrate.entities, interner, houses, owner, rules) {

        if rules.ares()
            && !ares_repair_bay_accepts(&substrate.entities, interner, id, station, rules)
        {
            continue;
        }
        let answer = crate::sim::radio::transmit_object_message(
            &mut *substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            resolved_terrain,
            binary_frame,
            &mut *lifecycle_test_events,
            id,
            station,
            crate::sim::radio::RadioMessage::CanEnter,
            crate::sim::radio::RadioPayload::default(),
            rules,
        );

        if answer == RadioResponse::None || rules.ares() && answer != RadioResponse::Roger {
            continue;
        }
        let (Some(unit), Some(building)) =
            (substrate.entities.get(id), substrate.entities.get(station))
        else {
            continue;
        };
        let terrain = resolved_terrain;
        let from = object_location(unit, terrain);
        let to = object_location(building, terrain);
        let distance = distance_3d_leptons([to.x, to.z, to.y], [from.x, from.z, from.y]);
        if distance < best_distance && distance < reach {
            best_distance = distance;
            best = Some(station);
        }
    }
    best
}

fn ares_repair_bay_accepts(
    entities: &EntityStore,
    interner: &StringInterner,
    unit: u64,
    bay: u64,
    rules: &RuleSet,
) -> bool {
    let (Some(unit), Some(bay)) = (
        entities
            .get(unit)
            .and_then(|entity| interner.object_type(entity.type_ref(), rules)),
        entities
            .get(bay)
            .and_then(|entity| interner.object_type(entity.type_ref(), rules)),
    ) else {
        return false;
    };
    !(unit.balloon_hover
        || bay.naval != unit.naval
        || bay.factory_rtti() == 3
        || bay.helipad
        || bay.hover_pad && !rules.general.separate_aircraft)
}

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "unit_repair_seek_tests.rs"]
mod tests;
