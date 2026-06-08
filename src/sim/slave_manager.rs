use std::collections::BTreeMap;

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::overlay_types::{OverlayTypeRegistry, TiberiumImageError};
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::TargetKind;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::miner::CargoBale;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::authority::queue_entity_mission_deferred;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::bump_crush;
use crate::sim::movement::infantry_action::infantry_cheer;
use crate::sim::movement::infantry_action::infantry_do_action;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::timer::CdTimer;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUp;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::civilian_side_house;
use crate::sim::world::entity_object_type;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::terrain_cell_level;
use crate::sim::world::unlimbo_class_entry;
use crate::sim::world::{
    PlacementEvidence, RevealOutcome, RevealPosition, RevealRequest, SimSoundEvent, Simulation,
    UninitContext,
};

const DO_READY: i32 = 0;
const DO_SHOVEL: i32 = 38;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ManagerState {

    Ready = 0,

    Scanning = 1,

    Travelling = 2,

    Deploying = 3,

    Deployed = 4,

    Working = 5,

    PackingUp = 6,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) enum SlaveState {

    Ready = 0,

    Scanning = 1,

    Moving = 2,

    Harvesting = 3,

    Returning = 4,

    Reloading = 5,

    Dead = 6,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct SlaveNode {
    slave: Option<u64>,
    state: SlaveState,
    timer: CdTimer,
}

impl SlaveNode {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn for_test(slave: Option<u64>, state: SlaveState, timer: CdTimer) -> Self {
        Self {
            slave,
            state,
            timer,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn slave(&self) -> Option<u64> {
        self.slave
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_slave_for_test(&mut self, slave: Option<u64>) {
        self.slave = slave;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn state(&self) -> SlaveState {
        self.state
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_state_for_test(&mut self, state: SlaveState) {
        self.state = state;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn timer(&self) -> &CdTimer {
        &self.timer
    }
}

#[derive(Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct SlaveManager {

    slave_type: InternedId,

    regen_rate: i32,

    reload_rate: i32,

    nodes: Vec<SlaveNode>,

    ai_timer: CdTimer,

    state: ManagerState,

    frame: i32,
}

impl Clone for SlaveManager {
    fn clone(&self) -> Self {
        Self {
            nodes: self.nodes.clone(),
            ..*self
        }
    }

    fn clone_from(&mut self, source: &Self) {
        let mut nodes = std::mem::take(&mut self.nodes);
        nodes.clone_from(&source.nodes);
        *self = Self { nodes, ..*source };
    }
}

impl SlaveManager {

    pub(crate) fn restart_timer_after_load(&mut self, frame: i32) {
        self.ai_timer.start(frame, 0);
    }

    pub(crate) fn new(
        slave_type: InternedId,
        slaves: impl IntoIterator<Item = Option<u64>>,
        regen_rate: i32,
        reload_rate: i32,
        now: i32,
    ) -> Self {
        Self {
            slave_type,
            regen_rate,
            reload_rate,
            nodes: slaves
                .into_iter()
                .map(|slave| SlaveNode {
                    slave,
                    state: SlaveState::Ready,
                    timer: CdTimer::started(now, 0),
                })
                .collect(),
            ai_timer: CdTimer::started(now, 10),
            state: ManagerState::Ready,
            frame: 0,
        }
    }

    pub fn state(&self) -> ManagerState {
        self.state
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn frame(&self) -> i32 {
        self.frame
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn nodes(&self) -> &[SlaveNode] {
        &self.nodes
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn ai_timer(&self) -> CdTimer {
        self.ai_timer
    }

    pub(crate) fn suspend_work(&mut self) {
        let duration = self.ai_timer.duration();
        self.ai_timer = CdTimer::from_raw(-1, if duration == 0 { 1 } else { duration });
    }

    pub(crate) fn resume_work(&mut self, now: i32) {
        self.ai_timer.resume(now);
    }

    pub(crate) fn slaves(&self) -> impl Iterator<Item = u64> + '_ {
        self.nodes.iter().filter_map(|node| node.slave)
    }

    pub(crate) fn holds(&self, slave: u64) -> bool {
        self.nodes
            .iter()
            .rev()
            .any(|node| node.slave == Some(slave))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(
        &mut self,
        state: ManagerState,
        frame: i32,
        nodes: Vec<SlaveNode>,
        ai_timer: CdTimer,
    ) {
        self.state = state;
        self.frame = frame;
        self.nodes = nodes;
        self.ai_timer = ai_timer;
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct SlaveManagerStore {
    records: BTreeMap<u64, SlaveManager>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SlaveLink {
    owner: Option<u64>,
    cargo: Vec<CargoBale>,
}

impl crate::util::sparse::SparseDefault for SlaveLink {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<SlaveLink> =
            std::sync::LazyLock::new(SlaveLink::default);
        &DEFAULT
    }
}

impl SlaveLink {

    pub fn owner(&self) -> Option<u64> {
        self.owner
    }

    pub fn cargo(&self) -> &[CargoBale] {
        &self.cargo
    }

    pub(crate) fn add_bales(&mut self, bale: CargoBale, amount: u16) {
        crate::sim::miner::add_amount(&mut self.cargo, bale, amount);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(master: Option<u64>, cargo: Vec<CargoBale>) -> Self {
        Self {
            owner: master,
            cargo,
        }
    }
}

pub(crate) fn owner_cell(owner: &GameEntity) -> (i16, i16) {
    let coord = crate::sim::movement::ground_pose::position_world_coord(&owner.position);
    ((coord.x / 256) as i16, (coord.y / 256) as i16)
}

pub(crate) fn deploy_center(
    owner: &GameEntity,
    foundation: Option<(u16, u16)>,
) -> Option<(i16, i16)> {
    let cell = owner_cell(owner);
    if owner.category() != EntityCategory::Structure {
        return Some(cell);
    }
    let (width, height) = foundation?;
    Some((
        cell.0.wrapping_add((i32::from(width) - 1) as i16),
        cell.1.wrapping_add((i32::from(height) / 2) as i16),
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DeployCellSearch {
    pub(crate) seed: (i32, i32),
    pub(crate) zone_cell: (i16, i16),
    pub(crate) zone_movement_zone: crate::rules::locomotor_type::MovementZone,
    pub(crate) zone_check_bridge: bool,
    pub(crate) speed_type: crate::rules::locomotor_type::SpeedType,
    pub(crate) movement_zone: crate::rules::locomotor_type::MovementZone,
    pub(crate) bridge_aware: bool,
    pub(crate) footprint: (i32, i32),
    pub(crate) reject_any_overlay: bool,
    pub(crate) check_height: bool,
    pub(crate) allow_bridge_cells: bool,
    pub(crate) target: (i32, i32),
    pub(crate) check_occupancy: bool,
}

impl DeployCellSearch {
    pub(crate) fn new(owner_cell: (i16, i16), seed: (u16, u16), foundation: (u16, u16)) -> Self {
        use crate::rules::locomotor_type::{MovementZone, SpeedType};
        let seed = (i32::from(seed.0), i32::from(seed.1));
        Self {
            seed,
            zone_cell: owner_cell,
            zone_movement_zone: MovementZone::Normal,
            zone_check_bridge: false,
            speed_type: SpeedType::Track,
            movement_zone: MovementZone::Normal,
            bridge_aware: false,
            footprint: (i32::from(foundation.0), i32::from(foundation.1)),
            reject_any_overlay: true,
            check_height: false,
            allow_bridge_cells: false,
            target: seed,
            check_occupancy: true,
        }
    }
}

fn cell_distance(dx: i16, dy: i16) -> i32 {
    let length = crate::util::native_x87::sqrt_approx_length([dx, dy].map(i32::from));
    i32::from(length as i16)
}

impl Simulation {
    fn now_frame(session: &ScenarioSession) -> i32 {
        session.binary_frame() as i32
    }

    pub(crate) fn create_slave_manager(
        &mut self,
        master: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some((slave_type, count, regen, reload, owner, cell, facing, z)) =
            self.substrate.entities.get(master).and_then(|parent| {
                let object = entity_object_type(&self.interner, parent, rules)?;
                let slave_type = object.enslaves.as_deref()?;

                let slave_object = rules.object_in_category(
                    crate::rules::object_type::ObjectCategory::Infantry,
                    slave_type,
                )?;
                Some((
                    slave_object,
                    object.slaves_number.max(0),
                    object.slave_regen_rate,
                    object.slave_reload_rate,
                    parent.owner(),
                    (parent.position.rx(), parent.position.ry()),
                    parent.body_facing_byte(self.session.binary_frame()),
                    parent.position.z(),
                ))
            })
        else {
            return;
        };
        let mut slaves = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let slave = self.construct_resolved_object_limbo_at_height(
                slave_type,
                owner,
                cell.0,
                cell.1,
                facing,
                z,
                rules,
                frame_effects,
            );
            if let Some(entity) = slave.and_then(|slave| self.substrate.entities.get_mut(slave)) {
                entity.seldom.slave.owner = Some(master);
            }
            slaves.push(slave);
        }
        let slave_type = self.interner.intern(&slave_type.id);
        let now = Self::now_frame(&self.session);
        self.substrate.install_slave_manager_record(
            master,
            SlaveManager::new(slave_type, slaves, regen, reload, now),
        );
    }

    pub(crate) fn slave_manager_ai(
        &mut self,
        master: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), TiberiumImageError> {
        let now = Self::now_frame(&self.session);

        if !self
            .substrate
            .slave_manager(master)
            .is_some_and(|manager| manager.ai_timer.expired(now))
        {
            return Ok(());
        }
        self.substrate
            .update_slave_manager(master, |manager| manager.ai_timer.start(now, 10));
        self.slave_ai_update(master, rules, registry, frame_effects)?;
        self.slave_manager_step(master, rules, registry, frame_effects)?;
        Ok(())
    }

    pub(crate) fn slave_ai_update(
        &mut self,
        master: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), TiberiumImageError> {
        let count = self
            .substrate
            .slave_manager(master)
            .map_or(0, |m| m.nodes.len());
        for index in 0..count {
            let Some(manager) = self.substrate.slave_manager(master) else {
                return Ok(());
            };
            let Some(mut node) = manager.nodes.get(index).copied() else {
                return Ok(());
            };
            let regen_rate = manager.regen_rate;

            if node.slave.is_none() && node.state != SlaveState::Dead {
                node.state = SlaveState::Dead;
                node.timer.start(Self::now_frame(&self.session), regen_rate);
            }
            let result = self.slave_node_step(master, &mut node, rules, registry, frame_effects);
            self.substrate.update_slave_manager(master, |manager| {
                if let Some(slot) = manager.nodes.get_mut(index) {
                    *slot = node;
                }
            });

            result?;
        }
        Ok(())
    }

    fn slave_node_step(
        &mut self,
        master: u64,
        node: &mut SlaveNode,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), TiberiumImageError> {
        let now = Self::now_frame(&self.session);
        match node.state {
            SlaveState::Ready => {}
            SlaveState::Scanning => {
                let Some(slave) = node.slave else {
                    return Ok(());
                };

                let range = crate::sim::miner::ore_scan::scan_cells(
                    crate::sim::miner::ore_scan::harvester_value(
                        self.substrate
                            .entities
                            .get(slave)
                            .and_then(|entity| entity_object_type(&self.interner, entity, rules)),
                        crate::sim::miner::ore_scan::HarvesterKey::ShortScan,
                        rules.general.slave_miner_slave_scan,
                    ),
                );
                match crate::sim::miner::ore_scan::scan_for_tiberium(
                    self, rules, registry, slave, range,
                )? {
                    Some(cell) => {
                        self.send_slave(slave, cell, rules, frame_effects);
                        node.state = SlaveState::Moving;
                    }
                    None => {
                        if let Some(entity) = self.substrate.entities.get_mut(slave) {
                            entity.set_archive_target(None);
                        }
                        if let Some(drop) =
                            slave_drop_cell(&self.substrate.entities, &self.interner, master, rules)
                        {
                            self.send_slave(slave, drop, rules, frame_effects);
                        }
                        node.state = SlaveState::Returning;
                    }
                }
            }
            SlaveState::Moving => {
                let Some(slave) = node.slave else {
                    return Ok(());
                };
                let Some(entity) = self.substrate.entities.get(slave) else {
                    return Ok(());
                };
                let cell = (entity.position.rx(), entity.position.ry());
                let driving = entity.navigation.nav_com().is_some();

                if crate::sim::miner::ore_scan::cell_is_tiberium_land(
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    registry,
                    cell,
                ) {
                    self.substrate.slave_start_harvest(slave);
                    node.state = SlaveState::Harvesting;
                } else if !driving {
                    node.state = SlaveState::Scanning;
                }
            }
            SlaveState::Harvesting => {
                let Some(slave) = node.slave else {
                    return Ok(());
                };
                let Some(entity) = self.substrate.entities.get(slave) else {
                    return Ok(());
                };
                let cell = (entity.position.rx(), entity.position.ry());

                let harvesting = entity.mission.effective().known() == Some(MissionType::Harvest);
                if slave_is_full(&self.substrate.entities, &self.interner, slave, rules) {

                    if let Some(entity) = self.substrate.entities.get_mut(slave) {
                        entity.set_archive_target(Some(TargetKind::Cell(cell.0, cell.1)));
                    }
                    if let Some(drop) =
                        slave_drop_cell(&self.substrate.entities, &self.interner, master, rules)
                    {
                        self.send_slave(slave, drop, rules, frame_effects);
                    }
                    node.state = SlaveState::Returning;
                } else if !crate::sim::miner::ore_scan::cell_is_tiberium_land(
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    registry,
                    cell,
                ) {

                    self.substrate
                        .queue_slave_mission(slave, MissionType::Guard);
                    node.state = SlaveState::Scanning;
                } else if !harvesting {

                    node.state = SlaveState::Scanning;
                }
            }
            SlaveState::Returning => {
                let Some(slave) = node.slave else {
                    return Ok(());
                };
                self.slave_returning_step(master, slave, node, rules, frame_effects);
                self.apply_call_follow_ups(rules, frame_effects);
            }
            SlaveState::Reloading => {
                if !node.timer.expired(now) {
                    return Ok(());
                }

                if let Some(slave) = node.slave {
                    let strength = self
                        .substrate
                        .entities
                        .get(slave)
                        .and_then(|e| self.object_type(e.type_ref(), rules))
                        .map(|object| object.strength);
                    if let (Some(strength), Some(entity)) =
                        (strength, self.substrate.entities.get_mut(slave))
                    {
                        entity.health.set(strength);
                        entity.estimated_health.reset(strength);
                    }
                }
                node.state = SlaveState::Ready;
            }
            SlaveState::Dead => {
                if node.timer.expired(now) {
                    self.regrow_slave(master, node, rules, frame_effects);
                    self.apply_call_follow_ups(rules, frame_effects);
                }
            }
        }
        Ok(())
    }

    fn slave_returning_step(
        &mut self,
        master: u64,
        slave: u64,
        node: &mut SlaveNode,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(drop) = slave_drop_cell(&self.substrate.entities, &self.interner, master, rules)
        else {
            return;
        };
        let Some(entity) = self.substrate.entities.get(slave) else {
            return;
        };
        let cell = (entity.position.rx(), entity.position.ry());
        let nav_com = entity.navigation.nav_com();

        let drifted = nav_com.is_some_and(|target| {
            let Ok(coord) = crate::sim::movement::nav_target_coordinate(
                target,
                Some(slave),
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                Some((rules, &self.interner)),
            ) else {
                return false;
            };

            let to_cell = crate::util::lepton::lepton_to_cell_packed;
            let dx = to_cell(coord.x).wrapping_sub(drop.0 as i16);
            let dy = to_cell(coord.y).wrapping_sub(drop.1 as i16);
            cell_distance(dx, dy) > rules.general.approach_target_reset_multiplier
        });
        if cell == drop && nav_com.is_none() {

            slave_deposit(
                &mut self.substrate,
                &self.interner,
                &mut self.terrain_objects,
                &self.session,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.houses,
                self.resolved_terrain.as_ref(),
                self.smudge_grid.as_ref(),
                &mut self.alpha_shapes,
                slave,
                master,
                rules,
            );

            limbo_slave(&mut self.substrate.call_follow_ups, slave);
            let reload = self
                .substrate
                .slave_manager(master)
                .map_or(0, |m| m.reload_rate);
            node.state = SlaveState::Reloading;
            node.timer.start(Self::now_frame(&self.session), reload);
        } else if nav_com.is_none() || drifted {
            self.send_slave(slave, drop, rules, frame_effects);
        }
    }

    pub(crate) fn slave_manager_step(
        &mut self,
        master: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), TiberiumImageError> {
        let now = Self::now_frame(&self.session);
        let Some(owner) = self.substrate.entities.get(master) else {
            return Ok(());
        };
        let building = owner.category() == EntityCategory::Structure;
        let unit = owner.category() == EntityCategory::Unit;
        let driving = owner.navigation.nav_com().is_some();
        let deploy_pending = owner.seldom.mcv_deploy_pending.is_pending();
        let guarding = owner.mission.current().known() == Some(MissionType::Guard);
        let constructing_or_selling = owner.constructing_or_selling();
        let built = !owner.in_construction_bstate();
        let Some(state) = self
            .substrate
            .slave_manager(master)
            .map(SlaveManager::state)
        else {
            return Ok(());
        };
        match state {
            ManagerState::Ready => {

                if building && !constructing_or_selling {
                    self.substrate
                        .set_manager_state(master, ManagerState::Working, i32::MAX);
                }
            }
            ManagerState::Scanning => {

                if unit && driving {
                    self.substrate
                        .set_manager_state(master, ManagerState::Travelling, i32::MAX);
                    return Ok(());
                }

                let range = crate::sim::miner::ore_scan::scan_cells(
                    crate::sim::miner::ore_scan::harvester_value(
                        self.substrate
                            .entities
                            .get(master)
                            .and_then(|entity| entity_object_type(&self.interner, entity, rules)),
                        crate::sim::miner::ore_scan::HarvesterKey::LongScan,
                        rules.general.slave_miner_long_scan,
                    ),
                );
                let target = crate::sim::miner::ore_scan::scan_for_tiberium(
                    self, rules, registry, master, range,
                )?
                .and_then(|field| {
                    find_deploy_cell(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        &self.substrate.occupancy,
                        &self.substrate.raw_cell_occupation,
                        &self.substrate.entities,
                        &self.interner,
                        &self.terrain_objects,
                        self.zone_grid.as_ref(),
                        self.path_grid.as_deref(),
                        self.resolved_terrain.as_ref(),
                        self.overlay_grid.as_ref(),
                        self.session.binary_frame(),
                        master,
                        field,
                        rules,
                    )
                });
                match target {
                    None => self
                        .substrate
                        .set_manager_state(master, ManagerState::Ready, now),
                    Some(cell) => {
                        self.send_slave_master(master, cell, rules, frame_effects);
                        self.substrate.set_manager_state(
                            master,
                            ManagerState::Travelling,
                            i32::MAX,
                        );
                    }
                }
            }
            ManagerState::Travelling => {

                if !unit {
                    self.substrate
                        .set_manager_state(master, ManagerState::Ready, now);
                } else if !driving
                    && !self.slave_master_deploys(master, rules, registry, frame_effects)
                {
                    self.substrate
                        .set_manager_state(master, ManagerState::Deploying, i32::MAX);
                    if self.substrate.slave_manager(master).is_some() {
                        self.substrate.update_slave_manager(master, |manager| {
                            manager.ai_timer.start(now, 30)
                        });
                    }
                }
            }
            ManagerState::Deploying => {

                if !unit {
                    self.substrate
                        .set_manager_state(master, ManagerState::Ready, now);
                } else if !self.slave_master_deploys(master, rules, registry, frame_effects) {
                    self.substrate
                        .set_manager_state(master, ManagerState::Scanning, i32::MAX);
                }
            }
            ManagerState::Deployed => {

                if building && built {
                    self.substrate
                        .set_manager_state(master, ManagerState::Working, i32::MAX);
                } else if unit && !deploy_pending && guarding {

                    self.substrate
                        .set_manager_state(master, ManagerState::Travelling, i32::MAX);
                }
            }
            ManagerState::Working => {
                if unit {

                    self.substrate
                        .set_manager_state(master, ManagerState::Ready, now);
                    return Ok(());
                }

                let short = crate::sim::miner::ore_scan::scan_cells(
                    crate::sim::miner::ore_scan::harvester_value(
                        self.substrate
                            .entities
                            .get(master)
                            .and_then(|entity| entity_object_type(&self.interner, entity, rules)),
                        crate::sim::miner::ore_scan::HarvesterKey::ShortScan,
                        rules.general.slave_miner_short_scan,
                    ),
                );
                if crate::sim::miner::ore_scan::scan_for_tiberium(
                    self, rules, registry, master, short,
                )?
                .is_none()
                    && self.refinery_should_relocate(master, rules, registry)?
                {
                    relocate_refinery(
                        &mut self.substrate,
                        &self.interner,
                        &self.houses,
                        self.resolved_terrain.as_ref(),
                        self.session.binary_frame(),
                        master,
                        rules,
                    );
                    return Ok(());
                }
                self.deploy_slaves(master, rules, registry, frame_effects);
            }
            ManagerState::PackingUp => {

                if unit {
                    reset_live_slaves(&mut self.substrate, master);
                    self.apply_call_follow_ups(rules, frame_effects);
                    self.substrate
                        .set_manager_state(master, ManagerState::Scanning, i32::MAX);
                }
            }
        }
        Ok(())
    }

    fn slave_master_deploys(
        &mut self,
        master: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        self.substrate
            .set_manager_state(master, ManagerState::Deployed, i32::MAX);
        self.deploy_mcv(master, rules, registry, frame_effects)
    }

    fn refinery_should_relocate(
        &mut self,
        master: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) -> Result<bool, TiberiumImageError> {

        let long =
            crate::sim::miner::ore_scan::scan_cells(crate::sim::miner::ore_scan::harvester_value(
                self.substrate
                    .entities
                    .get(master)
                    .and_then(|entity| entity_object_type(&self.interner, entity, rules)),
                crate::sim::miner::ore_scan::HarvesterKey::LongScan,
                rules.general.slave_miner_long_scan,
            ));
        let field =
            crate::sim::miner::ore_scan::scan_for_tiberium(self, rules, registry, master, long)?
                .unwrap_or((0, 0));
        let spot = find_deploy_cell(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            self.zone_grid.as_ref(),
            self.path_grid.as_deref(),
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            self.session.binary_frame(),
            master,
            field,
            rules,
        )
        .unwrap_or((0, 0));
        let Some(owner) = self.substrate.entities.get(master) else {
            return Ok(false);
        };
        let own = owner_cell(owner);
        let (fx, fy) = (field.0 as i16, field.1 as i16);

        let to_spot = cell_distance(
            (spot.0 as i16).wrapping_sub(fx),
            (spot.1 as i16).wrapping_sub(fy),
        );
        let to_own = cell_distance(own.0.wrapping_sub(fx), own.1.wrapping_sub(fy));

        let correction =
            crate::sim::miner::ore_scan::scan_cells(crate::sim::miner::ore_scan::harvester_value(
                self.substrate
                    .entities
                    .get(master)
                    .and_then(|entity| entity_object_type(&self.interner, entity, rules)),
                crate::sim::miner::ore_scan::HarvesterKey::ScanCorrection,
                rules.general.slave_miner_scan_correction,
            ));
        Ok(correction.wrapping_add(to_spot) < to_own)
    }
}

fn relocate_refinery(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    master: u64,
    rules: &RuleSet,
) {
    let Some(owner) = substrate.entities.get_mut(master) else {
        return;
    };
    owner.seldom.suppress_deploy_voice.suppress();
    let (x, y) = owner_cell(owner);
    owner.set_archive_target(Some(crate::sim::combat::TargetKind::Cell(
        x as u16, y as u16,
    )));

    let _ = mission_queue_exact(
        &substrate.occupancy,
        &mut substrate.entities,
        interner,
        houses,
        terrain,
        binary_frame,
        master,
        MissionId::from_known(MissionType::Selling),
        0,
        binary_frame,
        &crate::sim::mission::authority::LiveReadyInputProvider { rules },
    );
    substrate.set_manager_state(master, ManagerState::PackingUp, i32::MAX);
}

impl Simulation {

    fn send_slave_master(
        &mut self,
        master: u64,
        cell: (u16, u16),
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if !self.set_unit_destination(
            master,
            crate::sim::components::NavTargetRef::cell(cell.0, cell.1),
            rules,
            true,
            frame_effects,
        ) {
            log::debug!("slave master {master} has no Unit setter for {cell:?}");
        }
        self.substrate
            .queue_slave_mission(master, MissionType::Move);
    }
}

pub(crate) fn reset_live_slaves(substrate: &mut ObjectSubstrate, master: u64) {
    let slaves: Vec<u64> = substrate
        .slave_manager(master)
        .map_or_else(Vec::new, |manager| {
            manager
                .nodes
                .iter()
                .rev()
                .filter(|node| node.state != SlaveState::Dead)
                .filter_map(|node| node.slave)
                .collect()
        });
    for slave in slaves {
        substrate
            .call_follow_ups
            .push(CallFollowUp::GuardOrders { id: slave });
    }
}

impl Simulation {

    pub(crate) fn should_recall_slaves(
        &mut self,
        master: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) -> Result<bool, TiberiumImageError> {
        let Some(manager) = self.substrate.slave_manager(master) else {
            return Ok(false);
        };
        if manager.state != ManagerState::Ready {
            return Ok(false);
        }
        let stamp = manager.frame;
        let Some(owner) = self.substrate.entities.get(master) else {
            return Ok(false);
        };
        let cell = (owner.position.rx(), owner.position.ry());
        if !self
            .houses
            .get(&owner.owner())
            .is_some_and(|house| house.is_human())
        {
            return Ok(true);
        }
        if crate::sim::miner::ore_scan::cell_is_tiberium_land(
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            registry,
            cell,
        ) {
            return Ok(true);
        }

        let object = self
            .substrate
            .entities
            .get(master)
            .and_then(|entity| entity_object_type(&self.interner, entity, rules));
        let delay = crate::sim::miner::ore_scan::harvester_value(
            object,
            crate::sim::miner::ore_scan::HarvesterKey::KickDelay,
            rules.general.slave_miner_kick_frame_delay,
        );
        if !(rules.ares() && delay < 0)
            && delay.wrapping_add(stamp) < Self::now_frame(&self.session)
        {
            let range = crate::sim::miner::ore_scan::scan_cells(
                crate::sim::miner::ore_scan::harvester_value(
                    object,
                    crate::sim::miner::ore_scan::HarvesterKey::ShortScan,
                    rules.general.slave_miner_short_scan,
                ),
            );
            return Ok(crate::sim::miner::ore_scan::scan_for_tiberium(
                self, rules, registry, master, range,
            )?
            .is_some());
        }
        Ok(false)
    }
}

pub(crate) fn begin_slave_hunt(substrate: &mut ObjectSubstrate, master: u64) {
    if !substrate
        .slave_manager(master)
        .is_some_and(|manager| manager.state == ManagerState::Ready)
    {
        return;
    }
    substrate.set_manager_state(master, ManagerState::Scanning, i32::MAX);

    substrate
        .call_follow_ups
        .push(CallFollowUp::ResetSlaves { master });
}

pub(crate) fn reset_slave_manager(
    substrate: &mut ObjectSubstrate,
    session: &ScenarioSession,
    master: u64,
) {
    if substrate.slave_manager(master).is_none() {
        return;
    }
    let now = Simulation::now_frame(session);
    substrate.set_manager_state(master, ManagerState::Ready, now);
    substrate
        .call_follow_ups
        .push(CallFollowUp::ResetSlaves { master });
}

impl Simulation {

    pub(crate) fn handle_returned_slaves(
        &mut self,
        master: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let now = Self::now_frame(&self.session);
        let Some(owner) = self.substrate.entities.get(master) else {
            return;
        };
        let building = owner.category() == EntityCategory::Structure;
        let destination = if building {
            owner
                .archive_target()
                .map(crate::sim::components::NavTargetRef::from)
        } else if owner.category() == EntityCategory::Unit {
            owner.navigation.nav_com()
        } else {
            None
        };
        let field = destination
            .and_then(|target| {
                crate::sim::movement::nav_target_coordinate(
                    target,
                    Some(master),
                    &self.substrate.entities,
                    &self.substrate.voxel_anims,
                    &self.terrain_objects,
                    self.resolved_terrain.as_ref(),
                    Some((rules, &self.interner)),
                )
                .ok()
            })
            .map(|coord| {

                let cell = |leptons| crate::util::lepton::lepton_to_cell_packed(leptons) as u16;
                (cell(coord.x), cell(coord.y))
            });
        let Some(field) = field else {
            self.substrate
                .queue_slave_mission(master, MissionType::Guard);
            self.substrate
                .set_manager_state(master, ManagerState::Ready, now);
            return;
        };
        match find_deploy_cell(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            self.zone_grid.as_ref(),
            self.path_grid.as_deref(),
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            self.session.binary_frame(),
            master,
            field,
            rules,
        ) {
            None if building => {}
            None => {
                self.substrate
                    .set_manager_state(master, ManagerState::Ready, now);
                self.substrate
                    .queue_slave_mission(master, MissionType::Guard);
            }
            Some(cell) => {
                if building {
                    if let Some(owner) = self.substrate.entities.get_mut(master) {
                        owner.set_archive_target(Some(TargetKind::Cell(cell.0, cell.1)));
                    }
                    self.substrate
                        .set_manager_state(master, ManagerState::PackingUp, i32::MAX);
                } else {
                    self.send_slave_master(master, cell, rules, frame_effects);
                    self.substrate
                        .set_manager_state(master, ManagerState::Travelling, i32::MAX);
                }
                reset_live_slaves(&mut self.substrate, master);
                self.apply_call_follow_ups(rules, frame_effects);
            }
        }
    }
}

fn find_deploy_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    master: u64,
    seed: (u16, u16),
    rules: &RuleSet,
) -> Option<(u16, u16)> {
    use crate::sim::find_nearby_cell::{
        NearbyArgs, NearbyFootprint, NearbySearchOptions, PassabilityArgs,
    };
    let owner = entities.get(master)?;
    let object = interner.object_type(owner.type_ref(), rules)?;
    let foundation = if owner.category() == EntityCategory::Structure {
        object.foundation.dimensions()
    } else if let Some(into) = object.deploys_into.as_deref().and_then(|n| rules.object(n)) {
        into.foundation.dimensions()
    } else {
        (1, 1)
    };
    let search = DeployCellSearch::new(owner_cell(owner), seed, foundation);
    let terrain = resolved_terrain?;
    let zone = zone_grid.and_then(|zones| {
        zones.get_zone_id_native(
            terrain,
            (search.zone_cell.0 as u16, search.zone_cell.1 as u16),
            search.zone_movement_zone,
            search.zone_check_bridge,
        )
    })?;
    let found = nearby_passable_cell(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        terrain_objects,
        zone_grid,
        path_grid,
        resolved_terrain,
        overlays,
        binary_frame,
        search.seed,
        NearbyArgs {
            passability: PassabilityArgs {
                speed_type: search.speed_type,

                required_zone_id: Some(zone),
                movement_zone: search.movement_zone,
                bridge_aware_zone: search.bridge_aware,
            },
            footprint: NearbyFootprint::new(search.footprint.0, search.footprint.1),
            allow_bridge_cells: search.allow_bridge_cells,
            check_height: search.check_height,
            require_burrowable: false,
            check_occupancy: search.check_occupancy,
            target_cell: Some(search.target),
            options: NearbySearchOptions {
                reject_any_overlay: search.reject_any_overlay,
            },
        },
    )?;
    Some((
        found.0 + u16::from(foundation.0 > 2),
        found.1 + u16::from(foundation.1 > 2),
    ))
}

impl Simulation {

    pub(crate) fn slave_master_mission_kick(
        &mut self,
        id: u64,
        mission: MissionType,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
    ) -> Result<Option<i32>, TiberiumImageError> {
        let Some(entity) = self.substrate.entities.get(id) else {
            return Ok(None);
        };

        if entity.slave_manager().is_none() {
            return Ok(None);
        }
        let started = entity.mission.mission_start_frame() as i32;

        let delay = crate::sim::miner::ore_scan::harvester_value(
            self.substrate
                .entities
                .get(id)
                .and_then(|entity| entity_object_type(&self.interner, entity, rules)),
            crate::sim::miner::ore_scan::HarvesterKey::KickDelay,
            rules.general.slave_miner_kick_frame_delay,
        );
        if rules.ares() && delay < 0
            || delay.wrapping_add(started) >= Self::now_frame(&self.session)
        {
            return Ok(None);
        }
        if !self.should_recall_slaves(id, rules, registry)? {
            return Ok(None);
        }
        begin_slave_hunt(&mut self.substrate, id);

        Ok(Some(Self::mission_rate_epilogue_for(
            &mut self.scenario_rng,
            &self.substrate,
            rules,
            id,
            mission,
        )))
    }
}

pub(crate) fn slave_drop_cell(
    entities: &EntityStore,
    interner: &StringInterner,
    master: u64,
    rules: &RuleSet,
) -> Option<(u16, u16)> {
    let owner = entities.get(master)?;
    let foundation = interner
        .object_type(owner.type_ref(), rules)
        .map(|object| object.foundation.dimensions());
    let (x, y) = deploy_center(owner, foundation)?;
    Some((x as u16, y as u16))
}

impl Simulation {

    fn send_slave(
        &mut self,
        slave: u64,
        cell: (u16, u16),
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if let Err(cause) = self.assign_destination_represented(
            slave,
            Some(crate::sim::components::NavTargetRef::cell(cell.0, cell.1)),
            rules,
            frame_effects,
        ) {
            log::debug!("slave {slave} could not be sent to {cell:?}: {cause}");
        }
        self.substrate.queue_slave_mission(slave, MissionType::Move);
    }
}

pub(crate) fn slave_is_full(
    entities: &EntityStore,
    interner: &StringInterner,
    slave: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(slave) else {
        return false;
    };
    let storage = interner
        .object_type(entity.type_ref(), rules)
        .map_or(0, |object| object.storage);
    storage > 0 && entity.seldom.slave.cargo.len() as i64 == i64::from(storage)
}

impl Simulation {

    pub(crate) fn deploy_slaves(
        &mut self,
        master: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let count = self
            .substrate
            .slave_manager(master)
            .map_or(0, |m| m.nodes.len());
        for index in (0..count).rev() {
            let Some(node) = self
                .substrate
                .slave_manager(master)
                .and_then(|manager| manager.nodes.get(index).copied())
            else {
                return;
            };
            if node.state != SlaveState::Ready {
                continue;
            }
            let Some(slave) = node.slave else { continue };
            let Some(drop) =
                slave_drop_cell(&self.substrate.entities, &self.interner, master, rules)
            else {
                continue;
            };

            if drop == (0, 0) {
                continue;
            }

            let coords = crate::sim::movement::target_cell_coord(
                drop.0,
                drop.1,
                self.resolved_terrain
                    .as_ref()
                    .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
                    .as_ref(),
            );
            let Some((spot, _)) = bump_crush::pick_infantry_sublocation(
                self.resolved_terrain.as_ref(),
                &self.substrate.raw_cell_occupation,
                &self.substrate.occupancy,
                &self.substrate.entities,
                rules,
                &self.interner,
                &mut self.scenario_rng,
                coords,
            ) else {
                continue;
            };
            let (sub_x, sub_y) = crate::util::lepton::subcell_lepton_offset(Some(spot));
            if !self.unlimbo_slave(slave, drop, (sub_x, sub_y), rules, frame_effects) {
                continue;
            }
            if let Some(source) = slave_owner_centre(&self.substrate.entities, master)
                && let Err(cause) = self.infantry_scatter_from(
                    slave,
                    source,
                    crate::sim::movement::ScatterFlags::new(true, true),
                    rules,
                    registry,
                    frame_effects,
                )
            {
                log::debug!("slave {slave} did not scatter: {cause}");
            }
            self.substrate.update_slave_manager(master, |manager| {
                if let Some(slot) = manager.nodes.get_mut(index) {
                    slot.state = SlaveState::Scanning;
                }
            });
        }
    }
}

fn slave_owner_centre(entities: &EntityStore, master: u64) -> Option<(i32, i32)> {
    let owner = entities.get(master)?;
    let [x, y] = crate::sim::movement::ground_pose::object_center_xy(owner);
    Some((x, y))
}

impl Simulation {

    fn unlimbo_slave(
        &mut self,
        slave: u64,
        cell: (u16, u16),
        request: (
            crate::util::fixed_math::SimFixed,
            crate::util::fixed_math::SimFixed,
        ),
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let z = terrain_cell_level(self.resolved_terrain.as_ref(), cell.0, cell.1).unwrap_or(0);

        let Some((position, placement)) = unlimbo_class_entry(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &mut self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &self.team_script_vm,
            &self.houses,
            self.path_grid.as_deref(),
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            slave,
            RevealPosition::new(cell.0, cell.1, z, None, request.0, request.1),
            PlacementEvidence::EvaluateMark,
            rules,
        ) else {
            return false;
        };
        let outcome = self.try_reveal_entity_with_context(
            slave,
            RevealRequest {
                position,
                placement,
                logic_eligible: true,
            },
            UninitContext::new(rules)
                .with_effects(frame_effects)
                .with_unlimbo_facing(Some(0)),
        );
        matches!(outcome, RevealOutcome::Revealed { .. })
    }
}

fn limbo_slave(call_follow_ups: &mut CallFollowUps, slave: u64) {
    call_follow_ups.push(CallFollowUp::Limbo { id: slave });
}

impl Simulation {

    fn regrow_slave(
        &mut self,
        master: u64,
        node: &mut SlaveNode,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(slave_type) = self
            .substrate
            .slave_manager(master)
            .map(|manager| manager.slave_type)
        else {
            return;
        };
        let Some((owner, cell, z)) = self.substrate.entities.get(master).map(|master| {
            (
                master.owner(),
                (master.position.rx(), master.position.ry()),
                master.position.z(),
            )
        }) else {
            return;
        };
        let slave = self.construct_object_limbo_at_height(
            slave_type,
            owner,
            cell.0,
            cell.1,
            0,
            z,
            rules,
            frame_effects,
        );
        node.slave = slave;
        let Some(slave) = slave else {
            return;
        };

        limbo_slave(&mut self.substrate.call_follow_ups, slave);
        if let Some(entity) = self.substrate.entities.get_mut(slave) {
            entity.seldom.slave.owner = Some(master);
        }
        node.state = SlaveState::Ready;
        node.timer.start(Self::now_frame(&self.session), 0);
    }

    pub(crate) fn infantry_mission_harvest(
        &mut self,
        slave: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(i32, bool), TiberiumImageError> {
        let Some(entity) = self.substrate.entities.get(slave) else {
            return Ok((1, false));
        };
        let Some(object) = self.object_type(entity.type_ref(), rules) else {
            return Ok((1, false));
        };
        let storage = object.storage;
        let harvest_rate = object.harvest_rate;
        let cell = (entity.position.rx(), entity.position.ry());
        let doing = entity.mission_leaf.as_infantry().map(|leaf| leaf.doing());
        if storage != 0
            && crate::sim::miner::ore_scan::cell_is_tiberium_land(
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                registry,
                cell,
            )
            && !slave_is_full(&self.substrate.entities, &self.interner, slave, rules)
        {
            if doing != Some(DO_SHOVEL) {
                slave_do_action(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &mut self.scenario_rng,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &self.team_script_vm,
                    &self.houses,
                    self.zone_grid.as_ref(),
                    &self.path_grid,
                    &self.resolved_terrain,
                    &self.shared_cell_dummy,
                    self.overlay_grid.as_ref(),
                    &self.ares_firestorm,
                    &self.trigger_runtime,
                    slave,
                    DO_SHOVEL,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
            }

            if let Some(bale) = crate::sim::miner::extract_bale(
                &self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &self.substrate,
                &mut self.resolved_terrain,
                &mut self.overlay_grid,
                &mut self.dirty_cells,
                rules,
                registry,
                cell,
            )? && let Some(entity) = self.substrate.entities.get_mut(slave)
            {
                entity.seldom.slave.add_bales(bale, 1);
            }
            return Ok((harvest_rate, false));
        }
        slave_do_action(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &self.team_script_vm,
            &self.houses,
            self.zone_grid.as_ref(),
            &self.path_grid,
            &self.resolved_terrain,
            &self.shared_cell_dummy,
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            &self.trigger_runtime,
            slave,
            DO_READY,
            rules,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        Ok((1, true))
    }
}

fn slave_do_action(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    slave: u64,
    action: i32,
    rules: &RuleSet,
) {

    if let Err(cause) = infantry_do_action(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        session,
        debug_tools,
        rng,
        fog,
        alliances,
        lifecycle_test_events,
        sounds,
        teams,
        houses,
        zone_grid,
        path_grid_slot,
        resolved_terrain,
        shared_cell_dummy,
        overlays,
        ares_firestorm,
        triggers,
        slave,
        action,
        false,
        rules,
    ) {
        log::debug!("slave {slave} Do_Action({action}): {cause}");
    }
}

pub(crate) fn slave_deposit(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    session: &ScenarioSession,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    smudge_grid: Option<&SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    slave: u64,
    master: u64,
    rules: &RuleSet,
) {
    let Some(mut cargo) = substrate
        .entities
        .get_mut(slave)
        .map(|entity| std::mem::take(&mut entity.seldom.slave.cargo))
    else {
        return;
    };
    let mut paid = false;
    while let Some((slot, bales)) = crate::sim::miner::drain_first_slot(&mut cargo) {
        crate::sim::miner::pay_refinery_owner(
            &substrate.entities,
            interner,
            session,
            &mut *houses,
            rules,
            master,
            slot,
            bales,
        );
        paid = true;
    }
    if paid
        && substrate
            .entities
            .get(master)
            .is_some_and(|owner| owner.category() == EntityCategory::Structure)
    {
        crate::sim::world::building_anim::emit_refinery_smoke(
            substrate,
            interner,
            terrain_objects,
            native_unique_ids_slot,
            lifecycle_test_events,
            projectiles,
            waves,
            terrain,
            smudge_grid,
            alpha_shapes,
            rules,
            master,
        );
    }
}

impl Simulation {

    pub(crate) fn remove_slave(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        slave: u64,
    ) {
        let Some(master) = substrate
            .entities
            .get(slave)
            .and_then(|entity| entity.seldom.slave.owner)
        else {
            return;
        };
        let now = Self::now_frame(session);
        substrate.update_slave_manager(master, |manager| {
            let regen_rate = manager.regen_rate;
            if let Some(node) = manager
                .nodes
                .iter_mut()
                .rev()
                .find(|node| node.slave == Some(slave))
            {
                node.slave = None;
                node.state = SlaveState::Dead;
                node.timer.start(now, regen_rate);
            }
        });
        if let Some(entity) = substrate.entities.get_mut(slave) {
            entity.seldom.slave.owner = None;
        }
    }

    pub(crate) fn free_slaves(
        &mut self,
        master: u64,
        killer: Option<u64>,
        house: Option<InternedId>,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let _ = self.free_slaves_retaining_storage(
            master,
            killer,
            house,
            rules,
            registry,
            frame_effects,
        );
    }

    fn free_slaves_retaining_storage(
        &mut self,
        master: u64,
        killer: Option<u64>,
        house: Option<InternedId>,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Option<SlaveManager> {
        let Some(count) = self
            .substrate
            .slave_manager(master)
            .map(|manager| manager.nodes.len())
        else {
            return None;
        };
        let civilian = civilian_side_house(&self.interner, &self.houses, rules);
        let killer_house = killer
            .and_then(|id| self.substrate.entities.get(id))
            .map(|entity| entity.owner());
        let new_house = killer_house.or(house).or(civilian);
        let mut first_freed = None;

        for index in (0..count).rev() {
            let Some(slave) = self
                .substrate
                .slave_manager(master)
                .and_then(|manager| manager.nodes.get(index))
                .and_then(|node| node.slave)
            else {
                continue;
            };
            let Some(entity) = self.substrate.entities.get_mut(slave) else {
                continue;
            };
            entity.seldom.slave.owner = None;
            if entity.lifecycle.in_limbo() {
                self.slave_dies_inside(slave, killer, rules, frame_effects);
                continue;
            }
            let Some(new_house) = new_house else {
                slave_dies_unfreed(
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &mut self.interner,
                    slave,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                continue;
            };
            self.change_owner_with_rules(slave, new_house, rules, registry, frame_effects);
            self.reset_orders_to_guard(slave, rules, frame_effects);
            self.apply_call_follow_ups(rules, frame_effects);
            infantry_cheer(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &mut self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &self.team_script_vm,
                &self.houses,
                self.zone_grid.as_ref(),
                &self.path_grid,
                &self.resolved_terrain,
                &self.shared_cell_dummy,
                self.overlay_grid.as_ref(),
                &self.ares_firestorm,
                &self.trigger_runtime,
                slave,
                true,
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
            first_freed.get_or_insert(slave);
        }
        if let (Some(slave), Some(sound)) =
            (first_freed, rules.general.slaves_free_sound.as_deref())
            && let Some(entity) = self.substrate.entities.get(slave)
        {
            self.sound_events.emit(SimSoundEvent::voc_at(
                rules.sound_name(sound),
                &entity.position,
            ));
        }

        self.substrate.take_slave_manager_record(master)
    }

    pub(crate) fn free_slaves_for_driver_change(
        &mut self,
        master: u64,
        invoker: Option<u64>,
        passive: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(mut manager) =
            self.free_slaves_retaining_storage(master, invoker, None, rules, registry, effects)
        else {
            return;
        };
        let now = Self::now_frame(&self.session);
        for node in &mut manager.nodes {
            if let Some(slave) = node.slave.take()
                && let Some(entity) = self.substrate.entities.get_mut(slave)
            {
                entity.seldom.slave.owner = None;
            }
            node.state = SlaveState::Dead;
            node.timer.start(now, manager.regen_rate);
        }
        if passive {
            manager.suspend_work();
        } else {
            manager.resume_work(now);
        }
        if self.substrate.slave_manager(master).is_none() {
            self.substrate.install_slave_manager_record(master, manager);
        }
    }

    fn slave_dies_inside(
        &mut self,
        slave: u64,
        killer: Option<u64>,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        self.record_the_kill(
            slave,
            crate::sim::combat::KillSource::Techno(killer),
            crate::sim::combat::KillCallback::Terminal,
            UninitContext::new(rules).with_effects(frame_effects),
        );
        self.uninit_with_context(slave, UninitContext::new(rules).with_effects(frame_effects));
    }
}

fn slave_dies_unfreed(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    slave: u64,
    rules: &RuleSet,
) {
    let Some(health) = entities.get(slave).map(|entity| entity.health.current()) else {
        return;
    };
    let c4 = interner.intern(&rules.bridge_warheads.c4_name);
    let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
        slave,
        health,
        0,
        crate::sim::combat::RAD_NO_ATTACKER,
        None,
        c4,
        crate::sim::combat::ReceiverCallFlags {
            ignore_defenses: false,
            arg6: false,
        },
    );
    call_follow_ups.damage(crate::sim::world::DamageNote::Object(event));
}

pub(crate) fn slave_manager_hand_off(substrate: &mut ObjectSubstrate, master: u64) {
    if substrate
        .slave_manager(master)
        .is_some_and(|manager| manager.state == ManagerState::Ready)
    {
        substrate.set_manager_state(master, ManagerState::Deployed, i32::MAX);
        substrate
            .call_follow_ups
            .push(CallFollowUp::ResetSlaves { master });
    }
}

impl Simulation {

    pub(crate) fn transfer_slave_manager(
        &mut self,
        from: u64,
        to: u64,
        deploying: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if deploying {
            slave_manager_hand_off(&mut self.substrate, from);
            self.apply_call_follow_ups(rules, frame_effects);
        }
        let Some(manager) = self.substrate.take_slave_manager_record(from) else {
            return;
        };
        self.free_slaves(to, None, None, rules, registry, frame_effects);
        for slave in manager.slaves() {
            if let Some(entity) = self.substrate.entities.get_mut(slave) {
                entity.seldom.slave.owner = Some(to);
            }
        }
        self.substrate.install_slave_manager_record(to, manager);
    }
}

impl crate::sim::world::ObjectSubstrate {
    pub(crate) fn slave_manager(&self, master: u64) -> Option<&SlaveManager> {
        self.slave_managers
            .records
            .get(&master)
            .or_else(|| self.entities.get(master)?.slave_manager())
    }

    pub(crate) fn update_slave_manager(
        &mut self,
        master: u64,
        update: impl FnOnce(&mut SlaveManager),
    ) -> Option<()> {
        if !self.slave_managers.records.contains_key(&master) {
            self.import_slave_manager_cache(master);
        }
        update(self.slave_managers.records.get_mut(&master)?);
        let manager = self.slave_managers.records.get(&master)?;
        if self
            .entities
            .get(master)
            .and_then(|entity| entity.slave_manager())
            == Some(manager)
        {
            return Some(());
        }
        if let Some(cached) = self
            .entities
            .get_mut(master)
            .and_then(|entity| entity.slave_manager_mut())
        {
            cached.clone_from(manager);
        } else if let Some(entity) = self.entities.get_mut(master) {
            entity.install_slave_manager(Box::new(manager.clone()));
        }
        Some(())
    }

    pub(crate) fn install_slave_manager_record(&mut self, master: u64, manager: SlaveManager) {
        let Some(entity) = self.entities.get_mut(master) else {
            return;
        };
        self.slave_managers.records.insert(master, manager.clone());
        entity.install_slave_manager(Box::new(manager));
    }

    pub(crate) fn import_slave_manager_cache(&mut self, master: u64) {
        if let Some(manager) = self
            .entities
            .get(master)
            .and_then(|entity| entity.slave_manager())
            .cloned()
        {
            self.slave_managers.records.insert(master, manager);
        }
    }

    pub(crate) fn rebuild_slave_managers(&mut self) {
        self.slave_managers.records = self
            .entities
            .iter_sorted()
            .filter_map(|(id, entity)| entity.slave_manager().cloned().map(|manager| (id, manager)))
            .collect();
        #[cfg(debug_assertions)]
        self.debug_assert_slave_managers();
    }

    pub(crate) fn take_slave_manager_record(&mut self, master: u64) -> Option<SlaveManager> {
        if !self.slave_managers.records.contains_key(&master) {
            self.import_slave_manager_cache(master);
        }
        let manager = self.slave_managers.records.remove(&master)?;
        if let Some(entity) = self.entities.get_mut(master) {
            entity.clear_slave_manager();
        }
        Some(manager)
    }

    pub(crate) fn remove_slave_manager(&mut self, master: u64) {
        self.slave_managers.records.remove(&master);
        if let Some(entity) = self.entities.get_mut(master) {
            entity.clear_slave_manager();
        }
    }

    #[cfg(debug_assertions)]
    fn debug_assert_slave_managers(&self) {
        for (id, entity) in self.entities.iter_sorted() {
            debug_assert_eq!(
                entity.slave_manager(),
                self.slave_managers.records.get(&id),
                "slave manager cache differs from its authoritative record"
            );
        }
        debug_assert_eq!(
            self.slave_managers.records.len(),
            self.entities
                .iter_sorted()
                .filter(|(_, entity)| entity.slave_manager().is_some())
                .count(),
            "slave manager table contains a missing master"
        );
    }

    fn set_manager_state(&mut self, master: u64, state: ManagerState, frame: i32) {
        self.update_slave_manager(master, |manager| {
            manager.state = state;
            manager.frame = frame;
        });
    }
    fn queue_slave_mission(&mut self, slave: u64, mission: MissionType) {
        if let Some(entity) = self.entities.get_mut(slave) {
            queue_entity_mission_deferred(entity, MissionId::from_known(mission));
        }
    }

    fn slave_start_harvest(&mut self, slave: u64) {
        if let Some(entity) = self.entities.get_mut(slave)
            && entity.mission.current().known() != Some(MissionType::Harvest)
        {
            queue_entity_mission_deferred(entity, MissionId::from_known(MissionType::Harvest));
        }
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    #[test]
    fn sparse_slave_link_avoids_default_storage_and_roundtrips() {
        let mut link = crate::util::sparse::Sparse::<SlaveLink>::default();
        assert!(!link.is_stored());
        assert_eq!(
            crate::util::save_codec::serialize(&link).unwrap(),
            crate::util::save_codec::serialize(&SlaveLink::default()).unwrap()
        );

        *link = SlaveLink::for_test(Some(7), Vec::new());
        assert!(link.is_stored());
        let bytes = crate::util::save_codec::serialize(&link).unwrap();
        let loaded: crate::util::sparse::Sparse<SlaveLink> =
            crate::util::save_codec::deserialize(&bytes).unwrap();
        assert!(loaded.is_stored());
        assert_eq!(*loaded, *link);
        assert_eq!(
            crate::util::save_codec::layout::describe::<crate::util::sparse::Sparse<SlaveLink>>()
                .unwrap(),
            crate::util::save_codec::layout::describe::<SlaveLink>().unwrap()
        );
    }

    #[test]
    fn slave_unlimbo_uses_shared_priority_and_preserves_facing_on_refusal() {
        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture();
        let slave = sim
            .construct_object_limbo_at_height(
                "ENGINEER",
                "Americans",
                15,
                15,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        sim.substrate
            .entities
            .get_mut(slave)
            .unwrap()
            .body_facing
            .snap(0x4000, 0);
        sim.substrate.raw_cell_occupation.mark_ground(15, 15, 0x20);
        let before = sim.scenario_rng.logical_state();
        let centre = crate::util::lepton::CELL_CENTER_LEPTON;
        assert!(!sim.unlimbo_slave(
            slave,
            (15, 15),
            (centre, centre),
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        ));
        assert!(
            sim.substrate
                .entities
                .get(slave)
                .unwrap()
                .lifecycle
                .in_limbo()
        );
        assert_eq!(
            sim.substrate
                .entities
                .get(slave)
                .unwrap()
                .body_facing
                .current(0),
            0x4000
        );
        assert_eq!(sim.scenario_rng.logical_state(), before);

        assert!(sim.with_object_placement_scope(|sim| sim.unlimbo_slave(
            slave,
            (15, 15),
            (centre, centre),
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )));
        let entity = sim.substrate.entities.get(slave).unwrap();
        assert!(!entity.lifecycle.in_limbo());
        assert_eq!(entity.sub_cell(), Some(0));
        assert_eq!(
            (entity.position.sub_x(), entity.position.sub_y()),
            (centre, centre)
        );
        assert_eq!(entity.body_facing.current(0), 0);
        assert_eq!(sim.scenario_rng.logical_state(), before);
        assert!(!sim.object_placement_scope_active());
    }

    #[test]
    fn slave_unlimbo_keeps_on_bridge() {
        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture();
        let slave = sim
            .construct_object_limbo_at_height(
                "ENGINEER",
                "Americans",
                15,
                15,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        sim.substrate
            .entities
            .get_mut(slave)
            .unwrap()
            .set_on_bridge(true);
        let centre = crate::util::lepton::CELL_CENTER_LEPTON;
        assert!(sim.with_object_placement_scope(|sim| sim.unlimbo_slave(
            slave,
            (15, 15),
            (centre, centre),
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )));
        assert!(sim.substrate.entities.get(slave).unwrap().on_bridge());
    }

    #[test]
    fn cell_distance_truncates_the_approximate_root() {
        assert_eq!(cell_distance(0, 0), 0);
        assert_eq!(cell_distance(1, 0), 1);
        assert_eq!(cell_distance(1, 1), 1);
        assert_eq!(cell_distance(7, 7), 9);
        assert_eq!(cell_distance(-3, 4), 5);
    }

    #[test]
    fn slave_manager_table_owns_writes_and_rebuilds_the_entity_cache() {
        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture();
        let master = sim
            .construct_object_limbo_at_height(
                "ENGINEER",
                "Americans",
                15,
                15,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        let slave_type = sim.interner.intern("ENGINEER");
        let manager = SlaveManager::new(slave_type, std::iter::empty(), 10, 20, 30);
        sim.substrate
            .install_slave_manager_record(master, manager.clone());

        sim.substrate.update_slave_manager(master, |manager| {
            manager.set_for_test(
                ManagerState::Working,
                40,
                Vec::new(),
                CdTimer::started(40, 10),
            );
        });
        let cached = sim
            .substrate
            .entities
            .get(master)
            .and_then(|entity| entity.slave_manager())
            .expect("derived cache");
        assert_eq!(cached.state(), ManagerState::Working);
        assert_eq!(sim.substrate.slave_manager(master), Some(cached));

        sim.substrate.slave_managers.records.clear();
        sim.substrate.rebuild_slave_managers();
        assert_eq!(
            sim.substrate.slave_manager(master).map(SlaveManager::state),
            Some(ManagerState::Working)
        );

        assert!(sim.substrate.take_slave_manager_record(master).is_some());
        assert!(sim.substrate.slave_manager(master).is_none());
        assert!(
            sim.substrate
                .entities
                .get(master)
                .and_then(|entity| entity.slave_manager())
                .is_none()
        );
    }

    #[test]
    fn a_manager_write_copies_into_the_cached_node_buffer() {
        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture();
        let master = sim
            .construct_object_limbo_at_height(
                "ENGINEER",
                "Americans",
                15,
                15,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        let slave_type = sim.interner.intern("ENGINEER");
        sim.substrate.install_slave_manager_record(
            master,
            SlaveManager::new(slave_type, [None, None], 10, 20, 30),
        );
        let cached_nodes = |sim: &crate::sim::world::Simulation| {
            sim.substrate
                .entities
                .get(master)
                .and_then(|entity| entity.slave_manager())
                .expect("derived cache")
                .nodes
                .as_ptr()
        };
        let before = cached_nodes(&sim);

        sim.substrate
            .update_slave_manager(master, |manager| manager.ai_timer.start(40, 10));

        let cached = sim
            .substrate
            .entities
            .get(master)
            .and_then(|entity| entity.slave_manager());
        assert_eq!(
            cached.map(|manager| manager.ai_timer),
            Some(CdTimer::started(40, 10))
        );
        assert_eq!(sim.substrate.slave_manager(master), cached);
        assert_eq!(
            cached_nodes(&sim),
            before,
            "the copy reuses the node buffer"
        );
    }
}
