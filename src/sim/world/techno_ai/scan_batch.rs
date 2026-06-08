use std::collections::BTreeSet;

use super::target_scan::{TargetingSlot, passive_acquire_gate};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::object_type::ObjectType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::combat_weapon::{
    AttackerFacts, attacker_facts, controlled_transport_house, is_ally_by_object, weapon_range,
};
use crate::sim::combat::fire_error::FireError;
use crate::sim::combat::fire_error_world::{FireSubject, FirerPart};
use crate::sim::combat::greatest_threat::{RetargetAfterStop, ThreatScanOutcome};
use crate::sim::combat::{ScanMission, TargetKind};
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionId;
use crate::sim::mission::mega_mission::ArrivalStep;
use crate::sim::mission::mega_mission::foot_arrival_step;
use crate::sim::movement::FacingClass;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::world::LogicVector;
use crate::sim::world::Simulation;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::display_layers::DisplayLayers;
use crate::sim::world::planning::PlanningState;
use crate::sim::world::techno_ai::target_scan::direct_scan_coord;
use crate::sim::world::techno_ai::target_scan::selected_weapon_fire_error;
use crate::sim::world::techno_ai::target_scan::threat_scan;
use crate::sim::world::world_spawn::entity_object_type;
use crate::util::fixed_math::SimFixed;

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct ScanBatch {

    #[serde(skip)]
    answers: Vec<ScanAnswer>,

    #[serde(skip)]
    released: BTreeSet<u64>,

    #[serde(skip)]
    blink_started: bool,

    #[cfg(test)]
    #[serde(skip)]
    used: usize,
}

pub(in crate::sim::world) type ScanAnswer = (u64, Option<BatchedScan>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ScanCall {

    Turn,

    Direct,
}

#[derive(Clone, Debug)]
pub(in crate::sim::world) struct BatchedScan {

    call: ScanCall,
    mask: ScanMission,
    scan_coord: Option<[i32; 3]>,
    key: ScannerKey,
    outcome: ThreatScanOutcome,

    pick_house: Option<(InternedId, bool)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ScannerKey {
    owner: InternedId,
    type_ref: InternedId,
    cell: (u16, u16, u8),
    exact_z: Option<i32>,
    sub_cell: (SimFixed, SimFixed),
    body_facing: FacingClass,
    barrel_facing: Option<FacingClass>,
    mission: MissionId,
    retarget_after_stop: RetargetAfterStop,
    berserk: bool,

    facts: AttackerFacts,

    ranges: [i32; 2],

    transport_controller: Option<InternedId>,

    team: Option<(u64, bool)>,

    lost_building: Option<u64>,

    enemy: (Option<InternedId>, bool),

    fire: FirerPart,
}

impl ScannerKey {
    fn of(
        occupancy: &OccupancyGrid,
        entities: &EntityStore,
        voxel_anims: &VoxelAnimStore,
        interner: &StringInterner,
        terrain_objects: &TerrainObjectStore,
        session: &ScenarioSession,
        alliances: &HouseAlliances,
        active_wave_links: &ActiveWaveLinks,
        teams: &TeamScriptVm,
        houses: &Houses,
        terrain: Option<&ResolvedTerrainGrid>,
        overlays: Option<&OverlayGrid>,
        power_states: &PowerStates,
        entity: &GameEntity,
        obj: &ObjectType,
        rules: &RuleSet,
    ) -> Self {
        let position = &entity.position;
        let house = houses.get(&entity.owner());
        Self {
            owner: entity.owner(),
            type_ref: entity.type_ref(),
            cell: (position.rx(), position.ry(), position.z()),
            exact_z: position.exact_z_leptons(),
            sub_cell: (position.sub_x(), position.sub_y()),
            body_facing: entity.body_facing,
            barrel_facing: entity.barrel_facing,
            mission: entity.mission.current(),
            retarget_after_stop: entity.seldom.foot_retarget_after_stop,
            berserk: entity.berserk.is_active(),
            facts: attacker_facts(entity, obj),
            ranges: [0, 1].map(|index| weapon_range(entity, obj, index, entities, rules, interner)),
            transport_controller: controlled_transport_house(entities, rules, interner, entity),
            team: teams.team_for_member(entity.stable_id()),
            lost_building: house.and_then(|house| house.lost_building()),
            enemy: house.map_or((None, false), |house| {
                (
                    house.enemy_house(),
                    house.strategy_emergency().all_to_hunt_bias(),
                )
            }),
            fire: FireSubject {
                occupancy,
                entities,
                voxel_anims,
                interner,
                terrain_objects,
                session,
                alliances,
                active_wave_links,
                houses,
                terrain,
                overlays,
                power_states,
                rules,
                fog: None,
                firer: entity,
                obj,
                target: None,
                weapon_index: 0,
            }
            .firer_part(),
        }
    }
}

pub(in crate::sim::world) struct PassScans<'a> {
    rules: &'a RuleSet,
    overlay_registry: Option<&'a OverlayTypeRegistry>,
    dummy: SharedCellDummy,
    now: u32,
}

impl PassScans<'_> {

    pub(in crate::sim::world) fn answer(
        &self,
        playfield_bounds: Option<PlayfieldBounds>,
        playfield_size_height: Option<i32>,
        logic: &LogicVector,
        display: &DisplayLayers,
        occupancy: &OccupancyGrid,
        raw_occupation: &RawCellOccupationGrid,
        entities: &EntityStore,
        voxel_anims: &VoxelAnimStore,
        interner: &StringInterner,
        type_tech_levels: &TypeTechLevels,
        terrain_objects: &TerrainObjectStore,
        session: &ScenarioSession,
        rng: &SimRng,
        fog: &FogState,
        alliances: &HouseAlliances,
        active_wave_links: &ActiveWaveLinks,
        teams: &TeamScriptVm,
        houses: &Houses,
        zone_grid: Option<&ZoneGrid>,
        path_grid: Option<&PathGrid>,
        terrain: Option<&ResolvedTerrainGrid>,
        overlays: Option<&OverlayGrid>,
        power_states: &PowerStates,
        planning: &PlanningState,
        index: usize,
    ) -> Option<ScanAnswer> {

        let id = *logic.as_slice().get(index)?;
        let (entity, quiet) = entities.get_and_quiet(id)?;
        if !scan_may_be_due(entity, self.now) {
            return None;
        }
        self.scan(
            playfield_bounds,
            playfield_size_height,
            display,
            occupancy,
            raw_occupation,
            entities,
            voxel_anims,
            interner,
            type_tech_levels,
            terrain_objects,
            session,
            rng,
            fog,
            alliances,
            active_wave_links,
            teams,
            houses,
            zone_grid,
            path_grid,
            terrain,
            overlays,
            power_states,
            id,
            entity,
            ScanCall::Turn,
            || {
                scan_ahead(
                    occupancy,
                    entities,
                    voxel_anims,
                    interner,
                    terrain_objects,
                    session,
                    fog,
                    alliances,
                    active_wave_links,
                    teams,
                    houses,
                    terrain,
                    overlays,
                    power_states,
                    planning,
                    id,
                    entity,
                    quiet,
                    self.rules,
                    self.overlay_registry,
                )
            },
        )
    }

    fn scan(
        &self,
        playfield_bounds: Option<PlayfieldBounds>,
        playfield_size_height: Option<i32>,
        display: &DisplayLayers,
        occupancy: &OccupancyGrid,
        raw_occupation: &RawCellOccupationGrid,
        entities: &EntityStore,
        voxel_anims: &VoxelAnimStore,
        interner: &StringInterner,
        type_tech_levels: &TypeTechLevels,
        terrain_objects: &TerrainObjectStore,
        session: &ScenarioSession,
        rng: &SimRng,
        fog: &FogState,
        alliances: &HouseAlliances,
        active_wave_links: &ActiveWaveLinks,
        teams: &TeamScriptVm,
        houses: &Houses,
        zone_grid: Option<&ZoneGrid>,
        path_grid: Option<&PathGrid>,
        terrain: Option<&ResolvedTerrainGrid>,
        overlays: Option<&OverlayGrid>,
        power_states: &PowerStates,
        id: u64,
        entity: &GameEntity,
        call: ScanCall,
        foresee: impl FnOnce() -> Option<(ScanMission, Option<[i32; 3]>)>,
    ) -> Option<ScanAnswer> {
        let Self {
            rules,
            overlay_registry,
            ..
        } = *self;
        let (answer, stamped) = self.dummy.detached_stamps(|| {
            let obj = entity_object_type(interner, entity, rules)?;
            if obj.distributed_fire {
                return None;
            }
            let (mask, scan_coord) = foresee()?;
            let outcome = threat_scan(
                playfield_bounds,
                playfield_size_height,
                display,
                occupancy,
                raw_occupation,
                entities,
                voxel_anims,
                interner,
                type_tech_levels,
                terrain_objects,
                session,
                rng,
                fog,
                alliances,
                active_wave_links,
                teams,
                houses,
                zone_grid,
                path_grid,
                terrain,
                overlays,
                power_states,
                rules,
                overlay_registry,
                id,
                mask,
                scan_coord,
            );
            let pick_house = outcome
                .object()
                .and_then(|pick| entities.get(pick))
                .map(|pick| {
                    (
                        pick.owner(),
                        scanner_allies(interner, alliances, entity, pick.owner()),
                    )
                });
            Some(BatchedScan {
                call,
                mask,
                scan_coord,
                key: ScannerKey::of(
                    occupancy,
                    entities,
                    voxel_anims,
                    interner,
                    terrain_objects,
                    session,
                    alliances,
                    active_wave_links,
                    teams,
                    houses,
                    terrain,
                    overlays,
                    power_states,
                    entity,
                    obj,
                    rules,
                ),
                outcome,
                pick_house,
            })
        });

        answer
            .filter(|answer| {
                !stamped
                    && !answer.outcome.drew_scenario_rng()
                    && !matches!(answer.outcome.target(), Some(TargetKind::Cell(..)))
            })
            .map(|answer| (id, Some(answer)))
    }
}

impl Simulation {

    pub fn batch_target_scans(&mut self) {
        batch_target_scans(&mut self.scan_batch)
    }
}

pub fn batch_target_scans(scan_batch_slot: &mut Option<crate::sim::world::techno_ai::ScanBatch>) {
    scan_batch_slot.get_or_insert_with(ScanBatch::default);
}

impl Simulation {

    pub(crate) fn target_scans_batched(&self) -> bool {
        self.scan_batch.is_some()
    }
}

pub(in crate::sim::world) fn batched_scans<'a>(
    scan_batch: Option<&crate::sim::world::techno_ai::ScanBatch>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &'a RuleSet,
    overlay_registry: Option<&'a OverlayTypeRegistry>,
) -> Option<PassScans<'a>> {
    let (Some(terrain), Some(_)) = (resolved_terrain, scan_batch) else {
        return None;
    };
    Some(PassScans {
        rules,
        overlay_registry,
        dummy: terrain.shared_cell_dummy(),
        now: binary_frame,
    })
}

pub(in crate::sim::world) fn batched_scan_objects(logic: &LogicVector) -> usize {
    logic.as_slice().len()
}

pub(in crate::sim::world) fn install_scan_answers(
    scan_batch_slot: &mut Option<crate::sim::world::techno_ai::ScanBatch>,
    mut answers: Vec<ScanAnswer>,
) {
    answers.sort_unstable_by_key(|&(id, _)| id);
    if let Some(batch) = scan_batch_slot.as_mut() {
        batch.answers = answers;
    }
}

pub(crate) fn answer_batched_direct_scans(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    display: &DisplayLayers,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &TeamScriptVm,
    houses: &Houses,
    scan_batch_slot: &mut Option<crate::sim::world::ScanBatch>,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    scanners: &[u64],
    mask: ScanMission,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
) {
    let Some(scans) = batched_scans(
        scan_batch_slot.as_ref(),
        terrain,
        session.binary_frame(),
        rules,
        overlay_registry,
    ) else {
        return;
    };
    let answers = crate::sim::parallel::filter_map_indices(scanners.len(), |index| {
        let id = scanners[index];
        let entity = entities.get(id)?;
        scans.scan(
            playfield_bounds,
            playfield_size_height,
            display,
            occupancy,
            raw_occupation,
            entities,
            voxel_anims,
            interner,
            type_tech_levels,
            terrain_objects,
            session,
            rng,
            fog,
            alliances,
            active_wave_links,
            teams,
            houses,
            zone_grid,
            path_grid,
            terrain,
            overlays,
            power_states,
            id,
            entity,
            ScanCall::Direct,
            || Some((mask, Some(direct_scan_coord(terrain, entity)))),
        )
    });
    install_scan_answers(&mut *scan_batch_slot, answers);
}

pub(crate) fn finish_batched_scans(
    scan_batch_slot: &mut Option<crate::sim::world::techno_ai::ScanBatch>,
) {
    if let Some(batch) = scan_batch_slot.as_mut() {
        batch.answers.clear();
        batch.released.clear();
        batch.blink_started = false;
    }
}

pub(crate) fn note_disguise_blink_started(
    scan_batch_slot: &mut Option<crate::sim::world::techno_ai::ScanBatch>,
) {
    if let Some(batch) = scan_batch_slot.as_mut()
        && !batch.answers.is_empty()
    {
        batch.blink_started = true;
    }
}

pub(in crate::sim::world) fn release_batched_scan_pick(
    scan_batch_slot: &mut Option<crate::sim::world::techno_ai::ScanBatch>,
    pick: u64,
) {
    if let Some(batch) = scan_batch_slot.as_mut()
        && !batch.answers.is_empty()
    {
        batch.released.insert(pick);
    }
}

fn scan_ahead(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &TeamScriptVm,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    planning: &PlanningState,
    id: u64,
    entity: &GameEntity,
    quiet: bool,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
) -> Option<(ScanMission, Option<[i32; 3]>)> {
    if !quiet
        && (entity.ai_frozen()
            || (matches!(
                entity.category(),
                EntityCategory::Unit | EntityCategory::Infantry
            ) && entity.active_tube().is_some()))
    {
        return None;
    }
    if let Some(post) = super::mission_handlers::foot_area_guard_scan_ahead(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        houses,
        terrain,
        id,
        rules,
    ) {
        return Some((ScanMission::AreaGuard, Some(post)));
    }
    if super::mission_handlers::foot_hunt_scans_ahead(
        entities, interner, session, houses, id, rules,
    ) {
        return Some((ScanMission::Hunt, None));
    }
    let unheld = entity.attack_target.target().is_none();
    let scans = match super::target_scan::targeting_slot(entity, session.binary_frame()) {
        TargetingSlot::Skip => false,
        TargetingSlot::ArrivalHandler => matches!(
            foot_arrival_step(occupancy, entities, voxel_anims, interner, terrain_objects, session, fog, alliances, active_wave_links, houses, terrain, overlays, power_states, id, rules, overlay_registry),
            Some(ArrivalStep::Scan { drop_tarcom, .. }) if drop_tarcom || unheld
        ),
        TargetingSlot::PassiveAcquire => {
            unheld
                && passive_acquire_gate(
                    occupancy,
                    entities,
                    voxel_anims,
                    interner,
                    terrain_objects,
                    session,
                    fog,
                    alliances,
                    active_wave_links,
                    teams,
                    houses,
                    terrain,
                    overlays,
                    power_states,
                    planning,
                    id,
                    rules,
                    entity.passive_acquire_mission(),
                )
        }
    };
    scans.then_some((ScanMission::Guard, None))
}

fn scanner_allies(
    interner: &StringInterner,
    alliances: &HouseAlliances,
    scanner: &GameEntity,
    owner: InternedId,
) -> bool {
    is_ally_by_object(Some(alliances), interner, scanner.owner(), owner)
}

pub(super) fn take_batched_scan(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &TeamScriptVm,
    houses: &Houses,
    scan_batch_slot: &mut Option<crate::sim::world::ScanBatch>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    call: ScanCall,
    rules: &RuleSet,
    id: u64,
    mask: ScanMission,
    scan_coord: Option<[i32; 3]>,
) -> Option<ThreatScanOutcome> {
    let batch = scan_batch_slot.as_mut()?;
    let index = batch
        .answers
        .binary_search_by_key(&id, |&(scanner, _)| scanner)
        .ok()?;
    let slot = &mut batch.answers[index].1;

    if !slot.as_ref().is_some_and(|answer| {
        (answer.call, answer.mask, answer.scan_coord) == (call, mask, scan_coord)
    }) {
        return None;
    }
    let answer = slot.take()?;
    let released = answer
        .outcome
        .object()
        .is_some_and(|pick| batch.released.contains(&pick))
        || (batch.blink_started && answer.outcome.met_idle_disguise());
    let scanner = entities.get(id)?;
    let obj = entity_object_type(interner, scanner, rules)?;
    if released
        || ScannerKey::of(
            occupancy,
            entities,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            active_wave_links,
            teams,
            houses,
            terrain,
            overlays,
            power_states,
            scanner,
            obj,
            rules,
        ) != answer.key
    {
        return None;
    }
    if let Some(pick) = answer.outcome.object() {
        let pick_house = entities.get(pick).map(|pick| {
            (
                pick.owner(),
                scanner_allies(interner, alliances, scanner, pick.owner()),
            )
        });
        if pick_house != answer.pick_house {
            return None;
        }
        let check_range = mask == ScanMission::Guard;
        let refused = match selected_weapon_fire_error(
            occupancy,
            entities,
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
            TargetKind::Entity(pick),
            check_range,
        ) {
            FireError::Illegal | FireError::Cant => true,
            FireError::Range => check_range,
            _ => false,
        };
        if refused {
            return None;
        }
    }
    #[cfg(test)]
    {
        scan_batch_slot.as_mut().unwrap().used += 1;
    }
    Some(answer.outcome)
}

#[cfg(test)]
pub(crate) fn batched_scans_used(
    scan_batch: Option<&crate::sim::world::techno_ai::ScanBatch>,
) -> usize {
    scan_batch.map_or(0, |batch| batch.used)
}

fn scan_may_be_due(entity: &GameEntity, now: u32) -> bool {
    use crate::sim::mission::MissionType;
    let unheld = entity.attack_target.target().is_none();
    let handler_scans = unheld
        && matches!(
            entity.mission.current().known(),
            Some(MissionType::AreaGuard | MissionType::Hunt)
        )
        && matches!(
            entity.category(),
            EntityCategory::Unit | EntityCategory::Infantry
        )
        && entity.mission_handler_due(now);
    handler_scans
        || match super::target_scan::targeting_slot(entity, now) {
            TargetingSlot::Skip => false,
            TargetingSlot::ArrivalHandler => true,
            TargetingSlot::PassiveAcquire => unheld,
        }
}

#[cfg(all(test, tests_sim_world_techno))]
#[path = "scan_batch_tests.rs"]
mod tests;
