use std::collections::BTreeMap;

use crate::sim::world::FrameEffects;
use serde::{Deserialize, Serialize};

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::missile_spawn::MissileFamily;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::spawn_named_anim;
use crate::sim::combat::TargetKind;
use crate::sim::intern::InternedId;
use crate::sim::mission::MissionType;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::timer::CdTimer;
use crate::sim::world::unlimbo_class_entry;
use crate::sim::world::{
    ObjectSubstrate, PlacementEvidence, RevealRequest, Simulation, UninitContext,
};
use crate::util::direction::DIRECTION_DELTAS;

#[cfg(all(test, tests_sim_p_s))]
#[path = "spawn_manager_oracle_tests.rs"]
mod oracle_tests;
#[cfg(all(test, tests_sim_p_s))]
#[path = "spawn_manager_tests.rs"]
mod tests;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct SpawnOwner {
    owner: Option<u64>,
}

impl SpawnOwner {

    pub(crate) const fn owner(self) -> Option<u64> {
        self.owner
    }

    pub(crate) fn forget(&mut self) {
        self.owner = None;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, owner: Option<u64>) {
        crate::sim::game_entity::NameNote::fixture();
        self.owner = owner;
    }
}

const FIRST_UPDATE_DELAY_FRAMES: i32 = 20;

const UPDATE_PERIOD_FRAMES: i32 = 10;

const LAUNCH_DELAY_FRAMES: i32 = 20;

const LAUNCH_DELAY_FRAMES_MISSILE_PARENT: i32 = 9;

const DOCK_HEIGHT_EPSILON_LEPTONS: i32 = 0x14;

const LAUNCH_Z_LIFT_LEPTONS: i32 = 10;

const CMISL_LAUNCH_OFFSET_LEPTONS: [i32; 2] = [40, 40];

const ADJACENT_DIR_ON_LAUNCH: u8 = 0;

const ADJACENT_DIR_WHILE_HELD: u8 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SpawnSlotState {

    ReadyDocked,

    KamikazeWait,

    InFlight,

    Attacking,

    ComingHome,

    Reloading,

    Regenerating,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SpawnSlot {

    spawn: Option<u64>,
    state: SpawnSlotState,

    timer: CdTimer,

    is_missile_spawn: bool,
}

impl SpawnSlot {

    pub fn spawn(&self) -> Option<u64> {
        self.spawn
    }

    pub fn state(&self) -> SpawnSlotState {
        self.state
    }

    pub fn timer(&self) -> CdTimer {
        self.timer
    }

    pub fn is_missile_spawn(&self) -> bool {
        self.is_missile_spawn
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(
        spawn: Option<u64>,
        state: SpawnSlotState,
        timer: CdTimer,
        is_missile_spawn: bool,
    ) -> Self {
        crate::sim::game_entity::NameNote::fixture();
        Self {
            spawn,
            state,
            timer,
            is_missile_spawn,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_spawn_for_test(&mut self, spawn: Option<u64>) {
        crate::sim::game_entity::NameNote::fixture();
        self.spawn = spawn;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_state_for_test(&mut self, state: SpawnSlotState) {
        self.state = state;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SpawnManagerMode {

    Idle,

    Launching,

    Returning,
}

#[derive(Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SpawnManagerState {

    spawn_type: InternedId,

    missile_family: Option<MissileFamily>,

    regen_rate: u32,

    reload_rate: u32,

    kamikaze_wait_frames: u32,
    slots: Vec<SpawnSlot>,

    update_timer: CdTimer,

    spawn_timer: CdTimer,
    current_target: Option<TargetKind>,
    queued_target: Option<TargetKind>,
    mode: SpawnManagerMode,
}

impl Clone for SpawnManagerState {
    fn clone(&self) -> Self {
        Self {
            slots: self.slots.clone(),
            ..*self
        }
    }

    fn clone_from(&mut self, source: &Self) {
        let mut slots = std::mem::take(&mut self.slots);
        slots.clone_from(&source.slots);
        *self = Self { slots, ..*source };
    }
}

#[derive(Debug, Clone, Default)]
pub(crate) struct SpawnManagerStore {
    records: BTreeMap<u64, SpawnManagerState>,
}

impl SpawnManagerStore {
    pub(crate) fn get(&self, owner: u64) -> Option<&SpawnManagerState> {
        self.records.get(&owner)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn insert_for_test(&mut self, owner: u64, manager: SpawnManagerState) {
        self.records.insert(owner, manager);
    }

    pub(crate) fn update<T>(
        &mut self,
        entities: &mut crate::sim::entity_store::EntityStore,
        owner: u64,
        mut update: impl FnMut(&mut SpawnManagerState) -> T,
    ) -> Option<T> {
        let record = self.records.get_mut(&owner)?;
        let result = update(record);
        if entities
            .get(owner)
            .and_then(|entity| entity.spawn_manager())
            == Some(&*record)
        {
            return Some(result);
        }
        if let Some(cached) = entities
            .get_mut(owner)
            .and_then(|entity| entity.spawn_manager_mut())
        {
            cached.clone_from(record);
        } else if let Some(entity) = entities.get_mut(owner) {
            entity.install_spawn_manager(Box::new(record.clone()));
        }
        Some(result)
    }

    pub(crate) fn import_cache(
        &mut self,
        entity: &crate::sim::game_entity::GameEntity,
        owner: u64,
    ) {
        if let Some(manager) = entity.spawn_manager().cloned() {
            self.records.insert(owner, manager);
        }
    }

    fn rebuild(&mut self, entities: &crate::sim::entity_store::EntityStore) {
        self.records = entities
            .iter_sorted()
            .filter_map(|(id, entity)| entity.spawn_manager().cloned().map(|manager| (id, manager)))
            .collect();
    }

    fn remove(&mut self, entities: &mut crate::sim::entity_store::EntityStore, owner: u64) {
        self.records.remove(&owner);
        if let Some(entity) = entities.get_mut(owner) {
            entity.clear_spawn_manager();
        }
    }
}

impl ObjectSubstrate {
    pub(crate) fn spawn_manager(&self, owner: u64) -> Option<&SpawnManagerState> {
        self.spawn_managers.get(owner).or_else(|| {
            self.entities
                .get(owner)
                .and_then(|entity| entity.spawn_manager())
        })
    }

    pub(crate) fn update_spawn_manager<T>(
        &mut self,
        owner: u64,
        update: impl FnMut(&mut SpawnManagerState) -> T,
    ) -> Option<T> {
        if self.spawn_managers.get(owner).is_none() {
            self.import_spawn_manager_cache(owner);
        }
        self.spawn_managers
            .update(&mut self.entities, owner, update)
    }

    pub(crate) fn clear_spawn_manager_target(&mut self, owner: u64) {
        let Some(note) = self
            .entities
            .get_mut(owner)
            .map(|entity| entity.note_names())
        else {
            return;
        };
        self.update_spawn_manager(owner, |manager| manager.queue_target(None, note));
    }

    pub(crate) fn import_spawn_manager_cache(&mut self, owner: u64) {
        if let Some(entity) = self.entities.get(owner) {
            self.spawn_managers.import_cache(entity, owner);
        }
    }

    pub(crate) fn sync_spawn_manager_cache(&mut self, owner: u64) {
        let Some(manager) = self.spawn_managers.get(owner) else {
            return;
        };
        if self
            .entities
            .get(owner)
            .and_then(|entity| entity.spawn_manager())
            == Some(manager)
        {
            return;
        }
        if let Some(cached) = self
            .entities
            .get_mut(owner)
            .and_then(|entity| entity.spawn_manager_mut())
        {
            cached.clone_from(manager);
        } else if let Some(entity) = self.entities.get_mut(owner) {
            entity.install_spawn_manager(Box::new(manager.clone()));
        }
    }

    pub(crate) fn rebuild_spawn_managers(&mut self) {
        self.spawn_managers.rebuild(&self.entities);
        #[cfg(debug_assertions)]
        self.debug_assert_spawn_managers();
    }

    pub(crate) fn remove_spawn_manager(&mut self, owner: u64) {
        self.spawn_managers.remove(&mut self.entities, owner);
    }

    #[cfg(debug_assertions)]
    pub(crate) fn debug_assert_spawn_managers(&self) {
        for (id, entity) in self.entities.iter_sorted() {
            debug_assert_eq!(
                entity.spawn_manager(),
                self.spawn_managers.get(id),
                "spawn manager cache differs from its authoritative record"
            );
        }
        debug_assert_eq!(
            self.spawn_managers.records.len(),
            self.entities
                .iter_sorted()
                .filter(|(_, entity)| entity.spawn_manager().is_some())
                .count(),
            "spawn manager table contains a missing owner"
        );
    }
}

impl SpawnManagerState {

    pub(crate) fn restart_timers_after_load(&mut self, frame: i32) {
        self.update_timer.start(frame, 0);
        self.spawn_timer.start(frame, 0);
    }

    pub(crate) fn resume_update_timer(&mut self, frame: i32) {
        self.update_timer.resume(frame);
    }

    pub(crate) fn ares_hold_timers(&mut self, held: bool, frame: i32) {
        for timer in [&mut self.spawn_timer, &mut self.update_timer] {
            if held {
                timer.pause(frame);
            } else {
                timer.resume(frame);
            }
        }
    }

    pub fn spawn_type(&self) -> InternedId {
        self.spawn_type
    }

    pub fn regen_rate(&self) -> u32 {
        self.regen_rate
    }

    pub fn reload_rate(&self) -> u32 {
        self.reload_rate
    }

    pub fn slots(&self) -> &[SpawnSlot] {
        &self.slots
    }

    pub fn update_timer(&self) -> CdTimer {
        self.update_timer
    }

    pub fn spawn_timer(&self) -> CdTimer {
        self.spawn_timer
    }

    pub fn current_target(&self) -> Option<TargetKind> {
        self.current_target
    }

    pub fn queued_target(&self) -> Option<TargetKind> {
        self.queued_target
    }

    pub(crate) fn expiry_names(&self) -> impl Iterator<Item = u64> + '_ {
        [self.current_target, self.queued_target]
            .into_iter()
            .filter_map(|target| match target {
                Some(TargetKind::Entity(id)) => Some(id),
                Some(TargetKind::Cell(..)) | None => None,
            })
            .chain(self.slots.iter().filter_map(SpawnSlot::spawn))
    }

    pub fn mode(&self) -> SpawnManagerMode {
        self.mode
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(spawn_type: InternedId, slots: Vec<SpawnSlot>) -> Self {
        crate::sim::game_entity::NameNote::fixture();
        Self {
            spawn_type,
            missile_family: None,
            regen_rate: 0,
            reload_rate: 0,
            kamikaze_wait_frames: 0,
            slots,
            update_timer: CdTimer::default(),
            spawn_timer: CdTimer::default(),
            current_target: None,
            queued_target: None,
            mode: SpawnManagerMode::Idle,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_rates_for_test(&mut self, regen_rate: u32, reload_rate: u32) {
        self.regen_rate = regen_rate;
        self.reload_rate = reload_rate;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_update_timer_for_test(&mut self, update_timer: CdTimer) {
        self.update_timer = update_timer;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_current_target_for_test(&mut self, current_target: Option<TargetKind>) {
        crate::sim::game_entity::NameNote::fixture();
        self.current_target = current_target;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_queued_target_for_test(&mut self, queued_target: Option<TargetKind>) {
        crate::sim::game_entity::NameNote::fixture();
        self.queued_target = queued_target;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_mode_for_test(&mut self, mode: SpawnManagerMode) {
        self.mode = mode;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn slots_mut_for_test(&mut self) -> &mut Vec<SpawnSlot> {
        crate::sim::game_entity::NameNote::fixture();
        &mut self.slots
    }

    pub fn count_alive_spawns(&self) -> usize {
        self.slots
            .iter()
            .filter(|slot| slot.state != SpawnSlotState::Regenerating)
            .count()
    }

    pub fn count_docked_spawns(&self) -> usize {
        self.slots
            .iter()
            .filter(|slot| {
                matches!(
                    slot.state,
                    SpawnSlotState::ReadyDocked | SpawnSlotState::Reloading
                )
            })
            .count()
    }

    pub fn count_launching_spawns(&self) -> usize {
        self.count_alive_spawns() - self.count_docked_spawns()
    }

    pub(crate) fn count_launched_missiles(
        &self,
        entities: &crate::sim::entity_store::EntityStore,
        rules: &RuleSet,
        interner: &crate::sim::intern::StringInterner,
    ) -> usize {
        self.slots
            .iter()
            .filter(|slot| match slot.state {
                SpawnSlotState::KamikazeWait => true,
                SpawnSlotState::InFlight => slot
                    .spawn
                    .and_then(|id| entities.get(id))
                    .filter(|child| !child.lifecycle.in_limbo())
                    .and_then(|child| interner.object_type(child.type_ref(), rules))
                    .is_some_and(|kind| kind.missile_spawn),
                _ => false,
            })
            .count()
    }

    pub(crate) fn queue_target(
        &mut self,
        target: Option<TargetKind>,
        _: crate::sim::game_entity::NameNote,
    ) {
        if target != self.current_target {
            self.queued_target = target;
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_target(&mut self, target: Option<TargetKind>) {
        self.queue_target(target, crate::sim::game_entity::NameNote::fixture());
    }

    fn promote_queued_target(&mut self) -> Option<TargetKind> {
        if self.queued_target.is_some() {
            self.current_target = self.queued_target.take();
        }
        self.current_target
    }
}

pub fn init_spawn_manager(
    obj: &crate::rules::object_type::ObjectType,
    rules: &RuleSet,
    interner: &mut crate::sim::intern::StringInterner,
    frame: u32,
) -> Option<Box<SpawnManagerState>> {
    let spawn_type_name = obj.spawns.as_deref()?;
    if obj.spawns_number <= 0 {
        return None;
    }

    rules.object_in_category(
        crate::rules::object_type::ObjectCategory::Aircraft,
        spawn_type_name,
    )?;

    let missile_family = rules.missile_spawn.family_of(spawn_type_name);

    let kamikaze_wait_frames = rules.spawn_missile_wait_frames(spawn_type_name);
    let is_missile_spawn = kamikaze_wait_frames.is_some();
    let frame = frame as i32;
    let slots = (0..obj.spawns_number.max(0) as usize)
        .map(|_| SpawnSlot {
            spawn: None,

            state: SpawnSlotState::Regenerating,
            timer: CdTimer::started(frame, 0),
            is_missile_spawn,
        })
        .collect();

    Some(Box::new(SpawnManagerState {
        spawn_type: interner.intern(spawn_type_name),
        missile_family,
        regen_rate: obj.spawn_regen_rate,
        reload_rate: obj.spawn_reload_rate,
        kamikaze_wait_frames: kamikaze_wait_frames.unwrap_or(0),
        slots,
        update_timer: CdTimer::started(frame, FIRST_UPDATE_DELAY_FRAMES),
        spawn_timer: CdTimer::started(frame, 0),
        current_target: None,
        queued_target: None,
        mode: SpawnManagerMode::Idle,
    }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SpawnDestination {

    Target(Option<TargetKind>),

    Adjacent(u8),

    Owner,
}

trait SpawnHost {

    fn frame(&self) -> i32;

    fn manager(&mut self) -> &mut SpawnManagerState;

    fn manager_ref(&self) -> &SpawnManagerState;
    fn is_owner(&self, id: u64) -> bool;

    fn pool_is_cmisl(&self) -> bool;

    fn pool_is_spawn_missile(&self) -> bool;

    fn owner_is_moving(&mut self) -> bool;

    fn owner_is_moving_now(&mut self) -> bool;

    fn owner_locomotor_swap(&self) -> bool;

    fn owner_missile_spawn(&self) -> bool;

    fn owner_weapon_burst(&self) -> Option<i32>;

    fn owner_health(&self) -> i32;

    fn owner_is_alive(&self) -> bool;

    fn owner_cell(&self) -> (i32, i32);

    fn can_fire_at(&mut self, target: TargetKind) -> bool;

    fn child_ammo(&self, child: u64) -> i32;

    fn child_missile_spawn(&self, child: u64) -> bool;

    fn child_health(&self, child: u64) -> i32;

    fn child_tracked(&self, child: u64) -> bool;

    fn child_cell(&self, child: u64) -> (i32, i32);

    fn child_height_over_owner(&self, child: u64) -> i32;

    fn launch(&mut self, child: u64, burst_parity: Option<i32>);

    fn reset_owner_burst(&mut self);

    fn takeoff_anim(&mut self, child: u64);
    fn set_destination(&mut self, child: u64, destination: SpawnDestination);

    fn queue_mission(&mut self, child: u64, mission: MissionType);

    fn assign_target(&mut self, child: u64, target: Option<TargetKind>);

    fn limbo(&mut self, child: u64);

    fn refill(&mut self, child: u64);

    fn create_child(&mut self) -> Option<u64>;

    fn adopt(&mut self, child: u64);

    fn uninit(&mut self, child: u64);

    fn push(&mut self, child: u64, target: Option<TargetKind>);

    fn restart_kamikaze(&mut self);

    fn kamikaze_remove(&mut self, child: u64);
}

fn ai(host: &mut impl SpawnHost) {
    let frame = host.frame();
    if !host.manager_ref().update_timer.expired(frame) {
        return;
    }
    host.manager().update_timer = CdTimer::started(frame, UPDATE_PERIOD_FRAMES);
    let mut index = 0;
    while index < host.manager_ref().slots.len() {
        visit_slot(host, index, frame);
        index += 1;
    }
    manager_status(host, frame);
}

fn visit_slot(host: &mut impl SpawnHost, index: usize, frame: i32) {
    use SpawnSlotState::*;

    let slot = host.manager_ref().slots[index];
    let Some(child) = slot.spawn else {

        if slot.state == Regenerating && slot.timer.expired(frame) {
            fill_slot(host, index);
        }
        return;
    };
    match slot.state {
        ReadyDocked => launch_slot(host, index, child, frame),
        KamikazeWait => {
            if slot.timer.expired(frame) {
                pointer_expired(host, child);
            }
        }
        InFlight => {
            if slot.is_missile_spawn {
                return;
            }
            match host.manager().promote_queued_target() {
                None => {
                    recall(host, child);
                    host.manager().slots[index].state = ComingHome;
                }
                Some(_) => {
                    host.set_destination(
                        child,
                        SpawnDestination::Adjacent(ADJACENT_DIR_WHILE_HELD),
                    );
                    host.queue_mission(child, MissionType::Move);
                }
            }
        }
        Attacking => {
            let target = host.manager().promote_queued_target();
            match target.filter(|_| host.child_ammo(child) != 0) {
                Some(target) => {
                    host.assign_target(child, Some(target));
                    host.queue_mission(child, MissionType::Attack);
                }
                None => {
                    recall(host, child);
                    host.manager().slots[index].state = ComingHome;
                }
            }
        }
        ComingHome => {
            let target = host.manager().promote_queued_target();
            match target.filter(|_| host.child_ammo(child) >= 1) {
                Some(target) => {
                    host.manager().slots[index].state = Attacking;
                    host.assign_target(child, Some(target));
                    host.queue_mission(child, MissionType::Attack);
                }
                None if host.child_cell(child) == host.owner_cell()
                    && host.child_height_over_owner(child) < DOCK_HEIGHT_EPSILON_LEPTONS =>
                {
                    host.limbo(child);
                    let manager = host.manager();
                    let reload = manager.reload_rate as i32;
                    let slot = &mut manager.slots[index];
                    slot.state = Reloading;
                    slot.timer = CdTimer::started(frame, reload);
                }
                None => recall(host, child),
            }
        }
        Reloading => {
            if slot.timer.expired(frame) {
                host.manager().slots[index].state = ReadyDocked;
                host.refill(child);
            }
        }
        Regenerating => {
            if slot.timer.expired(frame) {
                fill_slot(host, index);
            }
        }
    }
}

fn launch_slot(host: &mut impl SpawnHost, index: usize, child: u64, frame: i32) {
    let manager = host.manager_ref();
    let missile = manager.slots[index].is_missile_spawn;
    if manager.current_target.is_none()
        || !manager.spawn_timer.expired(frame)
        || manager.mode == SpawnManagerMode::Returning
    {
        return;
    }

    if missile && (host.owner_is_moving() || host.owner_is_moving_now()) {
        return;
    }
    if host.owner_locomotor_swap() {
        return;
    }
    let delay = if host.owner_missile_spawn() {
        LAUNCH_DELAY_FRAMES_MISSILE_PARENT
    } else {
        LAUNCH_DELAY_FRAMES
    };
    host.manager().spawn_timer = CdTimer::started(frame, delay);
    let parity = (missile && host.owner_weapon_burst().is_some_and(|burst| burst > 1))
        .then_some((index & 1) as i32);
    host.manager().slots[index].state = SpawnSlotState::InFlight;
    host.launch(child, parity);
    if host.pool_is_cmisl() {
        host.takeoff_anim(child);
    }
    if parity.is_some() {
        host.reset_owner_burst();
    }
    if host.manager_ref().slots[index].is_missile_spawn {
        let target = host.manager().promote_queued_target();
        host.set_destination(child, SpawnDestination::Target(target));
    } else {
        host.set_destination(child, SpawnDestination::Adjacent(ADJACENT_DIR_ON_LAUNCH));
    }
    host.queue_mission(child, MissionType::Move);
}

fn fill_slot(host: &mut impl SpawnHost, index: usize) {

    let Some(child) = host.create_child() else {
        return;
    };

    let missile = host.pool_is_spawn_missile();
    let slot = &mut host.manager().slots[index];
    slot.spawn = Some(child);
    slot.is_missile_spawn = missile;
    host.limbo(child);
    host.adopt(child);
    host.manager().slots[index].state = SpawnSlotState::ReadyDocked;
}

fn recall(host: &mut impl SpawnHost, child: u64) {
    host.set_destination(child, SpawnDestination::Owner);
    host.assign_target(child, None);
    host.queue_mission(child, MissionType::Move);
}

fn manager_status(host: &mut impl SpawnHost, frame: i32) {
    use SpawnSlotState::*;
    match host.manager_ref().mode {
        SpawnManagerMode::Idle => {
            let Some(target) = host.manager().promote_queued_target() else {
                return;
            };
            if !host.can_fire_at(target) {
                clear_all_targets(host);
                return;
            }
            host.manager().mode = SpawnManagerMode::Launching;
        }
        SpawnManagerMode::Launching => {
            let manager = host.manager_ref();
            if manager.current_target.is_none() {
                clear_all_targets(host);
                return;
            }
            if !manager
                .slots
                .iter()
                .all(|slot| matches!(slot.state, InFlight | Regenerating))
            {
                return;
            }
            let mut pushed = false;
            let mut index = 0;
            while index < host.manager_ref().slots.len() {

                let slot = host.manager_ref().slots[index];
                index += 1;
                let Some(child) = slot.spawn.filter(|_| slot.state == InFlight) else {
                    continue;
                };
                let target = host.manager_ref().current_target;
                if !host.child_missile_spawn(child) {
                    host.manager().slots[index - 1].state = Attacking;
                    host.assign_target(child, target);
                    host.queue_mission(child, MissionType::Attack);
                    continue;
                }
                pushed = true;
                host.push(child, target);
                host.restart_kamikaze();
                let manager = host.manager();
                if manager.slots[index - 1].is_missile_spawn {
                    let wait = manager.kamikaze_wait_frames as i32;
                    let slot = &mut manager.slots[index - 1];
                    slot.state = KamikazeWait;
                    slot.timer = CdTimer::started(frame, wait);
                } else {
                    pointer_expired(host, child);
                }
            }
            if pushed {
                clear_all_targets(host);
            }
            host.manager().mode = SpawnManagerMode::Returning;
        }
        SpawnManagerMode::Returning => {
            let manager = host.manager();
            if !manager
                .slots
                .iter()
                .any(|slot| matches!(slot.state, Attacking | ComingHome))
            {
                manager.mode = SpawnManagerMode::Idle;
            }
        }
    }
}

fn pointer_expired(host: &mut impl SpawnHost, expired: u64) {
    let frame = host.frame();
    let expired_target = Some(TargetKind::Entity(expired));
    let manager = host.manager_ref();
    if manager.current_target == expired_target {
        let manager = host.manager();
        manager.current_target = None;
        if manager.queued_target.is_none() {
            clear_all_targets(host);
        }
        return;
    }
    if manager.queued_target == expired_target {
        host.manager().queued_target = None;
        return;
    }
    if let Some(index) = manager
        .slots
        .iter()
        .rposition(|slot| slot.spawn == Some(expired))
    {
        let missile = manager.slots[index].is_missile_spawn;
        if host.child_health(expired) > 0 && !host.child_tracked(expired) && !missile {
            return;
        }
        let manager = host.manager();
        let regen = manager.regen_rate as i32;
        let slot = &mut manager.slots[index];
        slot.spawn = None;
        slot.state = SpawnSlotState::Regenerating;
        slot.timer = CdTimer::started(frame, regen);
        return;
    }
    if host.is_owner(expired) {
        kill_all_spawns(host);
        clear_all_targets(host);
    }
}

fn clear_all_targets(host: &mut impl SpawnHost) {
    let mut index = 0;
    while index < host.manager_ref().slots.len() {

        let slot = host.manager_ref().slots[index];
        index += 1;
        let Some(child) = slot
            .spawn
            .filter(|_| slot.state == SpawnSlotState::InFlight)
        else {
            continue;
        };
        if !host.child_missile_spawn(child) {
            continue;
        }
        let target = host.manager_ref().current_target;
        host.push(child, target);
        host.restart_kamikaze();
        if let Some(child) = host.manager_ref().slots[index - 1].spawn {
            pointer_expired(host, child);
        }
    }
    let manager = host.manager();
    manager.mode = SpawnManagerMode::Idle;
    manager.queued_target = None;
    manager.current_target = None;
}

fn kill_all_spawns(host: &mut impl SpawnHost) {
    use SpawnSlotState::*;
    let frame = host.frame();
    let duration = if host.owner_health() > 0 && host.owner_is_alive() {
        0
    } else {
        host.manager_ref().regen_rate as i32
    };
    for index in (0..host.manager_ref().slots.len()).rev() {

        let slot = host.manager_ref().slots[index];
        match (slot.state, slot.spawn) {
            (Regenerating, _) => continue,
            (ReadyDocked | Reloading, child) => {
                host.manager().slots[index].state = Regenerating;
                if let Some(child) = child {
                    host.uninit(child);
                }
            }
            (KamikazeWait, child) => {
                if let Some(child) = child {
                    host.kamikaze_remove(child);
                }
                host.manager().slots[index].state = Regenerating;
                if let Some(child) = child {
                    host.uninit(child);
                }
            }
            (InFlight | Attacking | ComingHome, child) => {
                host.manager().slots[index].state = Regenerating;
                let target = host.manager_ref().current_target;
                if let Some(child) = child {
                    host.push(child, target);
                }
            }
        }
        let slot = &mut host.manager().slots[index];
        slot.spawn = None;
        slot.timer = CdTimer::started(frame, duration);
    }
}

pub(crate) fn spawn_manager_ai(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner_id: u64,
    frame_effects: &mut FrameEffects<'_>,
) {
    if let Some(mut host) = WorldSpawn::new(
        sim,
        owner_id,
        UninitContext::new(rules).with_effects(frame_effects),
    ) {
        ai(&mut host);
        host.sync_cache();
    }
}

pub(crate) fn commit_spawn_manager_pool(
    sim: &mut Simulation,
    owner_id: u64,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
) {
    let Some(mut host) = WorldSpawn::new(
        sim,
        owner_id,
        UninitContext::new(rules).with_effects(frame_effects),
    ) else {
        return;
    };
    for index in 0..host.manager_ref().slots.len() {
        if host.manager_ref().slots[index].spawn.is_none() {
            fill_slot(&mut host, index);
        }
    }
    host.sync_cache();
}

pub(crate) fn notify_pointer_expired(
    sim: &mut Simulation,
    listener_id: u64,
    expired_id: u64,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
) {
    if let Some(mut host) = WorldSpawn::new(
        sim,
        listener_id,
        UninitContext::new(rules).with_effects(frame_effects),
    ) {
        pointer_expired(&mut host, expired_id);
        host.sync_cache();
    }
}

pub(crate) fn clear_all_spawn_targets(
    sim: &mut Simulation,
    owner_id: u64,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
) {
    if let Some(mut host) = WorldSpawn::new(
        sim,
        owner_id,
        UninitContext::new(rules).with_effects(frame_effects),
    ) {
        clear_all_targets(&mut host);
        host.sync_cache();
    }
}

pub(crate) fn kill_all_spawns_with_context(
    sim: &mut Simulation,
    owner_id: u64,
    context: UninitContext<'_>,
) {
    if let Some(mut host) = WorldSpawn::new(sim, owner_id, context) {
        kill_all_spawns(&mut host);
        host.sync_cache();
    }
}

struct WorldSpawn<'a, 'c> {
    sim: &'a mut Simulation,
    owner_id: u64,
    context: UninitContext<'c>,
}

impl<'a, 'c> WorldSpawn<'a, 'c> {

    fn new(sim: &'a mut Simulation, owner_id: u64, context: UninitContext<'c>) -> Option<Self> {
        if sim.substrate.spawn_managers.get(owner_id).is_none() {
            if sim.substrate.spawn_manager(owner_id).is_none() {
                return None;
            }
            sim.substrate.import_spawn_manager_cache(owner_id);
        }
        Some(Self {
            sim,
            owner_id,
            context,
        })
    }

    fn sync_cache(&mut self) {
        self.sim.substrate.sync_spawn_manager_cache(self.owner_id);
    }

    fn child_type(&self, child: u64) -> Option<&crate::rules::object_type::ObjectType> {
        let rules = self.context.rules();
        let entity = self.sim.substrate.entities.get(child)?;
        self.sim.object_type(entity.type_ref(), rules)
    }

    fn owner_type(&self) -> Option<&crate::rules::object_type::ObjectType> {
        let rules = self.context.rules();
        let owner = self.sim.substrate.entities.get(self.owner_id)?;
        self.sim.object_type(owner.type_ref(), rules)
    }
}

impl SpawnHost for WorldSpawn<'_, '_> {
    fn frame(&self) -> i32 {
        self.sim.session.binary_frame() as i32
    }

    fn manager(&mut self) -> &mut SpawnManagerState {
        if let Some(owner) = self.sim.substrate.entities.get_mut(self.owner_id) {

            let _ = owner.note_names();
        }
        self.sim
            .substrate
            .spawn_managers
            .records
            .get_mut(&self.owner_id)
            .expect("a spawn manager keeps its owner for the call")
    }

    fn manager_ref(&self) -> &SpawnManagerState {
        self.sim
            .substrate
            .spawn_managers
            .records
            .get(&self.owner_id)
            .expect("a spawn manager keeps its owner for the call")
    }

    fn is_owner(&self, id: u64) -> bool {
        id == self.owner_id
    }

    fn pool_is_cmisl(&self) -> bool {
        let rules = self.context.rules();
        cmisl_pool(&self.sim.interner, rules, self.manager_ref().spawn_type)
    }

    fn pool_is_spawn_missile(&self) -> bool {
        let rules = self.context.rules();
        rules
            .spawn_missile_wait_frames(self.sim.interner.resolve(self.manager_ref().spawn_type))
            .is_some()
    }

    fn owner_is_moving(&mut self) -> bool {
        self.sim
            .substrate
            .entities
            .get(self.owner_id)
            .is_some_and(|owner| crate::sim::movement::motion_query::is_moving(owner) == Some(true))
    }

    fn owner_is_moving_now(&mut self) -> bool {
        let rules = self.context.rules();
        let sim = &*self.sim;
        sim.substrate
            .entities
            .get(self.owner_id)
            .is_some_and(|owner| {
                crate::sim::movement::motion_query::is_moving_now(
                    owner,
                    crate::sim::movement::SpeedRules::new(rules, &sim.interner, &sim.houses),
                    sim.session.binary_frame(),
                )
            })
    }

    fn owner_locomotor_swap(&self) -> bool {

        self.sim
            .substrate
            .entities
            .get(self.owner_id)
            .is_some_and(|owner| owner.lift.swap_active())
    }

    fn owner_missile_spawn(&self) -> bool {
        self.owner_type().is_some_and(|kind| kind.missile_spawn)
    }

    fn owner_weapon_burst(&self) -> Option<i32> {
        let rules = self.context.rules();
        let owner = self.sim.substrate.entities.get(self.owner_id)?;
        crate::sim::combat::combat_weapon::primary_for_tier(
            self.owner_type()?,
            owner.veterancy.rank(),
        )
        .and_then(|id| rules.weapon(id))
        .map(|weapon| weapon.burst)
    }

    fn owner_health(&self) -> i32 {
        self.sim
            .substrate
            .entities
            .get(self.owner_id)
            .map_or(0, |owner| owner.health.current())
    }

    fn owner_is_alive(&self) -> bool {
        self.sim
            .substrate
            .entities
            .get(self.owner_id)
            .is_some_and(|owner| owner.lifecycle.object_alive() && !owner.death.is_dying())
    }

    fn owner_cell(&self) -> (i32, i32) {
        self.sim
            .substrate
            .entities
            .get(self.owner_id)
            .map_or((-1, -1), |owner| {
                (
                    i32::from(owner.position.rx()),
                    i32::from(owner.position.ry()),
                )
            })
    }

    fn can_fire_at(&mut self, target: TargetKind) -> bool {

        let rules = self.context.rules();
        let Some(terrain) = self.sim.resolved_terrain.as_ref() else {
            return false;
        };
        let sim = &*self.sim;
        crate::sim::combat::can_fire_at_target(
            &sim.substrate.entities,
            &sim.terrain_objects,
            sim.overlay_grid.as_ref(),
            sim.session.binary_frame(),
            rules,
            &sim.interner,
            self.owner_id,
            &target,
            terrain,
            Some(&sim.house_alliances),
            &crate::sim::combat::line_of_fire::LineOfFireInputs {
                overlay_grid: sim.overlay_grid.as_ref(),
                overlay_registry: self.context.registry(),
                alliances: Some(&sim.house_alliances),
                buildings: Some(crate::sim::combat::line_of_fire::CellBuildings::of(
                    &sim.substrate.occupancy,
                    &sim.substrate.entities,
                )),
            },
        )
    }

    fn child_ammo(&self, child: u64) -> i32 {
        self.sim
            .substrate
            .entities
            .get(child)
            .and_then(|c| c.ammo())
            .map(|a| a.current())

            .unwrap_or(i32::MAX)
    }

    fn child_missile_spawn(&self, child: u64) -> bool {
        self.child_type(child)
            .is_some_and(|kind| kind.missile_spawn)
    }

    fn child_health(&self, child: u64) -> i32 {
        self.sim
            .substrate
            .entities
            .get(child)
            .map_or(0, |child| child.health.current())
    }

    fn child_tracked(&self, child: u64) -> bool {
        self.sim.kamikaze.contains(child)
    }

    fn child_cell(&self, child: u64) -> (i32, i32) {
        self.sim
            .substrate
            .entities
            .get(child)
            .map_or((-2, -2), |child| {
                (
                    i32::from(child.position.rx()),
                    i32::from(child.position.ry()),
                )
            })
    }

    fn child_height_over_owner(&self, child: u64) -> i32 {
        let terrain = self.sim.resolved_terrain.as_ref();
        let location_z = |id| {
            self.sim.substrate.entities.get(id).map(|object| {
                crate::sim::movement::ground_pose::object_world_z_leptons(object, terrain)
            })
        };

        location_z(child)
            .zip(location_z(self.owner_id))
            .map_or(0, |(child, owner)| child.wrapping_sub(owner))
    }

    fn launch(&mut self, child: u64, burst_parity: Option<i32>) {
        let rules = self.context.rules();
        let frame = self.sim.session.binary_frame();
        let Some(owner) = self.sim.substrate.entities.get(self.owner_id) else {
            return;
        };
        let owner_position = owner.position;

        let launch_dir = owner.body_facing_dir(frame);
        let Some(launch) = launch_coordinate(
            &self.sim.substrate.entities,
            &self.sim.interner,
            &self.sim.terrain_objects,
            self.sim.resolved_terrain.as_ref(),
            self.sim.session.binary_frame(),
            rules,
            self.owner_id,
            burst_parity,
        ) else {
            return;
        };

        let Some(mut requested) = self
            .sim
            .substrate
            .entities
            .get(child)
            .map(|child| child.position)
        else {
            return;
        };
        requested.put_location(launch);
        requested.copy_level_from(&owner_position);
        let context = self
            .context
            .reborrow()
            .with_unlimbo_facing(Some(launch_dir));
        let Some((position, placement)) = unlimbo_class_entry(
            self.sim.playfield_bounds(),
            self.sim.object_placement_scope_depth(),
            &self.sim.substrate.occupancy,
            &self.sim.substrate.raw_cell_occupation,
            &mut self.sim.substrate.entities,
            &self.sim.interner,
            &self.sim.terrain_objects,
            &self.sim.session,
            &self.sim.debug_tools,
            &mut self.sim.scenario_rng,
            &self.sim.fog,
            &self.sim.house_alliances,
            &self.sim.team_script_vm,
            &self.sim.houses,
            self.sim.path_grid.as_deref(),
            self.sim.resolved_terrain.as_ref(),
            self.sim.overlay_grid.as_ref(),
            &self.sim.ares_firestorm,
            child,
            requested,
            PlacementEvidence::EvaluateMark,
            rules,
        ) else {
            return;
        };
        let _ = self.sim.try_reveal_entity_with_context(
            child,
            RevealRequest {
                position,
                placement,
                logic_eligible: true,
            },
            context,
        );
    }

    fn reset_owner_burst(&mut self) {
        if let Some(owner) = self.sim.substrate.entities.get_mut(self.owner_id) {
            owner.seldom.weapon_burst.reset();
        }
    }

    fn takeoff_anim(&mut self, child: u64) {

        let rules = self.context.rules();
        let Some((location, type_ref)) = self.sim.substrate.entities.get(child).map(|child| {
            (
                crate::sim::movement::ground_pose::position_world_coord(&child.position),
                child.type_ref(),
            )
        }) else {
            return;
        };
        let Some(anim) = rules
            .rocket_type_ext(self.sim.interner.resolve(type_ref))
            .takeoff_anim
        else {
            return;
        };
        spawn_named_anim(
            self.sim.object_placement_scope_depth(),
            &mut self.sim.substrate,
            &mut self.sim.interner,
            &mut self.sim.terrain_objects,
            &self.sim.ore_growth_config,
            &mut self.sim.ore_growth_state,
            &self.sim.session,
            &mut self.sim.scenario_rng,
            &mut self.sim.native_unique_ids,
            &mut self.sim.lifecycle_test_events,
            &mut self.sim.sound_events,
            &mut self.sim.projectiles,
            &mut self.sim.waves,
            &mut self.sim.resolved_terrain,
            &self.sim.shared_cell_dummy,
            &mut self.sim.overlay_grid,
            &mut self.sim.smudge_grid,
            &mut self.sim.dirty_cells,
            &mut self.sim.alpha_shapes,
            rules,
            anim,
            crate::sim::anim_class::AnimWorldCoord {
                x: location.x,
                y: location.y,
                z: location.z,
            },
            2,
            crate::sim::movement::rocket_movement::PUFF_DRAW_FLAGS,
            -10,
        );
    }

    fn set_destination(&mut self, child: u64, destination: SpawnDestination) {
        let rules = self.context.rules();
        let destination = match destination {

            SpawnDestination::Target(target) => {
                target.map(crate::sim::components::NavTargetRef::from)
            }
            SpawnDestination::Adjacent(direction) => {
                let Some(owner) = self.sim.substrate.entities.get(self.owner_id) else {
                    return;
                };
                let (rx, ry) = adjacent_cell(owner.position.rx(), owner.position.ry(), direction);
                Some(crate::sim::components::NavTargetRef::cell(rx, ry))
            }

            SpawnDestination::Owner => Some(TargetKind::Entity(self.owner_id).into()),
        };
        self.sim
            .assign_aircraft_destination(child, destination, rules, self.context.effects());
    }

    fn queue_mission(&mut self, child: u64, mission: MissionType) {
        let _ = self.sim.mission_queue_exact(
            child,
            crate::sim::mission::MissionId::from_known(mission),
            0,
            self.sim.session.binary_frame(),
            &crate::sim::mission::authority::LiveReadyInputProvider {
                rules: self.context.rules(),
            },
        );
    }

    fn assign_target(&mut self, child: u64, target: Option<TargetKind>) {
        let _ = self.sim.assign_target_represented(
            child,
            target,
            self.context.rules(),
            &mut FrameEffects::default(),
        );
    }

    fn limbo(&mut self, child: u64) {

        let in_limbo = self
            .sim
            .substrate
            .entities
            .get(child)
            .is_none_or(|child| child.lifecycle.in_limbo());
        if !in_limbo {
            self.sim
                .techno_limbo_with_context(child, self.context.reborrow());
        }
    }

    fn refill(&mut self, child: u64) {
        let Some(strength) = self.child_type(child).map(|kind| kind.strength) else {
            return;
        };
        if let Some(child) = self.sim.substrate.entities.get_mut(child) {
            child.health.set(strength);
            child.estimated_health.reset(strength);
            if let Some(ammo) = child.ammo_mut() {
                ammo.refill();
            }
        }
    }

    fn create_child(&mut self) -> Option<u64> {
        let rules = self.context.rules();
        let spawn_type = self.manager().spawn_type;
        let owner = self.sim.substrate.entities.get(self.owner_id)?;
        let house = owner.owner();
        let (rx, ry, z) = (owner.position.rx(), owner.position.ry(), owner.position.z());
        let facing = owner.body_facing_byte(self.sim.session.binary_frame());
        let object = rules.object_in_category(
            crate::rules::object_type::ObjectCategory::Aircraft,
            self.sim.interner.resolve(spawn_type),
        )?;
        self.sim.construct_resolved_object_limbo_at_height(
            object,
            house,
            rx,
            ry,
            facing,
            z,
            rules,
            self.context.effects(),
        )
    }

    fn adopt(&mut self, child: u64) {
        if let Some(entity) = self.sim.substrate.entities.get_mut(child) {

            let _ = entity.note_names();
            entity.seldom.spawn_owner_id.owner = Some(self.owner_id);
        }
    }

    fn uninit(&mut self, child: u64) {
        self.sim.uninit_with_context(child, self.context.reborrow());
    }

    fn push(&mut self, child: u64, target: Option<TargetKind>) {
        self.sim
            .kamikaze_push(child, target, self.context.rules(), self.context.effects());
    }

    fn restart_kamikaze(&mut self) {
        Simulation::kamikaze_restart_after_push(&self.sim.session, &mut self.sim.kamikaze);
    }

    fn kamikaze_remove(&mut self, child: u64) {
        self.sim.kamikaze.remove(child);
    }
}

fn adjacent_cell(rx: u16, ry: u16, direction: u8) -> (u16, u16) {
    let (dx, dy) = DIRECTION_DELTAS[(direction & 7) as usize];
    (
        (rx as i32 + dx).max(0) as u16,
        (ry as i32 + dy).max(0) as u16,
    )
}

fn launch_coordinate(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    owner_id: u64,
    burst_parity: Option<i32>,
) -> Option<crate::sim::components::DriveCoord> {
    use crate::sim::combat::fire_coord;

    let spawn_type = entities
        .get(owner_id)
        .and_then(|owner| owner.spawn_manager())?
        .spawn_type;
    let owner = entities.get(owner_id)?;
    let obj = interner.object_type(owner.type_ref(), rules)?;
    let weapon = crate::sim::combat::combat_weapon::primary_for_tier(obj, owner.veterancy.rank())
        .and_then(|id| rules.weapon(id));
    let burst = burst_parity.unwrap_or_else(|| owner.seldom.weapon_burst.index());
    let base = if burst == 0 {
        Default::default()
    } else {
        fire_coord::firer_art(rules, obj)
            .map_or_else(Default::default, |art| art.second_spawn_offset)
    };
    let fire = fire_coord::fire_coordinate(
        entities,
        interner,
        terrain_objects,
        terrain,
        binary_frame,
        rules,
        &fire_coord::FireSource::of_entity(owner),
        obj,
        if weapon.is_some_and(|weapon| weapon.spawner) {
            0
        } else {
            1
        },
        (burst & 1) as u8,
        base,
    );
    let mut coord = crate::sim::components::DriveCoord {
        x: fire.coord.x,
        y: fire.coord.y,
        z: fire.coord.z.wrapping_add(LAUNCH_Z_LIFT_LEPTONS),
    };
    if cmisl_pool(interner, rules, spawn_type) {
        coord.x = coord.x.wrapping_sub(CMISL_LAUNCH_OFFSET_LEPTONS[0]);
        coord.y = coord.y.wrapping_sub(CMISL_LAUNCH_OFFSET_LEPTONS[1]);
    }
    Some(coord)
}

fn cmisl_pool(
    interner: &crate::sim::intern::StringInterner,
    rules: &RuleSet,
    spawn_type: InternedId,
) -> bool {
    interner
        .resolve(spawn_type)
        .eq_ignore_ascii_case(&rules.missile_spawn.cmisl.type_name)
}
