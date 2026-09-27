mod state;
pub use state::ProductionState;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::hash::{Hash, Hasher};

use crate::rules::object_type::{BuildCategory, FactoryType, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::economy::Economy;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_tracking::FactorySlot;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::power_system::PowerStates;
use crate::sim::production::production_tech::production_category_for_object;
use crate::sim::production::production_types::ProductionCategory;
use crate::sim::timer::CdTimer;
use crate::sim::world::entity_object_type;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};

pub const PRODUCTION_STEPS: u16 = 54;

pub const STEP_RATE_MIN: u16 = 1;
pub const STEP_RATE_MAX: u16 = 255;

#[cfg(any(test, feature = "test-support"))]
fn remaining_balance_after(cost: i32, progress: u16) -> i32 {
    let mut balance = cost.max(0);
    let steps = progress.min(PRODUCTION_STEPS);
    for value in 1..=steps {
        let steps_left = PRODUCTION_STEPS - value;
        let charge = if steps_left == 0 {
            balance
        } else {
            balance / (steps_left as i32)
        };
        balance -= charge;
    }
    balance
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PendingObject {
    pub type_id: InternedId,
    pub entity_id: Option<u64>,

    #[serde(default)]
    pub completion_accounted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct QueueEntry {
    pub type_id: InternedId,

    pub enqueue_order: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Factory {
    owner: InternedId,
    category: ProductionCategory,

    progress: u16,

    step_rate_frames: u16,

    step_timer: CdTimer,

    balance: i32,

    object: Option<PendingObject>,

    on_hold: bool,

    suspended: bool,

    auto_resume_blocked: bool,

    queue: VecDeque<QueueEntry>,

    insertion_seq: u64,

    #[serde(default)]
    changed: bool,
}

impl Default for Factory {
    fn default() -> Self {
        Self {
            owner: Default::default(),
            category: Default::default(),
            progress: 0,
            step_rate_frames: 0,
            step_timer: Default::default(),
            balance: 0,
            object: None,
            on_hold: false,
            suspended: false,
            auto_resume_blocked: true,
            queue: Default::default(),
            insertion_seq: 0,
            changed: false,
        }
    }
}

impl Factory {

    pub fn owner(&self) -> InternedId {
        self.owner
    }

    pub fn category(&self) -> ProductionCategory {
        self.category
    }

    pub fn progress(&self) -> u16 {
        self.progress
    }

    pub fn step_rate_frames(&self) -> u16 {
        self.step_rate_frames
    }

    pub fn step_timer(&self) -> &CdTimer {
        &self.step_timer
    }

    pub fn balance(&self) -> i32 {
        self.balance
    }

    pub fn object(&self) -> Option<&PendingObject> {
        self.object.as_ref()
    }

    pub fn on_hold(&self) -> bool {
        self.on_hold
    }

    pub fn suspended(&self) -> bool {
        self.suspended
    }

    pub fn queue(&self) -> &VecDeque<QueueEntry> {
        &self.queue
    }

    pub fn insertion_seq(&self) -> u64 {
        self.insertion_seq
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_owner_for_test(&mut self, value: InternedId) {
        self.owner = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_category_for_test(&mut self, value: ProductionCategory) {
        self.category = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_object_for_test(&mut self, value: Option<PendingObject>) {
        self.object = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_balance_for_test(&mut self, value: i32) {
        self.balance = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_on_hold_for_test(&mut self, value: bool) {
        self.on_hold = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_progress_for_test(&mut self, value: u16) {
        self.progress = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_step_rate_frames_for_test(&mut self, value: u16) {
        self.step_rate_frames = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_step_timer_for_test(&mut self, value: CdTimer) {
        self.step_timer = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_suspended_for_test(&mut self, value: bool) {
        self.suspended = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn object_mut_for_test(&mut self) -> &mut Option<PendingObject> {
        &mut self.object
    }

    pub(crate) fn hash_state(&self, hasher: &mut impl Hasher) {
        self.owner.hash(hasher);
        (self.category as u8).hash(hasher);
        self.insertion_seq.hash(hasher);
        self.progress.hash(hasher);
        self.step_rate_frames.hash(hasher);
        self.step_timer.start_frame().hash(hasher);
        self.step_timer.duration().hash(hasher);
        self.balance.hash(hasher);
        match &self.object {
            Some(object) => {
                1u8.hash(hasher);
                object.type_id.hash(hasher);
                match object.entity_id {
                    Some(entity) => {
                        1u8.hash(hasher);
                        entity.hash(hasher);
                    }
                    None => 0u8.hash(hasher),
                }
            }
            None => 0u8.hash(hasher),
        }
        self.on_hold.hash(hasher);
        self.suspended.hash(hasher);
        self.auto_resume_blocked.hash(hasher);
        (self.queue.len() as u64).hash(hasher);
        for entry in &self.queue {
            entry.type_id.hash(hasher);
            entry.enqueue_order.hash(hasher);
        }
    }

    pub(super) fn view(&self) -> FactoryView<'_> {
        FactoryView {
            construction_order: self.insertion_seq,
            step_rate_frames: self.step_rate_frames,
            progress: self.progress,
            on_hold: self.on_hold,
            suspended: self.suspended,
            object: self.object.as_ref(),
            queue: &self.queue,
        }
    }

    fn set_rate(&mut self, time_to_build: i32) {
        self.step_rate_frames = build_step_rate(time_to_build);
    }

    fn resume(
        &mut self,
        time_to_build: i32,
        frame: u32,
        held_start: bool,
        available_money: i32,
    ) -> bool {
        if self.object.is_none() || !self.suspended || self.progress == PRODUCTION_STEPS {
            return false;
        }
        self.suspended = false;
        self.set_rate(time_to_build);
        self.step_timer = CdTimer::started(frame as i32, i32::from(self.step_rate_frames));

        let charge = self.balance / (i32::from(PRODUCTION_STEPS) - i32::from(self.progress));
        if available_money < charge {
            return false;
        }
        self.auto_resume_blocked = true;
        if held_start {
            self.suspend(true, frame);
        }
        true
    }

    fn suspend(&mut self, user: bool, frame: u32) -> bool {
        if self.suspended {
            return false;
        }
        self.auto_resume_blocked = user;
        self.suspended = true;
        self.step_rate_frames = 0;
        self.step_timer = CdTimer::started(frame as i32, 0);
        true
    }

    pub fn advance_one_step(&mut self, economy: &mut Economy) -> StepOutcome {

        if self.object.is_none() || self.suspended || self.on_hold {
            return StepOutcome::Idle;
        }

        if self.progress >= PRODUCTION_STEPS {
            return StepOutcome::Idle;
        }

        self.progress += 1;

        self.changed = true;
        let steps_left = PRODUCTION_STEPS - self.progress;

        let charge = if steps_left == 0 {
            self.balance
        } else {
            self.balance / (steps_left as i32)
        };

        if economy.available_money() < charge {
            self.progress -= 1;
            self.on_hold = true;
            return StepOutcome::Stalled;
        }

        self.on_hold = false;
        economy.spend_money(charge);
        self.balance -= charge;

        if self.progress >= PRODUCTION_STEPS {
            debug_assert_eq!(
                self.balance, 0,
                "the steps_left==1 step must have zeroed the balance"
            );
            self.balance = 0;
            self.suspended = true;

            return StepOutcome::Completed;
        }

        StepOutcome::Stepped
    }

    fn pending_abandonment(&self) -> Option<AbandonedObject> {
        let object = self.object.as_ref()?;
        Some(AbandonedObject {
            type_id: object.type_id,
            balance: self.balance,
            entity_id: object.entity_id,
        })
    }

    fn abandon_production(&mut self, frame: u32) -> Option<AbandonedObject> {
        let abandoned = self.pending_abandonment()?;
        self.balance = 0;
        self.step_rate_frames = 0;
        self.step_timer.start(frame as i32, 0);
        self.progress = 0;
        self.suspended = true;
        self.changed = true;
        Some(abandoned)
    }

    pub(crate) fn start_next_queued(&mut self) -> Option<InternedId> {
        if self.object.is_some() || (self.step_rate_frames != 0 && !self.suspended) {
            return None;
        }
        self.queue.pop_front().map(|entry| entry.type_id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeToBuildInputs {

    pub cost: i32,

    pub build_speed: NativeF64Bits,

    pub country_multiplier: NativeF32Bits,

    pub build_time_multiplier: NativeF32Bits,

    pub power_output: i32,
    pub power_drain: i32,

    pub low_power_penalty: NativeF32Bits,
    pub min_low_power_speed: NativeF32Bits,
    pub max_low_power_speed: NativeF32Bits,

    pub factory_count: i32,

    pub multiple_factory: NativeF32Bits,

    pub wall: bool,
    pub wall_coefficient: NativeF64Bits,
}

const BUILD_TIME_SCALE: NativeF64Bits = NativeF64Bits::from_bits(0x3FEC_CCCC_CCCC_CCCD);

const LOW_POWER_SPEED_FLOOR: NativeF32Bits = NativeF32Bits::from_bits(0x3C23_D70A);

pub fn type_base_build_time(cost: i32, build_speed: NativeF64Bits) -> i32 {
    use crate::util::native_x87::MaskedX87Chop53 as X87;

    X87::ftol_i32_low_masked(X87::mul(
        X87::mul(X87::load_i32(cost), X87::load_f64(build_speed)),
        X87::load_f64(BUILD_TIME_SCALE),
    ))
}

pub fn ares_type_build_time(cost: i32, build_speed: NativeF64Bits) -> i32 {
    use crate::util::native_x87::MaskedX87Chop53 as X87;

    X87::ftol_i32_low_masked(X87::mul(
        X87::div(
            X87::mul(X87::load_f64(build_speed), X87::load_i32(cost)),
            X87::load_f64(NativeF64Bits::from_bits(0x408F_4000_0000_0000)),
        ),
        X87::load_f64(NativeF64Bits::from_bits(0x408C_2000_0000_0000)),
    ))
}

pub fn type_build_time(
    obj: &ObjectType,
    rules: &RuleSet,
) -> i32 {
    let build_speed = rules.production.build_speed;
    if rules.ares_form() {
        let ext = obj.ares_production();
        ares_type_build_time(
            ext.build_time_cost().unwrap_or(obj.cost),
            ext.build_time_speed().unwrap_or(build_speed),
        )
    } else {
        type_base_build_time(obj.cost, build_speed)
    }
}

pub(crate) const fn factory_kind_bit(category: ProductionCategory) -> u8 {
    1 << match category {
        ProductionCategory::Building => 0,
        ProductionCategory::Defense => 1,
        ProductionCategory::Infantry => 2,
        ProductionCategory::Vehicle => 3,
        ProductionCategory::Ship => 4,
        ProductionCategory::Aircraft => 5,
    }
}

pub(crate) const ALL_FACTORY_KINDS: u8 = 0b11_1111;

fn build_step_rate(time_to_build: i32) -> u16 {
    let per_step = time_to_build / i32::from(PRODUCTION_STEPS);
    per_step.clamp(i32::from(STEP_RATE_MIN), i32::from(STEP_RATE_MAX)) as u16
}

pub fn time_to_build(inputs: &TimeToBuildInputs) -> i32 {
    use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering as Order};

    let base = type_base_build_time(inputs.cost, inputs.build_speed);

    let mut time = X87::ftol_i32_low_masked(X87::mul(
        X87::load_f32(inputs.country_multiplier),
        X87::load_i32(base),
    ));

    time = X87::ftol_i32_low_masked(X87::mul(
        X87::load_i32(time),
        X87::load_f32(inputs.build_time_multiplier),
    ));

    let ratio = X87::load_f32(X87::store_f32_masked_chop(
        crate::sim::power_system::native_power_ratio(inputs.power_output, inputs.power_drain),
    ));
    let one = X87::load_f32(NativeF32Bits::ONE);
    let mut speed = X87::sub(
        one,
        X87::mul(
            X87::sub(one, ratio),
            X87::load_f32(inputs.low_power_penalty),
        ),
    );
    let min_speed = X87::load_f32(inputs.min_low_power_speed);
    if X87::compare(speed, min_speed) != Order::Greater {
        speed = min_speed;
    }

    if matches!(X87::compare(ratio, one), Order::Less | Order::Unordered) {
        let max_speed = X87::load_f32(inputs.max_low_power_speed);
        if !matches!(
            X87::compare(speed, max_speed),
            Order::Less | Order::Unordered
        ) {
            speed = max_speed;
        }
    }
    if matches!(
        X87::compare(speed, X87::load_f32(NativeF32Bits::POSITIVE_ZERO)),
        Order::Equal | Order::Unordered
    ) {
        speed = X87::load_f32(LOW_POWER_SPEED_FLOOR);
    }
    time = X87::ftol_i32_low_masked(X87::div(X87::load_i32(time), speed));

    let multiple_factory = X87::load_f32(inputs.multiple_factory);
    if X87::compare(
        multiple_factory,
        X87::load_f32(NativeF32Bits::POSITIVE_ZERO),
    ) == Order::Greater
    {
        for _ in 0..inputs.factory_count.wrapping_sub(1).max(0) {
            time = X87::ftol_i32_low_masked(X87::mul(X87::load_i32(time), multiple_factory));
        }
    }

    if inputs.wall {
        time = X87::ftol_i32_low_masked(X87::mul(
            X87::load_i32(time),
            X87::load_f64(inputs.wall_coefficient),
        ));
    }
    time
}

pub fn ares_time_to_build(
    inputs: &TimeToBuildInputs,
    ext: &crate::rules::ares_production::ProductionTypeRules,
) -> i32 {
    use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering as Order};

    let base = ares_type_build_time(
        ext.build_time_cost().unwrap_or(inputs.cost),
        ext.build_time_speed().unwrap_or(inputs.build_speed),
    );
    let mut time = X87::ftol_i32_low_masked(X87::mul(
        X87::load_f32(inputs.country_multiplier),
        X87::load_i32(base),
    ));
    time = X87::ftol_i32_low_masked(X87::mul(
        X87::load_f32(inputs.build_time_multiplier),
        X87::load_f32(X87::store_f32_masked_chop(X87::load_i32(time))),
    ));
    let power =
        crate::sim::power_system::native_power_ratio(inputs.power_output, inputs.power_drain);
    let read = |value: Option<NativeF64Bits>, general: NativeF32Bits| {
        value.map_or_else(|| X87::load_f32(general), X87::load_f64)
    };
    let penalty = read(ext.build_time_low_power_penalty(), inputs.low_power_penalty);
    let min_speed = read(ext.build_time_min_low_power(), inputs.min_low_power_speed);
    let max_speed = read(ext.build_time_max_low_power(), inputs.max_low_power_speed);
    let one = X87::load_f64(NativeF64Bits::ONE);
    let mut speed = X87::sub(one, X87::mul(X87::sub(one, power), penalty));

    if X87::compare(min_speed, speed) == Order::Greater {
        speed = min_speed;
    }
    if X87::compare(one, power) == Order::Greater
        && X87::compare(speed, max_speed) == Order::Greater
    {
        speed = max_speed;
    }
    let floor = X87::load_f64(NativeF64Bits::from_bits(0x3F84_7AE1_47AE_147B));
    if X87::compare(floor, speed) == Order::Greater {
        speed = floor;
    }
    time = X87::ftol_i32_low_masked(X87::div(X87::load_i32(time), speed));
    let multiple_factory = read(ext.build_time_multiple_factory(), inputs.multiple_factory);
    if X87::compare(
        multiple_factory,
        X87::load_f64(NativeF64Bits::POSITIVE_ZERO),
    ) == Order::Greater
    {
        for _ in 0..inputs.factory_count.wrapping_sub(1).max(0) {
            time = X87::ftol_i32_low_masked(X87::mul(X87::load_i32(time), multiple_factory));
        }
    }
    if inputs.wall {
        time = X87::ftol_i32_low_masked(X87::mul(
            X87::load_i32(time),
            X87::load_f64(inputs.wall_coefficient),
        ));
    }
    time
}

pub(super) fn object_time_to_build(
    interner: &StringInterner,
    houses: &crate::sim::houses::Houses,
    power_states: &PowerStates,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
) -> i32 {
    let inputs = time_to_build_inputs(interner, houses, power_states, rules, owner, obj);
    if rules.ares_form() {
        ares_time_to_build(&inputs, obj.ares_production())
    } else {
        time_to_build(&inputs)
    }
}

pub(super) fn time_to_build_inputs(
    interner: &StringInterner,
    houses: &crate::sim::houses::Houses,
    power_states: &PowerStates,
    rules: &RuleSet,
    owner: InternedId,
    obj: &ObjectType,
) -> TimeToBuildInputs {
    let country_multiplier = houses.get(&owner).map_or(NativeF32Bits::ONE, |house| {
        rules.country_build_time_mult_for_type(interner.resolve(house.house_type_id()), obj)
    });
    let (power_output, power_drain) = power_states
        .get(&owner)
        .map_or((0, 0), |power| power.effective_totals());
    let slot = FactorySlot::of(FactoryType::for_category(obj.category), obj.naval);
    let factory_count = houses
        .get(&owner)
        .map_or(0, |house| house.tracking().factory_count(slot));
    TimeToBuildInputs {
        cost: obj.cost,
        build_speed: rules.production.build_speed,
        country_multiplier,
        build_time_multiplier: obj.build_time_multiplier,
        power_output,
        power_drain,
        low_power_penalty: rules.production.low_power_penalty_modifier,
        min_low_power_speed: rules.production.min_low_power_production_speed,
        max_low_power_speed: rules.production.max_low_power_production_speed,
        factory_count,
        multiple_factory: rules.production.multiple_factory,
        wall: obj.wall_build_speed_applies(),
        wall_coefficient: rules.production.wall_build_speed_coefficient,
    }
}

pub(super) fn held_time_to_build(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &crate::sim::houses::Houses,
    power_states: &PowerStates,
    rules: &RuleSet,
    held: &PendingObject,
) -> i32 {
    held.entity_id
        .and_then(|id| entities.get(id))
        .and_then(|entity| {
            entity_object_type(interner, entity, rules).map(|object| {
                object_time_to_build(
                    interner,
                    houses,
                    power_states,
                    rules,
                    entity.owner(),
                    object,
                )
            })
        })
        .unwrap_or(0)
}

pub fn category_for_object(obj: &ObjectType) -> ProductionCategory {
    production_category_for_object(obj)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepOutcome {
    Idle,
    Stepped,
    Stalled,
    Completed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AbandonedObject {
    pub type_id: InternedId,
    pub balance: i32,
    pub entity_id: Option<u64>,
}

fn seeded_balance(cost: i32) -> i32 {
    cost.max(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelOutcome {

    NoMatch,

    QueuedRemoved,

    AdmittedEmpty,

    AbandonedActive(AbandonedObject),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EnqueueOutcome {

    Started,

    Queued,

    AppendRefused,
}

pub struct FactoryView<'a> {
    construction_order: u64,
    step_rate_frames: u16,
    pub progress: u16,
    pub on_hold: bool,
    pub suspended: bool,
    pub object: Option<&'a PendingObject>,
    pub queue: &'a VecDeque<QueueEntry>,
}

impl<'a> FactoryView<'a> {
    pub fn construction_order(&self) -> u64 {
        self.construction_order
    }

    pub fn build_step_rate(&self, sim: &crate::sim::world::Simulation, rules: &RuleSet) -> u16 {
        let duration = self.object.map_or(0, |held| {
            held_time_to_build(
                &sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                &sim.power_states,
                rules,
                held,
            )
        });
        build_step_rate(duration)
    }

    pub fn is_running(&self) -> bool {
        self.step_rate_frames != 0 && !self.suspended
    }

    pub fn cameo_state(&self) -> super::BuildQueueState {
        if self.is_running() {
            super::BuildQueueState::Building
        } else if self.complete_object().is_some() {
            super::BuildQueueState::Done
        } else {
            super::BuildQueueState::Paused
        }
    }

    pub fn complete_object(&self) -> Option<&'a PendingObject> {
        self.object.filter(|_| self.progress == PRODUCTION_STEPS)
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum FactoryHolder {
    House(InternedId, ProductionCategory),
    Building(u64),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(from = "SavedFactoryRegistry")]
pub struct FactoryRegistry {
    factories: BTreeMap<FactoryHolder, Factory>,

    #[serde(skip)]
    construction_order: BTreeSet<(u64, FactoryHolder)>,
}

#[derive(serde::Deserialize)]
#[serde(rename = "FactoryRegistry")]
struct SavedFactoryRegistry {
    factories: BTreeMap<FactoryHolder, Factory>,
}

impl From<SavedFactoryRegistry> for FactoryRegistry {
    fn from(saved: SavedFactoryRegistry) -> Self {
        let mut registry = Self::default();
        for (holder, factory) in saved.factories {
            registry.insert(holder, factory);
        }
        registry
    }
}

pub(super) struct FactoryEdit<'a> {
    registry: &'a mut FactoryRegistry,
}

impl FactoryRegistry {
    fn edit(&mut self) -> FactoryEdit<'_> {
        FactoryEdit { registry: self }
    }

    fn insert(&mut self, holder: FactoryHolder, factory: Factory) {
        let order = factory.insertion_seq;
        if let Some(replaced) = self.factories.insert(holder, factory) {
            self.construction_order
                .remove(&(replaced.insertion_seq, holder));
        }
        self.construction_order.insert((order, holder));
    }

    fn remove(&mut self, holder: FactoryHolder) -> Option<Factory> {
        let factory = self.factories.remove(&holder)?;
        self.construction_order
            .remove(&(factory.insertion_seq, holder));
        Some(factory)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(super) fn create_building_factory_for_test(
        &mut self,
        building: u64,
        owner: InternedId,
        category: ProductionCategory,
        type_id: InternedId,
        order: u64,
        cost: i32,
    ) {
        self.create_building_factory(building, owner, category, type_id, order, cost);
    }

    pub(super) fn keyed_factories(&self) -> impl Iterator<Item = (&FactoryHolder, &Factory)> {
        self.factories.iter()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_enqueue_kernel(
        &mut self,
        owner: InternedId,
        category: ProductionCategory,
        type_id: InternedId,
        enqueue_order: u64,
        cost: i32,
    ) -> bool {
        self.enqueue(
            owner,
            category,
            type_id,
            enqueue_order,
            cost,
            i32::MAX,
            false,
            false,
        ) == EnqueueOutcome::Started
    }

    pub fn view(&self, owner: InternedId, category: ProductionCategory) -> Option<FactoryView<'_>> {
        self.factories
            .get(&FactoryHolder::House(owner, category))
            .map(Factory::view)
    }

    pub(crate) fn owner_view(
        &self,
        owner: InternedId,
        category: ProductionCategory,
    ) -> Option<FactoryView<'_>> {
        self.view(owner, category).or_else(|| {
            self.holders_insertion_ordered()
                .find(|(holder, factory)| {
                    matches!(holder, FactoryHolder::Building(_))
                        && factory.owner() == owner
                        && factory.category() == category
                })
                .map(|(_, factory)| factory.view())
        })
    }

    fn pointer_expired(&mut self, entity_id: u64) -> bool {
        let mut held = false;
        for factory in self.factories.values_mut() {
            if factory
                .object
                .as_ref()
                .is_some_and(|object| object.entity_id == Some(entity_id))
            {
                held = true;
                factory.object = None;
            }
        }
        held
    }

    pub(crate) fn count_total(
        &self,
        owner: InternedId,
        category: ProductionCategory,
        type_id: InternedId,
    ) -> i32 {
        self.factories
            .get(&FactoryHolder::House(owner, category))
            .map_or(0, |f| {
                let object = f.object.as_ref().is_some_and(|o| o.type_id == type_id);
                let queued = f.queue.iter().filter(|e| e.type_id == type_id).count();
                i32::from(object).wrapping_add(queued as i32)
            })
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.factories.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.factories.is_empty()
    }

    pub fn iter_insertion_ordered(&self) -> Vec<&Factory> {
        self.holders_insertion_ordered().map(|(_, f)| f).collect()
    }

    pub(crate) fn holders_insertion_ordered(
        &self,
    ) -> impl DoubleEndedIterator<Item = (FactoryHolder, &Factory)> {
        debug_assert_eq!(self.construction_order.len(), self.factories.len());
        self.construction_order
            .iter()
            .filter_map(|&(_, holder)| Some((holder, self.factories.get(&holder)?)))
    }

    pub(super) fn house_build_types(
        &self,
        owner: InternedId,
    ) -> impl Iterator<Item = (ProductionCategory, impl Iterator<Item = InternedId>)> {
        self.holders_insertion_ordered()
            .filter_map(move |(holder, f)| {
                (matches!(holder, FactoryHolder::House(..)) && f.owner == owner).then_some(f)
            })
            .map(|f| {
                let types = move || {
                    let held = f.object.iter().map(|o| o.type_id);
                    held.chain(f.queue.iter().map(|e| e.type_id))
                };
                let first_listings = types()
                    .enumerate()
                    .filter(move |&(index, type_id)| !types().take(index).any(|t| t == type_id))
                    .map(|(_, type_id)| type_id);
                (f.category, first_listings)
            })
    }

    pub(super) fn factory(&self, holder: FactoryHolder) -> Option<&Factory> {
        self.factories.get(&holder)
    }

    pub(crate) fn is_building(&self, entity: u64) -> bool {
        self.factories.values().any(|factory| {
            factory
                .object
                .as_ref()
                .is_some_and(|object| object.entity_id == Some(entity))
                && factory.view().is_running()
        })
    }

    pub fn building_factory(&self, building: u64) -> Option<&Factory> {
        self.factories.get(&FactoryHolder::Building(building))
    }

    fn create_building_factory(
        &mut self,
        building: u64,
        owner: InternedId,
        category: ProductionCategory,
        type_id: InternedId,
        insertion_seq: u64,
        cost: i32,
    ) {
        self.insert(
            FactoryHolder::Building(building),
            Factory {
                owner,
                category,
                balance: seeded_balance(cost),
                object: Some(PendingObject {
                    type_id,
                    entity_id: None,
                    completion_accounted: false,
                }),
                insertion_seq,
                changed: true,
                suspended: true,
                ..Factory::default()
            },
        );
    }

    pub(super) fn pending_abandonment(&self, holder: FactoryHolder) -> Option<AbandonedObject> {
        self.factories.get(&holder)?.pending_abandonment()
    }

    pub(super) fn owner_holders_last_first(&self, owner: InternedId) -> Vec<FactoryHolder> {
        self.holders_insertion_ordered()
            .rev()
            .filter(|(_, factory)| factory.owner == owner)
            .map(|(holder, _)| holder)
            .collect()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_first_mut(&mut self) -> Option<&mut Factory> {
        self.factories.values_mut().min_by_key(|f| f.insertion_seq)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_factory_mut(
        &mut self,
        owner: InternedId,
        category: ProductionCategory,
    ) -> Option<&mut Factory> {
        self.factories
            .get_mut(&FactoryHolder::House(owner, category))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn test_building_factory_mut(&mut self, building: u64) -> Option<&mut Factory> {
        self.factories.get_mut(&FactoryHolder::Building(building))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_arm_ready(&mut self, owner: InternedId, category: ProductionCategory) -> bool {
        match self
            .factories
            .get_mut(&FactoryHolder::House(owner, category))
        {
            Some(f) if f.object.is_some() => {
                f.progress = PRODUCTION_STEPS;
                f.balance = 0;
                f.suspended = true;
                f.changed = true;
                true
            }
            _ => false,
        }
    }

    fn enqueue(
        &mut self,
        owner: InternedId,
        category: ProductionCategory,
        type_id: InternedId,
        enqueue_order: u64,
        cost: i32,
        max_queued: i32,
        at_build_limit: bool,
        force: bool,
    ) -> EnqueueOutcome {
        let holder = FactoryHolder::House(owner, category);
        if let Some(f) = self.factories.get_mut(&holder) {
            let idle = f.object.is_none()
                && (force || (f.queue.is_empty() && (f.step_rate_frames == 0 || f.suspended)));

            if idle && at_build_limit {
                return EnqueueOutcome::AppendRefused;
            }
            if !idle {
                if i32::try_from(f.queue.len()).unwrap_or(i32::MAX) >= max_queued || at_build_limit
                {
                    return EnqueueOutcome::AppendRefused;
                }
                f.queue.push_back(QueueEntry {
                    type_id,
                    enqueue_order,
                });
                return EnqueueOutcome::Queued;
            }

            f.progress = 0;
            f.step_rate_frames = 0;
            f.step_timer = CdTimer::default();
            f.balance = seeded_balance(cost);
            f.object = Some(PendingObject {
                type_id,
                entity_id: None,
                completion_accounted: false,
            });

            f.suspended = true;
            f.changed = true;
            return EnqueueOutcome::Started;
        }

        if at_build_limit {
            return EnqueueOutcome::AppendRefused;
        }
        self.insert(
            holder,
            Factory {
                owner,
                category,
                progress: 0,
                step_rate_frames: 0,
                step_timer: CdTimer::default(),
                balance: seeded_balance(cost),
                object: Some(PendingObject {
                    type_id,
                    entity_id: None,
                    completion_accounted: false,
                }),
                on_hold: false,
                suspended: true,
                auto_resume_blocked: true,
                queue: VecDeque::new(),
                insertion_seq: enqueue_order,
                changed: true,
            },
        );
        EnqueueOutcome::Started
    }

    pub(super) fn automatic_resume_pending(
        &self,
        owner: InternedId,
        category: ProductionCategory,
    ) -> bool {
        self.factories
            .get(&FactoryHolder::House(owner, category))
            .is_some_and(|factory| factory.suspended && !factory.auto_resume_blocked)
    }

    pub(super) fn active_object(
        &self,
        owner: InternedId,
        category: ProductionCategory,
    ) -> Option<(InternedId, bool)> {
        let f = self.factories.get(&FactoryHolder::House(owner, category))?;
        let object = f.object.as_ref()?;
        Some((object.type_id, f.suspended))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn strip_visits_for_test(&self, owner: InternedId) -> Vec<super::ProductionFactoryVisit> {
        let mut visits: Vec<_> = self
            .factories
            .iter()
            .filter_map(|(holder, factory)| {
                if !matches!(holder, FactoryHolder::House(house, _) if *house == owner) {
                    return None;
                }
                Some(super::ProductionFactoryVisit {
                    type_id: factory.object.as_ref()?.type_id,
                    category: factory.category,
                    construction_order: factory.insertion_seq,
                })
            })
            .collect();
        visits.sort_by_key(|visit| visit.category);
        visits
    }
}

impl FactoryEdit<'_> {
    pub(super) fn set_build_rate(&mut self, holder: FactoryHolder, time_to_build: i32) {
        if let Some(factory) = self.registry.factories.get_mut(&holder) {
            factory.set_rate(time_to_build);
        }
    }

    pub(super) fn transfer_building_factory_attachment(&mut self, from: u64, to: u64) -> bool {
        let destination = FactoryHolder::Building(to);
        if self.registry.factories.contains_key(&destination) {
            return false;
        }
        let Some(factory) = self.registry.remove(FactoryHolder::Building(from)) else {
            return false;
        };
        self.registry.insert(destination, factory);
        true
    }

    pub(super) fn remove_building_factory(&mut self, building: u64) -> Option<Factory> {
        self.registry.remove(FactoryHolder::Building(building))
    }

    pub(super) fn reset_for_abandon(&mut self, holder: FactoryHolder, frame: u32) {
        if let Some(factory) = self.registry.factories.get_mut(&holder) {
            let _ = factory.abandon_production(frame);
        }
    }

    pub(super) fn finish_abandon(&mut self, holder: FactoryHolder) {
        if let Some(factory) = self.registry.factories.get_mut(&holder) {
            factory.object = None;
        }
    }

    pub(super) fn remove_factory(&mut self, holder: FactoryHolder) {
        self.registry.remove(holder);
    }

    pub(super) fn suspend(
        &mut self,
        owner: InternedId,
        category: ProductionCategory,
        frame: u32,
        user: bool,
    ) -> bool {
        self.registry
            .factories
            .get_mut(&FactoryHolder::House(owner, category))
            .is_some_and(|f| f.suspend(user, frame))
    }

    pub(super) fn resume(
        &mut self,
        holder: FactoryHolder,
        time_to_build: i32,
        frame: u32,
        held_start: bool,
        available_money: i32,
    ) -> bool {
        self.registry
            .factories
            .get_mut(&holder)
            .is_some_and(|factory| {
                factory.resume(time_to_build, frame, held_start, available_money)
            })
    }

    pub(super) fn complete_production(
        &mut self,
        owner: InternedId,
        category: ProductionCategory,
        frame: u32,
    ) -> bool {
        let Some(factory) = self
            .registry
            .factories
            .get_mut(&FactoryHolder::House(owner, category))
        else {
            return false;
        };
        if factory.progress != PRODUCTION_STEPS {
            return false;
        }
        factory.object = None;
        factory.suspended = true;
        factory.changed = true;
        factory.progress = 0;
        factory.step_rate_frames = 0;
        factory.step_timer.start(frame as i32, 0);
        true
    }

    pub(super) fn start_next_queued(
        &mut self,
        owner: InternedId,
        category: ProductionCategory,
    ) -> Option<InternedId> {
        self.registry
            .factories
            .get_mut(&FactoryHolder::House(owner, category))?
            .start_next_queued()
    }

    pub(super) fn remove_queued(
        &mut self,
        owner: InternedId,
        category: ProductionCategory,
        index: usize,
    ) {
        if let Some(factory) = self
            .registry
            .factories
            .get_mut(&FactoryHolder::House(owner, category))
        {
            factory.queue.remove(index);
        }
    }

    pub(super) fn link_active_entity(
        &mut self,
        holder: FactoryHolder,
        entity_id: u64,
        start_price: i32,
    ) -> Option<u64> {
        let factory = self.registry.factories.get_mut(&holder)?;
        let object = factory.object.as_mut()?;
        if object.entity_id.is_none() {
            object.entity_id = Some(entity_id);

            factory.balance = seeded_balance(start_price);
        }
        object.entity_id
    }

    pub(super) fn account_completed_object_once(
        &mut self,
        owner: InternedId,
        category: ProductionCategory,
    ) -> bool {
        let Some(factory) = self
            .registry
            .factories
            .get_mut(&FactoryHolder::House(owner, category))
        else {
            return false;
        };
        if factory.progress < PRODUCTION_STEPS {
            return false;
        }
        let Some(object) = factory.object.as_mut() else {
            return false;
        };
        if object.completion_accounted {
            return false;
        }
        object.completion_accounted = true;
        true
    }

    pub(super) fn take_changed_complete(
        &mut self,
        owner: InternedId,
        visit: super::ProductionFactoryVisit,
    ) -> bool {
        let Some(factory) = self
            .registry
            .factories
            .get_mut(&FactoryHolder::House(owner, visit.category))
        else {
            return false;
        };
        factory.insertion_seq == visit.construction_order
            && std::mem::take(&mut factory.changed)
            && factory.progress >= PRODUCTION_STEPS
            && factory.object.is_some()
    }

    pub(super) fn step_all(&mut self, houses: &mut crate::sim::houses::Houses, frame: u32) {

        let registry = &mut *self.registry;
        for (_, holder) in &registry.construction_order {
            let Some(f) = registry.factories.get_mut(holder) else {
                continue;
            };
            let owner = f.owner;

            if f.object.is_none() || f.suspended || f.progress >= PRODUCTION_STEPS {
                continue;
            }
            let Some(house) = houses.get_mut(&owner) else {
                continue;
            };

            if f.step_rate_frames == 0 || !f.step_timer.expired(frame as i32) {
                continue;
            }
            f.step_timer
                .start(frame as i32, i32::from(f.step_rate_frames));

            f.on_hold = false;
            let outcome = f.advance_one_step(house.economy_mut());

            if matches!(outcome, StepOutcome::Completed) {
                f.step_rate_frames = 0;
                f.step_timer.start(frame as i32, 0);
            }
        }
    }

    pub(super) fn complete_now(
        &mut self,
        houses: &mut crate::sim::houses::Houses,
        frame: u32,
        owner: InternedId,
        kinds: u8,
    ) {
        let registry = &mut *self.registry;
        for (_, holder) in &registry.construction_order {
            let Some(factory) = registry.factories.get_mut(holder) else {
                continue;
            };
            if factory.owner != owner
                || factory.object.is_none()
                || factory.suspended
                || kinds & factory_kind_bit(factory.category) == 0
            {
                continue;
            }
            let Some(house) = houses.get_mut(&owner) else {
                continue;
            };
            for _ in 0..PRODUCTION_STEPS {
                if factory.progress >= PRODUCTION_STEPS {
                    break;
                }
                factory.on_hold = false;
                if !matches!(
                    factory.advance_one_step(house.economy_mut()),
                    StepOutcome::Stepped
                ) {
                    break;
                }
            }
            if factory.progress >= PRODUCTION_STEPS {
                factory.step_rate_frames = 0;
                factory.step_timer.start(frame as i32, 0);
            }
        }
    }

    pub(super) fn cancel_one(
        &mut self,
        owner: InternedId,
        category: ProductionCategory,
        type_id: Option<InternedId>,
        all: bool,
        build_cat: Option<BuildCategory>,
        building_queue: bool,
    ) -> CancelOutcome {
        let Some(f) = self
            .registry
            .factories
            .get_mut(&FactoryHolder::House(owner, category))
        else {
            return CancelOutcome::NoMatch;
        };

        let structure_abandon = cfg!(feature = "phobos") || building_queue;

        let null_held_structure_skip = build_cat.is_some() && !all && f.object.is_none();
        let removes_queued_copies =
            build_cat.is_none() || (structure_abandon && !null_held_structure_skip);

        let rewrite_returns_null_held = structure_abandon
            && build_cat.is_some()
            && all
            && f.object.is_none()
            && type_id.is_some()
            && !f.queue.is_empty();
        let mut removed = false;

        if let Some(type_id) = type_id
            && removes_queued_copies
        {
            if all {
                let before = f.queue.len();
                f.queue.retain(|entry| entry.type_id != type_id);
                removed = before != f.queue.len();
            } else if let Some(index) = f.queue.iter().position(|entry| entry.type_id == type_id)
            {
                f.queue.remove(index);
                return CancelOutcome::QueuedRemoved;
            }
        }
        if f.object
            .as_ref()
            .is_some_and(|object| type_id.is_none_or(|type_id| object.type_id == type_id))
        {
            return CancelOutcome::AbandonedActive(f.pending_abandonment().unwrap());
        }

        if f.object.is_none()
            && (type_id.is_none() || build_cat.is_some())
            && !rewrite_returns_null_held
        {
            return CancelOutcome::AdmittedEmpty;
        }
        if removed {
            CancelOutcome::QueuedRemoved
        } else {
            CancelOutcome::NoMatch
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(super) fn native_time_to_build_inputs(row: &serde_json::Value) -> TimeToBuildInputs {
    let bits32 = |key: &str| NativeF32Bits::from_bits(row[key].as_u64().unwrap() as u32);
    let bits64 = |key: &str| NativeF64Bits::from_bits(row[key].as_u64().unwrap());
    let int = |key: &str| row[key].as_i64().unwrap() as i32;
    TimeToBuildInputs {
        cost: int("cost"),
        build_speed: bits64("build_speed_bits"),
        country_multiplier: bits32("country_bits"),
        build_time_multiplier: bits32("btm_bits"),
        power_output: int("power_output"),
        power_drain: int("power_drain"),
        low_power_penalty: bits32("penalty_bits"),
        min_low_power_speed: bits32("min_speed_bits"),
        max_low_power_speed: bits32("max_speed_bits"),
        factory_count: int("factory_count"),
        multiple_factory: bits32("multiple_factory_bits"),

        wall: row["kind"] == "building" && row["wall"].as_bool().unwrap(),
        wall_coefficient: bits64("wall_coefficient_bits"),
    }
}

#[cfg(test)]
fn native_e2_head(
    reg: &FactoryRegistry,
    houses: &crate::sim::houses::Houses,
    owner: InternedId,
    type_id: InternedId,
) -> serde_json::Value {
    let holder = FactoryHolder::House(owner, ProductionCategory::Infantry);
    let f = &reg.factories[&holder];
    serde_json::json!({
        "stage": f.progress, "rate": f.step_rate_frames,
        "timer_start": f.step_timer.start_frame(), "timer_duration": f.step_timer.duration(),
        "balance": f.balance, "on_hold": f.on_hold, "suspended": f.suspended,
        "changed": f.changed, "latch": f.auto_resume_blocked, "credits": houses[&owner].economy().credits(),
        "spent": houses[&owner].economy().spent_credits(),
        "held_type": f.object.as_ref().map(|obj| { assert_eq!(obj.type_id, type_id); "E2" }),
        "held_id": f.object.as_ref().and_then(|obj| obj.entity_id),
        "queue": f.queue.iter().map(|entry| { assert_eq!(entry.type_id, type_id); "E2" }).collect::<Vec<_>>()
    })
}

#[cfg(all(test, tests_sim_production))]
#[path = "factory_system_hold_tests.rs"]
mod system_hold_tests;

#[cfg(all(test, tests_sim_production))]
#[path = "ares_build_time_tests.rs"]
mod ares_build_time_tests;
