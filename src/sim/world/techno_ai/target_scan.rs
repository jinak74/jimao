use super::ObjectAiCtx;
use super::scan_batch::ScanCall;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::weapon_type::WeaponType;
use crate::sim::capture_manager::capture_manager_is_full;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::fire_error::FireError;
use crate::sim::combat::fire_error_world::FireSubject;
use crate::sim::combat::{ScanMission, TargetKind, combat_weapon};
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::mission::timer::MissionTimer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::ScanBatch;
use crate::sim::world::Simulation;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::display_layers::DisplayLayers;
use crate::sim::world::planning::PlanningState;
use crate::sim::world::planning::planning_has_remaining_nodes;
use crate::sim::world::sim_house_ownership::owner_is_human;
use crate::sim::world::techno_ai::scan_batch::take_batched_scan;
use crate::sim::world::world_spawn::entity_object_type;

const AREA_GUARD_MISSION: i32 = 0xB;

const PASSIVE_SCAN_CONSTRUCTION_DELAY_FRAMES: u32 = 45;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PassiveScan {
    timer: MissionTimer,
    last_scan_frame: u32,
    acquired: bool,
}

impl Default for PassiveScan {
    fn default() -> Self {
        Self::new(0)
    }
}

impl PassiveScan {

    pub(crate) fn new(frame: u32) -> Self {
        Self {
            timer: MissionTimer::armed(frame, PASSIVE_SCAN_CONSTRUCTION_DELAY_FRAMES),
            last_scan_frame: frame,
            acquired: false,
        }
    }

    pub const fn timer(self) -> MissionTimer {
        self.timer
    }

    pub(crate) const fn last_scan_frame(self) -> u32 {
        self.last_scan_frame
    }

    pub const fn acquired(self) -> bool {
        self.acquired
    }

    pub(crate) fn arm_timer(&mut self, start: u32, duration: u32) {
        self.timer.arm(start, duration);
    }

    fn stamp_scan(&mut self, frame: u32) {
        self.last_scan_frame = frame;
    }

    fn mark_acquired(&mut self) {
        self.acquired = true;
    }

    pub(crate) fn ares_lose_target_now(&mut self) {
        self.acquired = true;
    }

    pub(crate) fn clear_acquired(&mut self) {
        self.acquired = false;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_passive_scan_timer_for_test(&mut self, timer: MissionTimer) {
        self.timer = timer;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn timer_mut_for_test(&mut self) -> &mut MissionTimer {
        &mut self.timer
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_last_target_scan_frame_for_test(&mut self, frame: u32) {
        self.last_scan_frame = frame;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_passively_acquired_target_for_test(&mut self, acquired: bool) {
        self.acquired = acquired;
    }
}

pub(super) trait ScanHost {

    type Weapon: Copy;

    fn frame(&self) -> i32;

    fn set_last_scan_frame(&mut self, frame: i32);

    fn committed_area_guard(&self) -> bool;

    fn random_ranged(&mut self, min: i32, max: i32) -> i32;

    fn targeting_delay(&self, area_guard: bool) -> i32;

    fn arm_targeting_timer(&mut self, start: i32, duration: i32);

    fn target(&self) -> Option<TargetKind>;

    fn passively_acquired(&self) -> bool;

    fn select_weapon(&mut self, target: Option<TargetKind>) -> i32;

    fn fire_error(&mut self, target: Option<TargetKind>, weapon: i32) -> FireError;

    fn has_spawn_manager(&self) -> bool;

    fn clear_spawn_targets(&mut self);

    fn assign_target(&mut self, target: Option<TargetKind>);

    fn greatest_threat(&mut self, mask: ScanMission) -> Option<TargetKind>;

    fn distributed_fire(&mut self) -> bool;

    fn distribute_fire(&mut self);

    fn weapon(&mut self, index: i32) -> Option<Self::Weapon>;

    fn inaccurate(&self, weapon: Self::Weapon) -> bool;

    fn is_techno(&self, target: TargetKind) -> bool;

    fn estimated_damage(&mut self, target: TargetKind, weapon: Self::Weapon) -> i32;

    fn debit(&mut self, target: TargetKind, amount: i32);
}

pub(super) fn retaliate_and_scan<H: ScanHost>(host: &mut H, mask: ScanMission) -> bool {
    let frame = host.frame();
    host.set_last_scan_frame(frame);
    let area_guard = host.committed_area_guard();
    let draw = host.random_ranged(0, 2);
    let duration = host.targeting_delay(area_guard).wrapping_add(draw);
    host.arm_targeting_timer(frame, duration);

    if host.target().is_some() && host.passively_acquired() {
        let weapon = host.select_weapon(host.target());
        match host.fire_error(host.target(), weapon) {
            FireError::Cant if host.has_spawn_manager() => host.clear_spawn_targets(),
            FireError::Cant | FireError::Illegal | FireError::Range => host.assign_target(None),
            _ => {}
        }
    }

    if host.target().is_none() {
        let pick = host.greatest_threat(mask);
        if host.distributed_fire() {
            host.distribute_fire();
            return host.target().is_some();
        }
        if pick.is_some() {
            host.assign_target(pick);
        }
        let weapon_index = host.select_weapon(host.target());
        let techno_pick = pick.filter(|pick| host.is_techno(*pick));
        let weapon = host.weapon(weapon_index);
        if let (Some(pick), Some(weapon)) = (techno_pick, weapon)
            && !host.inaccurate(weapon)
        {
            let amount = host.estimated_damage(pick, weapon);
            host.debit(pick, amount);
        }
    }
    host.target().is_some()
}

pub(crate) fn scan(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    mask: ScanMission,
    ctx: &mut ObjectAiCtx<'_>,
    scan_coord: Option<[i32; 3]>,
) -> bool {
    if !sim.substrate.entities.contains(id) {
        return false;
    }

    if rules.kratos()
        && sim
            .substrate
            .entities
            .get(id)
            .and_then(|entity| entity_object_type(&sim.interner, entity, rules))
            .is_some_and(|object| object.kratos_freeze().frozen())
    {
        return false;
    }
    retaliate_and_scan(
        &mut WorldScan {
            sim,
            rules,
            id,
            ctx: ctx.reborrow(),
            scan_coord,
        },
        mask,
    )
}

pub(super) fn passive_acquire_step(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
) {
    let Some(entity) = sim.substrate.entities.get(id) else {
        return;
    };
    match targeting_slot(entity, sim.session.binary_frame()) {
        TargetingSlot::Skip => {}
        TargetingSlot::ArrivalHandler => sim.foot_arrival_target_handler(id, rules, ctx),
        TargetingSlot::PassiveAcquire => {
            passive_target_acquire(sim, id, rules, ctx);
        }
    }
}

pub(super) enum TargetingSlot {

    Skip,

    ArrivalHandler,

    PassiveAcquire,
}

pub(super) fn targeting_slot(
    entity: &crate::sim::game_entity::GameEntity,
    now: u32,
) -> TargetingSlot {
    if !entity.passive_scan.timer().due(now) {
        return TargetingSlot::Skip;
    }
    targeting_slot_when_due(entity)
}

fn targeting_slot_when_due(entity: &crate::sim::game_entity::GameEntity) -> TargetingSlot {
    if entity.seldom.mega_mission.is_attack_move() {
        return TargetingSlot::ArrivalHandler;
    }
    let mission = entity.passive_acquire_mission();
    if !matches!(
        mission,
        MissionType::Move | MissionType::Guard | MissionType::Harvest
    ) {
        return TargetingSlot::Skip;
    }
    TargetingSlot::PassiveAcquire
}

pub(in crate::sim::world) fn passive_block_acts(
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
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    power_states: &PowerStates,
    planning: &PlanningState,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    match targeting_slot_when_due(entity) {
        TargetingSlot::Skip => false,
        TargetingSlot::ArrivalHandler => true,
        TargetingSlot::PassiveAcquire => passive_acquire_gate(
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
        ),
    }
}

pub(crate) fn passive_target_acquire(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
) -> bool {
    let Some(mission) = sim
        .substrate
        .entities
        .get(id)
        .map(|entity| entity.passive_acquire_mission())
    else {
        return false;
    };
    if !passive_acquire_gate(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &sim.team_script_vm,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &sim.power_states,
        &sim.planning,
        id,
        rules,
        mission,
    ) {
        return false;
    }
    let now = sim.session.binary_frame();
    let Some(entity) = sim.substrate.entities.get_mut(id) else {
        return false;
    };
    entity.passive_scan.stamp_scan(now);
    let before = entity.attack_target.target();
    let held = scan(sim, id, rules, ScanMission::Guard, ctx, None);
    if let Some(entity) = sim.substrate.entities.get_mut(id)
        && held
        && entity.attack_target.target() != before
    {
        entity.passive_scan.mark_acquired();
    }
    held
}

pub(super) fn passive_acquire_gate(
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
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    power_states: &PowerStates,
    planning: &PlanningState,
    id: u64,
    rules: &RuleSet,
    mission: MissionType,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    let is_foot = matches!(
        entity.category(),
        EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
    );
    if mission == MissionType::Move
        && entity.attack_target.target().is_none()
        && is_foot
        && !owner_is_human(session, houses, entity.owner())
        && teams
            .member_team_type(id)
            .is_some_and(|team_type| !team_type.suicide && team_type.aggressive)
    {
        return true;
    }
    if !can_acquire_target(entities, interner, session, houses, id, rules) {
        return false;
    }
    let Some(obj) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    if mission == MissionType::Move
        && let Some(passes) = parked_on_move(terrain, planning, entity, obj, is_foot)
    {
        return passes;
    }
    if obj.opportunity_fire {
        return true;
    }
    if mission != MissionType::Guard {
        return false;
    }
    let (slot, _) = combat_weapon::deploy_weapon(obj, entity.veterancy.rank());
    let target = entity.attack_target.target();
    let area_fire = fire_subject(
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
        target,
        slot,
    )
    .and_then(|subject| subject.weapon_at(slot).map(|weapon| weapon.area_fire))
    .unwrap_or(false);
    !(area_fire
        && select_weapon(
            entities,
            interner,
            terrain_objects,
            alliances,
            terrain,
            overlays,
            session.binary_frame(),
            rules,
            id,
            target,
        ) == slot)
}

fn parked_on_move(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    planning: &PlanningState,
    entity: &crate::sim::game_entity::GameEntity,
    obj: &crate::rules::object_type::ObjectType,
    is_foot: bool,
) -> Option<bool> {

    let on_own_cell = || {
        let Some(terrain) = resolved_terrain else {

            return entity.navigation.nav_com()
                == Some(crate::sim::components::NavTargetRef::cell(
                    entity.position.rx(),
                    entity.position.ry(),
                ));
        };
        let query = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        let physical = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        let cell = crate::sim::movement::ground_pose::query_object_cell(&query, physical);
        match entity.navigation.nav_com() {
            Some(crate::sim::components::NavTargetRef::Cell { rx, ry }) => {
                use crate::map::cell_index::NativeCellIdentity;
                let nav = terrain
                    .native_fixed_cell_index(rx as i16, ry as i16)
                    .map_or(NativeCellIdentity::Dummy, NativeCellIdentity::Real);
                cell == nav
            }
            _ => false,
        }
    };
    if obj.balloon_hover {
        if !is_foot {
            return Some(false);
        }
        if on_own_cell() && !planning_has_remaining_nodes(planning, entity.stable_id()) {
            return Some(true);
        }
    }
    (entity.category() == EntityCategory::Unit
        && obj.is_simple_deployer
        && on_own_cell()
        && !planning_has_remaining_nodes(planning, entity.stable_id()))
    .then_some(true)
}

pub(super) fn can_acquire_target(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    if entity.temporal.is_warping_someone() {
        return false;
    }

    if rules.ares() && entity.driver_killed() {
        return false;
    }
    if entity.seldom.slave.owner().is_some() {
        return false;
    }
    let Some(obj) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    if !obj.can_passive_acquire {
        return false;
    }
    if entity.category() == EntityCategory::Structure
        && obj.can_be_occupied
        && entity.passenger_role().occupants().is_empty()
    {
        return false;
    }
    if capture_manager_is_full(entities, interner, entity.stable_id(), rules) {
        return false;
    }
    if entity.category() == EntityCategory::Infantry
        && obj.engineer
        && owner_is_human(session, houses, entity.owner())
    {
        return false;
    }
    combat_weapon::is_armed(entity, obj, entities, rules, interner)
}

fn fire_subject<'a>(
    occupancy: &'a OccupancyGrid,
    entities: &'a EntityStore,
    voxel_anims: &'a VoxelAnimStore,
    interner: &'a StringInterner,
    terrain_objects: &'a TerrainObjectStore,
    session: &'a ScenarioSession,
    fog: &'a FogState,
    alliances: &'a HouseAlliances,
    active_wave_links: &'a ActiveWaveLinks,
    houses: &'a Houses,
    terrain: Option<&'a ResolvedTerrainGrid>,
    overlays: Option<&'a crate::sim::overlay_grid::OverlayGrid>,
    power_states: &'a PowerStates,
    rules: &'a RuleSet,
    id: u64,
    target: Option<TargetKind>,
    weapon_index: i32,
) -> Option<FireSubject<'a>> {
    let firer = entities.get(id)?;
    let obj = interner.object_type(firer.type_ref(), rules)?;
    Some(FireSubject {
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
        fog: Some(fog.fire_view(alliances)),
        firer,
        obj,
        target,
        weapon_index,
    })
}

pub(crate) fn weapon_at_index<'r>(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &'r RuleSet,
    id: u64,
    index: i32,
) -> Option<&'r WeaponType> {

    let firer = entities.get(id)?;
    let obj = interner.object_type(firer.type_ref(), rules)?;
    combat_weapon::get_weapon(firer, obj, index, entities, rules, interner)
}

pub(super) fn select_weapon(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    id: u64,
    target: Option<TargetKind>,
) -> i32 {
    let Some(firer) = entities.get(id) else {
        return 0;
    };
    let Some(obj) = interner.object_type(firer.type_ref(), rules) else {
        return 0;
    };
    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);

    combat_weapon::select_weapon_index_against_in_query(
        rules,
        firer,
        obj,
        &combat_weapon::attacker_facts(firer, obj),
        target.as_ref(),
        entities,
        terrain_objects,
        overlays,
        binary_frame,
        interner,
        cells.as_ref(),
        Some(alliances),
    )
    .unwrap_or(0)
}

pub(crate) fn can_fire_at(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    power_states: &PowerStates,
    rules: &RuleSet,
    id: u64,
    target: TargetKind,
    weapon_index: i32,
) -> bool {
    fire_subject(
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
        Some(target),
        weapon_index,
    )
    .is_some_and(|subject| subject.in_range())
}

pub(super) fn fire_error_at(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    power_states: &PowerStates,
    rules: &RuleSet,
    id: u64,
    target: Option<TargetKind>,
    weapon_index: i32,
    check_range: bool,
) -> FireError {
    fire_subject(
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
        target,
        weapon_index,
    )
    .map_or(FireError::Illegal, |subject| {
        subject.fire_error(check_range)
    })
}

impl Simulation {

    pub fn selected_weapon_fire_error(
        &self,
        rules: &RuleSet,
        id: u64,
        target: TargetKind,
        check_range: bool,
    ) -> FireError {
        selected_weapon_fire_error(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.fog,
            &self.house_alliances,
            &self.active_wave_links,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            &self.power_states,
            rules,
            id,
            target,
            check_range,
        )
    }
}

pub fn selected_weapon_fire_error(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    power_states: &PowerStates,
    rules: &RuleSet,
    id: u64,
    target: TargetKind,
    check_range: bool,
) -> FireError {
    let weapon = select_weapon(
        entities,
        interner,
        terrain_objects,
        alliances,
        terrain,
        overlays,
        session.binary_frame(),
        rules,
        id,
        Some(target),
    );
    fire_error_at(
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
        Some(target),
        weapon,
        check_range,
    )
}



struct WorldScan<'s, 'r> {
    sim: &'s mut Simulation,
    rules: &'r RuleSet,
    id: u64,
    ctx: ObjectAiCtx<'r>,
    scan_coord: Option<[i32; 3]>,
}

impl WorldScan<'_, '_> {
    fn entity(&self) -> &crate::sim::game_entity::GameEntity {
        self.sim
            .substrate
            .entities
            .get(self.id)
            .expect("the scanning object stays present")
    }
}

impl<'r> ScanHost for WorldScan<'_, 'r> {
    type Weapon = &'r WeaponType;

    fn frame(&self) -> i32 {
        self.sim.session.binary_frame() as i32
    }

    fn set_last_scan_frame(&mut self, frame: i32) {
        if let Some(entity) = self.sim.substrate.entities.get_mut(self.id) {
            entity.passive_scan.stamp_scan(frame as u32);
        }
    }

    fn committed_area_guard(&self) -> bool {
        self.entity().mission.current().raw() == AREA_GUARD_MISSION
    }

    fn random_ranged(&mut self, min: i32, max: i32) -> i32 {
        self.sim.scenario_rng.next_range_i32_inclusive(min, max)
    }

    fn targeting_delay(&self, area_guard: bool) -> i32 {
        let general = &self.rules.general;
        if area_guard {
            general.guard_area_targeting_delay
        } else {
            general.normal_targeting_delay
        }
    }

    fn arm_targeting_timer(&mut self, start: i32, duration: i32) {
        if let Some(entity) = self.sim.substrate.entities.get_mut(self.id) {
            entity.passive_scan.arm_timer(start as u32, duration as u32);
        }
    }

    fn target(&self) -> Option<TargetKind> {
        self.entity().attack_target.target()
    }

    fn passively_acquired(&self) -> bool {
        self.entity().passive_scan.acquired()
    }

    fn select_weapon(&mut self, target: Option<TargetKind>) -> i32 {
        select_weapon(
            &self.sim.substrate.entities,
            &self.sim.interner,
            &self.sim.terrain_objects,
            &self.sim.house_alliances,
            self.sim.resolved_terrain.as_ref(),
            self.sim.overlay_grid.as_ref(),
            self.sim.session.binary_frame(),
            self.rules,
            self.id,
            target,
        )
    }

    fn fire_error(&mut self, target: Option<TargetKind>, weapon: i32) -> FireError {

        fire_error_at(
            &self.sim.substrate.occupancy,
            &self.sim.substrate.entities,
            &self.sim.substrate.voxel_anims,
            &self.sim.interner,
            &self.sim.terrain_objects,
            &self.sim.session,
            &self.sim.fog,
            &self.sim.house_alliances,
            &self.sim.active_wave_links,
            &self.sim.houses,
            self.sim.resolved_terrain.as_ref(),
            self.sim.overlay_grid.as_ref(),
            &self.sim.power_states,
            self.rules,
            self.id,
            target,
            weapon,
            true,
        )
    }

    fn has_spawn_manager(&self) -> bool {
        self.entity().spawn_manager().is_some()
    }

    fn clear_spawn_targets(&mut self) {
        crate::sim::spawn_manager::clear_all_spawn_targets(
            self.sim,
            self.id,
            self.rules,
            &mut self.ctx.effects,
        );
    }

    fn assign_target(&mut self, target: Option<TargetKind>) {
        let _ =
            self.sim
                .assign_target_represented(self.id, target, self.rules, &mut self.ctx.effects);
    }

    fn greatest_threat(&mut self, mask: ScanMission) -> Option<TargetKind> {
        batched_greatest_threat(
            self.sim.playfield_bounds(),
            self.sim.playfield_size_height(),
            &mut self.sim.substrate,
            &self.sim.interner,
            &self.sim.type_tech_levels,
            &self.sim.terrain_objects,
            &self.sim.session,
            &mut self.sim.scenario_rng,
            &self.sim.fog,
            &self.sim.house_alliances,
            &self.sim.active_wave_links,
            &self.sim.team_script_vm,
            &self.sim.houses,
            &mut self.sim.scan_batch,
            self.sim.zone_grid.as_ref(),
            self.sim.path_grid.as_deref(),
            self.sim.resolved_terrain.as_ref(),
            self.sim.overlay_grid.as_ref(),
            &self.sim.power_states,
            ScanCall::Turn,
            self.rules,
            self.ctx.overlay_registry,
            self.id,
            mask,
            self.scan_coord,
        )
    }

    fn distributed_fire(&mut self) -> bool {
        self.sim
            .interner
            .object_type(self.entity().type_ref(), self.rules)
            .is_some_and(|obj| obj.distributed_fire)
    }

    fn distribute_fire(&mut self) {
        let assignment = self
            .sim
            .substrate
            .entities
            .get_mut(self.id)
            .and_then(|entity| entity.select_distributed_fire_target());

        if let Some(target) = assignment {
            self.assign_target(target);
        }
    }

    fn weapon(&mut self, index: i32) -> Option<&'r WeaponType> {
        weapon_at_index(
            &self.sim.substrate.entities,
            &self.sim.interner,
            self.rules,
            self.id,
            index,
        )
    }

    fn inaccurate(&self, weapon: &'r WeaponType) -> bool {
        self.rules
            .weapon_projectile(weapon)
            .is_some_and(|projectile| projectile.inaccurate)
    }

    fn is_techno(&self, target: TargetKind) -> bool {

        matches!(target, TargetKind::Entity(id) if self.sim.substrate.entities.contains(id))
    }

    fn estimated_damage(&mut self, target: TargetKind, weapon: &'r WeaponType) -> i32 {
        let TargetKind::Entity(target_id) = target else {
            return 0;
        };
        crate::sim::combat::estimated_damage_on(
            &self.sim.substrate.entities,
            &self.sim.interner,
            &self.sim.session,
            &self.sim.houses,
            self.rules,
            self.id,
            target_id,
            weapon,
        )
    }

    fn debit(&mut self, target: TargetKind, amount: i32) {
        if let TargetKind::Entity(target_id) = target
            && let Some(target) = self.sim.substrate.entities.get_mut(target_id)
        {
            target.estimated_health.debit(amount);
        }
    }
}

impl Simulation {

    pub(crate) fn greatest_threat_represented(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        id: u64,
        mask: ScanMission,
        scan_coord: Option<[i32; 3]>,
    ) -> Option<TargetKind> {
        greatest_threat_represented(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &mut self.substrate,
            &self.interner,
            &self.type_tech_levels,
            &self.terrain_objects,
            &self.session,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &self.active_wave_links,
            &self.team_script_vm,
            &self.houses,
            self.zone_grid.as_ref(),
            self.path_grid.as_deref(),
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            &self.power_states,
            rules,
            overlay_registry,
            id,
            mask,
            scan_coord,
        )
    }
}

pub(crate) fn greatest_threat_represented(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&crate::sim::pathfinding::PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    power_states: &PowerStates,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    id: u64,
    mask: ScanMission,
    scan_coord: Option<[i32; 3]>,
) -> Option<TargetKind> {
    let result = threat_scan(
        playfield_bounds,
        playfield_size_height,
        &substrate.display,
        &substrate.occupancy,
        &substrate.raw_cell_occupation,
        &substrate.entities,
        &substrate.voxel_anims,
        interner,
        type_tech_levels,
        terrain_objects,
        session,
        &*rng,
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
    Simulation::commit_threat_scan(&mut *rng, &mut *substrate, id, result)
}

fn batched_greatest_threat(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &TeamScriptVm,
    houses: &Houses,
    scan_batch_slot: &mut Option<ScanBatch>,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&crate::sim::pathfinding::PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    power_states: &PowerStates,
    call: ScanCall,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    id: u64,
    mask: ScanMission,
    scan_coord: Option<[i32; 3]>,
) -> Option<TargetKind> {
    let result = match take_batched_scan(
        &substrate.occupancy,
        &substrate.entities,
        &substrate.voxel_anims,
        interner,
        terrain_objects,
        session,
        fog,
        alliances,
        active_wave_links,
        teams,
        houses,
        scan_batch_slot,
        terrain,
        overlays,
        power_states,
        call,
        rules,
        id,
        mask,
        scan_coord,
    ) {
        Some(answer) => answer,
        None => threat_scan(
            playfield_bounds,
            playfield_size_height,
            &substrate.display,
            &substrate.occupancy,
            &substrate.raw_cell_occupation,
            &substrate.entities,
            &substrate.voxel_anims,
            interner,
            type_tech_levels,
            terrain_objects,
            session,
            &*rng,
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
        ),
    };
    Simulation::commit_threat_scan(&mut *rng, &mut *substrate, id, result)
}

pub(super) fn direct_scan_coord(
    terrain: Option<&ResolvedTerrainGrid>,
    entity: &crate::sim::game_entity::GameEntity,
) -> [i32; 3] {
    let coord = crate::sim::movement::ground_pose::object_location(entity, terrain);
    [coord.x, coord.y, coord.z]
}

pub(super) fn threat_scan(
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
    path_grid: Option<&crate::sim::pathfinding::PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    power_states: &PowerStates,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    id: u64,
    mask: ScanMission,
    scan_coord: Option<[i32; 3]>,
) -> crate::sim::combat::greatest_threat::ThreatScanOutcome {
    let _area = crate::sim::frame_profile::area(crate::sim::frame_profile::phase::TARGETING);
    crate::sim::combat::combat_targeting::greatest_threat_for_entity(
        entities,
        occupancy,
        rules,
        interner,
        id,
        Some(fog),
        terrain,
        playfield_bounds.is_some(),
        mask,
        zone_grid,
        crate::sim::combat::line_of_fire::LineOfFireInputs {
            overlay_grid: overlays,
            overlay_registry,
            alliances: Some(alliances),
            buildings: Some(crate::sim::combat::line_of_fire::CellBuildings::of(
                occupancy, entities,
            )),
        },
        Some(crate::sim::combat::greatest_threat::ScanWorld {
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
            alliances,
            active_wave_links,
            teams,
            houses,
            zone_grid,
            path_grid,
            terrain,
            overlays,
            power_states,
        }),
        scan_coord,
    )
}

impl Simulation {

    fn commit_threat_scan(
        scenario_rng: &mut SimRng,
        substrate: &mut ObjectSubstrate,
        id: u64,
        mut result: crate::sim::combat::greatest_threat::ThreatScanOutcome,
    ) -> Option<TargetKind> {

        if let Some(rng) = result.take_scenario_rng() {
            *scenario_rng = rng;
        }
        if let Some(collected) = result.take_collected() {
            if let Some(entity) = substrate.entities.get_mut(id) {
                entity.replace_distributed_fire_candidates(collected);
            } else {
                crate::sim::game_entity::stash_spare_fire_candidates(collected);
            }
        }
        if result.foot_wrapper_entered()
            && let Some(entity) = substrate.entities.get_mut(id)
        {
            entity
                .seldom
                .foot_retarget_after_stop
                .finish_scan(result.target().is_some());
        }
        result.target()
    }
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub fn direct_greatest_threat_for_test(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        scanner: u64,
        mask: ScanMission,
    ) -> Option<TargetKind> {
        direct_greatest_threat(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &mut self.substrate,
            &self.interner,
            &self.type_tech_levels,
            &self.terrain_objects,
            &self.session,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &self.active_wave_links,
            &self.team_script_vm,
            &self.houses,
            &mut self.scan_batch,
            self.zone_grid.as_ref(),
            self.path_grid.as_deref(),
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            &self.power_states,
            rules,
            overlay_registry,
            scanner,
            mask,
        )
    }
}

pub(crate) fn direct_greatest_threat(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &TeamScriptVm,
    houses: &Houses,
    scan_batch_slot: &mut Option<ScanBatch>,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&crate::sim::pathfinding::PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    power_states: &PowerStates,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    scanner: u64,
    mask: ScanMission,
) -> Option<TargetKind> {

    let coord = direct_scan_coord(terrain, substrate.entities.get(scanner)?);
    batched_greatest_threat(
        playfield_bounds,
        playfield_size_height,
        substrate,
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
        scan_batch_slot,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        power_states,
        ScanCall::Direct,
        rules,
        overlay_registry,
        scanner,
        mask,
        Some(coord),
    )
}

#[cfg(all(test, tests_sim_world_techno))]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn stock_passive_scan_drops_a_held_target_behind_a_new_wall() {
        let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &fixture.rules;
        let registry =
            OverlayTypeRegistry::from_ini(&fixture.processed_rules, Some(&fixture.fixed_art));
        let weapon = rules.weapon("M60").unwrap();
        assert_eq!(rules.object("E1").unwrap().primary(), Some("M60"));
        assert_eq!(weapon.projectile.as_deref(), Some("InvisibleLow"));
        assert!(rules.projectile("InvisibleLow").unwrap().subject_to_walls);
        assert!(
            !rules
                .warhead(weapon.warhead.as_deref().unwrap())
                .unwrap()
                .wall
        );
        let wall = registry.id_for_name("GAWALL").unwrap();
        assert!(registry.flags(wall).unwrap().wall);

        for blocked in [false, true] {
            let mut sim = crate::sim::arena_fixture::rival_arena(rules, 626);
            let scanner = sim
                .spawn_object("E1", "Americans", 12, 12, 0, rules)
                .unwrap();
            let victim = sim
                .spawn_object("E1", "Russians", 15, 12, 0, rules)
                .unwrap();

            crate::sim::arena_fixture::discover(&mut sim, victim);
            let owner = sim.substrate.entities.get(scanner).unwrap().owner();
            sim.fog.mark_visible_for_owner(owner, 15, 12);
            sim.session.set_binary_frame_for_test(100);
            sim.substrate
                .entities
                .get_mut(scanner)
                .unwrap()
                .passive_scan
                .timer_mut_for_test()
                .clear();
            let mut ctx = ObjectAiCtx {
                overlay_registry: Some(&registry),
                ..ObjectAiCtx::default()
            };
            passive_acquire_step(&mut sim, scanner, rules, &mut ctx);
            let actor = sim.substrate.entities.get(scanner).unwrap();
            assert_eq!(
                actor.attack_target.target(),
                Some(TargetKind::Entity(victim))
            );
            assert!(
                actor.passive_scan.acquired(),
                "the real passive scan installed this target"
            );

            let mut overlays = crate::sim::overlay_grid::OverlayGrid::new(32, 32);
            if blocked {
                overlays.place_overlay(13, 12, wall, 0);
            }
            *sim.overlay_grid = Some(overlays);
            let actor = sim.substrate.entities.get(scanner).unwrap();
            let subject = FireSubject {
                occupancy: &sim.substrate.occupancy,
                entities: &sim.substrate.entities,
                voxel_anims: &sim.substrate.voxel_anims,
                interner: &sim.interner,
                terrain_objects: &sim.terrain_objects,
                session: &sim.session,
                alliances: &sim.house_alliances,
                active_wave_links: &sim.active_wave_links,
                houses: &sim.houses,
                terrain: sim.resolved_terrain.as_ref(),
                overlays: sim.overlay_grid.as_ref(),
                power_states: &sim.power_states,
                rules,
                fog: Some(sim.fog.fire_view(&sim.house_alliances)),
                firer: actor,
                obj: rules.object("E1").unwrap(),
                target: Some(TargetKind::Entity(victim)),
                weapon_index: select_weapon(
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.house_alliances,
                    sim.resolved_terrain.as_ref(),
                    sim.overlay_grid.as_ref(),
                    sim.session.binary_frame(),
                    rules,
                    scanner,
                    Some(TargetKind::Entity(victim)),
                ),
            };
            assert_eq!(
                subject.in_range(),
                !blocked,
                "stock wall/no-wall geometry control"
            );
            sim.substrate
                .entities
                .get_mut(scanner)
                .unwrap()
                .passive_scan
                .timer_mut_for_test()
                .clear();
            let mut expected_scenario = sim.scenario_rng.clone();
            let jitter = expected_scenario.next_range_u32_inclusive(0, 2);
            let main = sim.main_rng.state();
            let mapgen = sim.mapgen_rng.state();
            passive_acquire_step(&mut sim, scanner, rules, &mut ctx);
            let actor = sim.substrate.entities.get(scanner).unwrap();
            assert_eq!(actor.passive_scan.last_scan_frame(), 100);
            assert_eq!(actor.passive_scan.timer().start_frame(), 100);
            assert_eq!(
                actor.passive_scan.timer().duration(),
                rules.general.normal_targeting_delay as u32 + jitter
            );
            assert_eq!(sim.scenario_rng.state(), expected_scenario.state());
            assert_eq!(sim.main_rng.state(), main);
            assert_eq!(sim.mapgen_rng.state(), mapgen);
            assert_eq!(
                actor.attack_target.target(),
                (!blocked).then_some(TargetKind::Entity(victim)),
                "a passive target behind an unbreakable wall must be dropped, blocked={blocked}",
            );
            assert_eq!(actor.passive_scan.acquired(), !blocked);
            let after_scan = sim.scenario_rng.state();
            passive_acquire_step(&mut sim, scanner, rules, &mut ctx);
            assert_eq!(
                sim.scenario_rng.state(),
                after_scan,
                "the rearmed timer gates another scan"
            );
        }
    }

    #[test]
    fn an_empty_scan_clears_the_foot_latch_without_ammo_or_a_weapon() {
        use crate::rules::ini_parser::IniFile;
        use crate::sim::house_state::HouseState;
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=TANK\n[AircraftTypes]\n0=PLANE\n\
             [InfantryTypes]\n[BuildingTypes]\n\
             [PLANE]\nStrength=150\nSpeed=14\nAmmo=1\nLandable=yes\nFighter=yes\n\
             Primary=TestGun\nLocomotor={4A582746-9839-11D1-B709-00A024DDAFD1}\n\
             [TestGun]\nDamage=10\nRange=6\nROF=60\nProjectile=TestShot\nWarhead=TestWH\n\
             [TestShot]\nROT=0\n[TestWH]\nVerses=100%\n\
             [TANK]\nStrength=1000\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
        ))
        .expect("rules");
        let mut sim = Simulation::new();

        for (index, (name, human)) in [("Americans", false), ("Russians", true)]
            .into_iter()
            .enumerate()
        {
            let id = sim.interner.intern(name);
            let house = HouseState::new(id, index as u8, None, human, 0, 10);
            sim.houses.register(house);
        }
        let plane = sim
            .spawn_object_at_height("PLANE", "Americans", 10, 10, 0, 0, &rules)
            .expect("aircraft");
        let tank = sim
            .spawn_object("TANK", "Americans", 20, 10, 0, &rules)
            .expect("unarmed tank");
        sim.spawn_object("TANK", "Russians", 15, 10, 0, &rules)
            .expect("enemy in reach");
        let entity = sim.substrate.entities.get_mut(plane).unwrap();
        entity.ammo_mut().unwrap().set_current_for_test(0);
        for (scanner, mask) in [(plane, ScanMission::AreaGuard), (tank, ScanMission::Hunt)] {
            sim.substrate
                .entities
                .get_mut(scanner)
                .unwrap()
                .seldom
                .foot_retarget_after_stop
                .mark_stopped_cannot_fire();
            let held = scan(
                &mut sim,
                scanner,
                &rules,
                mask,
                &mut ObjectAiCtx::default(),
                None,
            );
            let entity = sim.substrate.entities.get(scanner).unwrap();
            assert!(!held, "{scanner}: no class bit, no pick");
            assert_eq!(entity.attack_target.target(), None, "{scanner}");
            assert!(
                !entity.foot_retarget_after_stop(),
                "{scanner}: the Foot scan ran and cleared +0x688"
            );
        }
    }

    #[test]
    fn scan_estimates_only_real_techno_targets() {
        use crate::rules::ini_parser::IniFile;
        use crate::sim::game_entity::GameEntity;
        use crate::sim::terrain_object::TerrainObjectState;

        let rules =
            RuleSet::from_ini(&IniFile::from_str("[VehicleTypes]\n0=TEST\n[TEST]\n")).unwrap();
        let mut sim = Simulation::new();
        sim.substrate
            .entities
            .insert(GameEntity::test_default(1, "TEST", "Americans", 5, 5));
        let tree_type = sim.interner.intern("TREE01");
        sim.terrain_objects
            .objects_mut_for_test()
            .insert(2, TerrainObjectState::for_test(2, tree_type, 7, 5));
        let host = WorldScan {
            sim: &mut sim,
            rules: &rules,
            id: 1,
            ctx: ObjectAiCtx::default(),
            scan_coord: None,
        };
        assert!(host.is_techno(TargetKind::Entity(1)));
        assert!(!host.is_techno(TargetKind::Entity(2)));
        assert!(!host.is_techno(TargetKind::Entity(999)));
        assert!(!host.is_techno(TargetKind::Cell(7, 5)));
    }

    const TARGET: i64 = 0x2000_4000;
    const OTHER: i64 = 0x2000_4800;

    fn kind(pointer: i64) -> Option<TargetKind> {
        match pointer {
            0 => None,
            TARGET => Some(TargetKind::Entity(1)),
            OTHER => Some(TargetKind::Entity(2)),
            other => panic!("unexpected pointer {other:#x}"),
        }
    }

    fn pointer(target: Option<TargetKind>) -> i64 {
        match target {
            None => 0,
            Some(TargetKind::Entity(1)) => TARGET,
            Some(TargetKind::Entity(2)) => OTHER,
            other => panic!("unexpected target {other:?}"),
        }
    }

    struct Recorded<'a> {
        row: &'a Value,
        target: Option<TargetKind>,
        passive: bool,
        last_scan: i32,
        timer: (i32, i32),
        health: [i64; 2],
        events: Vec<(String, Vec<i64>)>,
    }

    impl Recorded<'_> {
        fn call(&mut self, name: &str, args: Vec<i64>) {
            self.events.push((name.to_string(), args));
            if let Some(changes) = self.row["mutations"][name].as_object() {
                for (field, value) in changes {
                    let value = value.as_i64().unwrap();
                    match field.as_str() {
                        "target" => self.target = kind(value),
                        "estimated_health" => self.health[0] = value,
                        other => panic!("unexpected mutation {other}"),
                    }
                }
            }
        }

        fn input(&self, key: &str) -> i64 {
            self.row[key].as_i64().unwrap()
        }
    }

    impl ScanHost for Recorded<'_> {
        type Weapon = ();

        fn frame(&self) -> i32 {
            173
        }
        fn set_last_scan_frame(&mut self, frame: i32) {
            self.last_scan = frame;
        }
        fn committed_area_guard(&self) -> bool {
            self.input("mission") == 11
        }
        fn random_ranged(&mut self, min: i32, max: i32) -> i32 {
            self.call("random", vec![min.into(), max.into()]);
            self.input("jitter") as i32
        }
        fn targeting_delay(&self, area_guard: bool) -> i32 {
            if area_guard { 41 } else { 23 }
        }
        fn arm_targeting_timer(&mut self, start: i32, duration: i32) {
            self.timer = (start, duration);
        }
        fn target(&self) -> Option<TargetKind> {
            self.target
        }
        fn passively_acquired(&self) -> bool {
            self.passive
        }
        fn select_weapon(&mut self, target: Option<TargetKind>) -> i32 {
            self.call("select_weapon", vec![pointer(target)]);
            1
        }
        fn fire_error(&mut self, target: Option<TargetKind>, weapon: i32) -> FireError {
            self.call("fire_error", vec![pointer(target), weapon.into(), 1]);
            match self.input("error") {
                0 => FireError::Ok,
                1 => FireError::Ammo,
                2 => FireError::Facing,
                3 => FireError::Rearm,
                4 => FireError::Rotating,
                5 => FireError::Illegal,
                6 => FireError::Cant,
                7 => FireError::Moving,
                8 => FireError::Range,
                _ => FireError::Cloaked,
            }
        }
        fn has_spawn_manager(&self) -> bool {
            self.row["spawn"] == true
        }
        fn clear_spawn_targets(&mut self) {
            self.call("spawn_abandon", vec![]);
        }
        fn assign_target(&mut self, target: Option<TargetKind>) {

            self.target = target;
            self.passive = false;
            self.call("assign_target", vec![pointer(target)]);
        }
        fn greatest_threat(&mut self, mask: ScanMission) -> Option<TargetKind> {
            self.call("greatest_threat", vec![i64::from(mask.literal_mask())]);
            kind(self.input("pick"))
        }
        fn distributed_fire(&mut self) -> bool {
            self.call("get_type", vec![]);
            self.input("distributed") != 0
        }
        fn distribute_fire(&mut self) {
            self.call("distributed_fire", vec![]);
        }
        fn weapon(&mut self, index: i32) -> Option<()> {
            self.call("get_weapon", vec![index.into()]);
            (self.row["weapon"] == true).then_some(())
        }
        fn inaccurate(&self, _weapon: ()) -> bool {
            self.input("projectile_debit_excluded") != 0
        }
        fn is_techno(&self, target: TargetKind) -> bool {
            target != TargetKind::Entity(1) || self.input("pick_flags") & 1 != 0
        }
        fn estimated_damage(&mut self, target: TargetKind, _weapon: ()) -> i32 {
            self.call("estimated_damage", vec![pointer(Some(target))]);
            self.input("damage") as i32
        }
        fn debit(&mut self, target: TargetKind, amount: i32) {
            let slot = usize::from(target == TargetKind::Entity(2));
            self.health[slot] = i64::from((self.health[slot] as i32).wrapping_sub(amount));
        }
    }

}
