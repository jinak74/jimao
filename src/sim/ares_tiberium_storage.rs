use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::rules::tiberium_type::TiberiumTypeId;
use crate::sim::ares_tiberium::ares_tiberium_batch_ready;
use crate::sim::ares_tiberium::finish_ares_tiberium_batch;
use crate::sim::economy::Economy;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::Simulation;
use crate::sim::world::cell_grid;
use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF32Bits};

pub(crate) const STORAGE_SLOTS: usize = 4;

const ZERO: NativeF32Bits = NativeF32Bits::POSITIVE_ZERO;

fn positive(amount: NativeF32Bits) -> bool {
    X87::compare(X87::load_f32(amount), X87::load_i32(0)) == MaskedX87Ordering::Greater
}

fn minus(lhs: NativeF32Bits, rhs: NativeF32Bits) -> NativeF32Bits {
    X87::store_f32_masked_chop(X87::sub(X87::load_f32(lhs), X87::load_f32(rhs)))
}

fn worth(amount: NativeF32Bits, value: i32, income: NativeF32Bits) -> i32 {
    X87::ftol_i32_low_masked(X87::mul(
        X87::mul(X87::load_f32(amount), X87::load_i32(value)),
        X87::load_f32(income),
    ))
}

fn as_float(value: i32) -> NativeF32Bits {
    X87::store_f32_masked_chop(X87::load_i32(value))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct TiberiumStore([NativeF32Bits; STORAGE_SLOTS]);

impl Default for TiberiumStore {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl TiberiumStore {

    pub(crate) const EMPTY: Self = Self([ZERO; STORAGE_SLOTS]);

    pub(crate) const fn from_amounts(amounts: [NativeF32Bits; STORAGE_SLOTS]) -> Self {
        Self(amounts)
    }

    pub(crate) const fn amounts(self) -> [NativeF32Bits; STORAGE_SLOTS] {
        self.0
    }

    fn is_empty(self) -> bool {
        self.0.iter().all(|amount| amount.is_zero())
    }

    pub(crate) fn total_amount(self) -> i32 {
        self.0.iter().fold(0, |total, &amount| {
            X87::ftol_i32_low_masked(X87::add(X87::load_i32(total), X87::load_f32(amount)))
        })
    }

    fn amount(self, slot: usize) -> NativeF32Bits {
        self.0[slot]
    }

    fn add_amount(&mut self, amount: NativeF32Bits, slot: usize) {
        self.0[slot] = X87::store_f32_masked_chop(X87::add(
            X87::load_f32(amount),
            X87::load_f32(self.0[slot]),
        ));
    }

    fn remove_amount(&mut self, amount: NativeF32Bits, slot: usize) -> NativeF32Bits {
        let held = self.0[slot];
        let removed = if X87::compare(X87::load_f32(held), X87::load_f32(amount))
            == MaskedX87Ordering::Less
        {
            held
        } else {
            amount
        };
        self.0[slot] = minus(held, removed);
        removed
    }

    fn first_non_empty(self) -> Option<usize> {
        (0..STORAGE_SLOTS).find(|&slot| positive(self.0[slot]))
    }

    fn add_from(&mut self, other: Self) {
        for slot in 0..STORAGE_SLOTS {
            self.add_amount(other.0[slot], slot);
        }
    }

    fn subtract_from(&mut self, other: Self) {
        for slot in 0..STORAGE_SLOTS {
            self.0[slot] = minus(self.0[slot], other.0[slot]);
        }
    }

    fn total_value(self, values: &[i32; STORAGE_SLOTS]) -> i32 {
        (0..STORAGE_SLOTS).fold(0, |total, slot| {
            if !positive(self.0[slot]) {
                return total;
            }
            X87::ftol_i32_low_masked(X87::add(
                X87::mul(X87::load_i32(values[slot]), X87::load_f32(self.0[slot])),
                X87::load_i32(total),
            ))
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct StoragePricing {
    values: [i32; STORAGE_SLOTS],
    income: NativeF32Bits,
}

impl StoragePricing {
    const UNSET: Self = Self {
        values: [0; STORAGE_SLOTS],
        income: ZERO,
    };

    fn value(&self, slot: usize) -> i32 {
        self.values[slot]
    }
}

impl Default for StoragePricing {
    fn default() -> Self {
        Self::UNSET
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct StoredBuilding {
    id: u64,
    store: TiberiumStore,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresTiberiumStorage {
    house: TiberiumStore,
    buildings: Vec<StoredBuilding>,
    pricing: StoragePricing,
}

impl Default for AresTiberiumStorage {
    fn default() -> Self {
        Self::new()
    }
}

impl AresTiberiumStorage {
    pub(crate) const fn new() -> Self {
        Self {
            house: TiberiumStore::EMPTY,
            buildings: Vec::new(),
            pricing: StoragePricing::UNSET,
        }
    }

    pub(crate) fn house_store(&self) -> TiberiumStore {
        self.house
    }

    pub(crate) fn building_store(&self, id: u64) -> Option<TiberiumStore> {
        self.buildings
            .iter()
            .find(|entry| entry.id == id)
            .map(|entry| entry.store)
    }

    fn building_ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.buildings.iter().map(|entry| entry.id)
    }

    fn entry_mut(&mut self, id: u64) -> Option<&mut StoredBuilding> {
        self.buildings.iter_mut().find(|entry| entry.id == id)
    }

    pub(crate) fn hash_retained(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        if self.house.is_empty() && self.buildings.iter().all(|entry| entry.store.is_empty()) {
            return;
        }
        b"ares-tiberium-storage-v1".hash(hasher);
        self.house.hash(hasher);
        for entry in self
            .buildings
            .iter()
            .filter(|entry| !entry.store.is_empty())
        {
            entry.hash(hasher);
        }
        self.pricing.hash(hasher);
    }

    pub(crate) fn available_money(&self, credits: i32) -> i32 {
        if self.house.is_empty() {
            return credits;
        }
        let value = self.house.total_value(&self.pricing.values);
        X87::ftol_i32_low_masked(X87::add(
            X87::mul(X87::load_i32(value), X87::load_f32(self.pricing.income)),
            X87::load_i32(credits),
        ))
    }

    pub(crate) fn drain_for_spend(&mut self, mut remaining: i32) -> (i32, i32) {
        let (mut taken, mut change) = (0_i32, 0_i32);
        if remaining <= 0 || self.house.total_amount() <= 0 {
            return (taken, change);
        }
        let Self {
            house,
            buildings,
            pricing,
        } = self;
        for entry in buildings.iter_mut() {
            let store = &mut entry.store;
            if store.total_amount() > 0 {
                loop {
                    if remaining < 1 {
                        break;
                    }
                    let Some(slot) = store.first_non_empty() else {
                        break;
                    };
                    while positive(store.amount(slot)) {
                        let unit = store.remove_amount(NativeF32Bits::ONE, slot);
                        house.remove_amount(unit, slot);
                        let value = X87::ftol_i32_low_masked(X87::mul(
                            X87::mul(
                                X87::load_i32(pricing.value(slot)),
                                X87::load_f32(pricing.income),
                            ),
                            X87::load_f32(unit),
                        ));
                        remaining = remaining.wrapping_sub(value);
                        taken = taken.wrapping_add(value);
                        if remaining < 0 {
                            taken = taken.wrapping_add(remaining);
                            change = change.wrapping_sub(remaining);
                            remaining = 0;
                            break;
                        }
                        if remaining <= 0 {
                            break;
                        }
                    }
                    if store.total_amount() <= 0 {
                        break;
                    }
                }
            }
            if remaining == 0 {
                break;
            }
        }
        (taken, change)
    }

    fn give(
        &mut self,
        amount: NativeF32Bits,
        slot: usize,
        silos: &[(u64, i32)],
        capacity: i32,
        pricing: StoragePricing,
    ) {
        self.pricing = pricing;
        let free = capacity.wrapping_sub(self.house.total_amount());
        let mut amount = amount;
        if X87::compare(X87::load_f32(amount), X87::load_i32(free)) == MaskedX87Ordering::Greater {
            amount = as_float(free);
        }
        for &(id, storage) in silos {
            if !positive(amount) {
                break;
            }
            let Some(entry) = self.entry_mut(id) else {
                continue;
            };
            let room = as_float(storage.wrapping_sub(entry.store.total_amount()));
            if !positive(room) {
                continue;
            }
            let room = if X87::compare(X87::load_f32(room), X87::load_f32(amount))
                == MaskedX87Ordering::Greater
            {
                amount
            } else {
                room
            };
            entry.store.add_amount(room, slot);
            self.house.add_amount(room, slot);
            amount = minus(amount, room);
        }
    }

    fn merge_building(&mut self, id: u64, store: TiberiumStore, pricing: StoragePricing) {
        self.pricing = pricing;
        self.house.add_from(store);
        self.buildings.push(StoredBuilding { id, store });
    }

    fn withdraw_building(&mut self, id: u64) -> Option<TiberiumStore> {
        let index = self.buildings.iter().position(|entry| entry.id == id)?;
        let store = self.buildings.remove(index).store;
        self.house.subtract_from(store);
        Some(store)
    }

    fn destroy_building_store(&mut self, id: u64) -> [i32; STORAGE_SLOTS] {
        let mut removed = [0; STORAGE_SLOTS];
        let Some(index) = self.buildings.iter().position(|entry| entry.id == id) else {
            return removed;
        };
        if self.buildings[index].store.total_amount() < 1 {
            return removed;
        }
        for (slot, bales) in removed.iter_mut().enumerate() {

            let amount = f64::from(f32::from_bits(
                self.buildings[index].store.amount(slot).bits(),
            ))
            .ceil() as f32;
            if amount > 0.0 {
                let amount = NativeF32Bits::from_bits(amount.to_bits());
                self.buildings[index].store.remove_amount(amount, slot);
                self.house.remove_amount(amount, slot);
                *bales = X87::ftol_i32_low_masked(X87::load_f32(amount));
            }
        }
        removed
    }
}

fn tiberium_value(rules: &RuleSet, slot: usize) -> i32 {
    u8::try_from(slot)
        .ok()
        .and_then(|slot| rules.tiberium_types.get(TiberiumTypeId(slot)))
        .map_or(0, |tiberium| tiberium.value)
}

pub(crate) enum TiberiumGift {

    Stock { value: i32, income: NativeF32Bits },

    AresCash { value: i32, income: NativeF32Bits },

    AresStore {
        slot: usize,
        silos: Vec<(u64, i32)>,
        capacity: i32,
        pricing: StoragePricing,
    },
}

impl TiberiumGift {

    pub(crate) fn stores(&self) -> bool {
        matches!(self, Self::AresStore { .. })
    }

    pub(crate) fn give(&self, economy: &mut Economy, amount: NativeF32Bits) {
        let ares_score =
            || X87::ftol_i32_low_masked(X87::mul(X87::load_f32(amount), X87::load_i32(5)));
        match self {
            Self::Stock { value, income } => economy.add_tiberium_credits(*value, amount, *income),
            Self::AresCash { value, income } => {
                economy.add_score(ares_score());
                economy.add_credits(worth(amount, *value, *income));
            }
            Self::AresStore {
                slot,
                silos,
                capacity,
                pricing,
            } => {
                economy.add_score(ares_score());

                if *slot < STORAGE_SLOTS {
                    economy
                        .ares_storage_mut()
                        .give(amount, *slot, silos, *capacity, *pricing);
                }
            }
        }
    }
}

fn ares_storage_pricing(
    interner: &StringInterner,
    houses: &Houses,
    owner: InternedId,
    rules: &RuleSet,
) -> StoragePricing {
    StoragePricing {
        values: std::array::from_fn(|slot| tiberium_value(rules, slot)),
        income: owner_income_mult(interner, houses, owner, rules),
    }
}

fn owner_income_mult(
    interner: &StringInterner,
    houses: &Houses,
    owner: InternedId,
    rules: &RuleSet,
) -> NativeF32Bits {
    crate::sim::house_state::income_mult_for_owner(houses, interner, rules, interner.resolve(owner))
}

pub(crate) fn ares_ledger_store(
    entities: &EntityStore,
    houses: &Houses,
    id: u64,
) -> Option<TiberiumStore> {
    let owner = entities.get(id)?.owner();
    houses
        .get(&owner)?
        .economy()
        .ares_storage()
        .building_store(id)
}

pub(crate) fn ares_deposit_tiberium(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &mut Houses,
    building: u64,
    slot: TiberiumTypeId,
    amount: NativeF32Bits,
    bonus: NativeF32Bits,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get(building) else {
        return;
    };
    let owner = entity.owner();
    let use_storage = interner
        .object_type(entity.type_ref(), rules)
        .is_some_and(|object| object.techno_combat().tiberium().refinery_use_storage());
    let slot = usize::from(slot.0);
    let (price, income) = (
        tiberium_value(rules, slot),
        owner_income_mult(interner, &*houses, owner, rules),
    );
    let mut value = 0_i32;
    if positive(bonus) {
        value = value.wrapping_add(worth(bonus, price, income));
    }
    if positive(amount) {
        if use_storage {
            give_tiberium(
                entities, interner, session, houses, owner, amount, slot, rules,
            );
        } else {
            value = value.wrapping_add(worth(amount, price, income));
        }
    }
    if value > 0 {
        crate::sim::credit_income::add_credits(&mut *houses, owner, value);
    }
}

pub(crate) fn give_tiberium(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &mut Houses,
    owner: InternedId,
    amount: NativeF32Bits,
    slot: usize,
    rules: &RuleSet,
) {
    let Some(gift) = tiberium_gift(entities, interner, session, &*houses, owner, slot, rules)
    else {
        return;
    };
    if let Some(house) = houses.get_mut(&owner) {
        gift.give(house.economy_mut(), amount);
    }
}

pub(crate) fn tiberium_gift(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    owner: InternedId,
    slot: usize,
    rules: &RuleSet,
) -> Option<TiberiumGift> {
    let house = houses.get(&owner)?;
    let (value, income) = (
        tiberium_value(rules, slot),
        owner_income_mult(interner, houses, owner, rules),
    );
    if !rules.ares_form() {
        return Some(TiberiumGift::Stock { value, income });
    }
    if session.rule_policy().uses_ai_economy() && !house.is_human() {
        return Some(TiberiumGift::AresCash { value, income });
    }
    let silos = house
        .economy()
        .ares_storage()
        .building_ids()
        .filter_map(|id| {
            let entity = entities.get(id)?;
            if entity.in_limbo() {
                return None;
            }
            let storage = interner.object_type(entity.type_ref(), rules)?.storage;
            (storage > 0).then_some((id, storage))
        })
        .collect();
    Some(TiberiumGift::AresStore {
        slot,
        silos,
        capacity: house.tracking().storage_capacity(),
        pricing: ares_storage_pricing(interner, houses, owner, rules),
    })
}

pub(crate) fn ares_storage_added_to_game(
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &mut Houses,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    if entity.category() != EntityCategory::Structure {
        return;
    }
    let owner = entity.owner();
    let storage = interner
        .object_type(entity.type_ref(), rules)
        .map_or(0, |object| object.storage);
    if !houses.contains_key(&owner) {
        return;
    }
    let Some(entity) = entities.get_mut(id) else {
        return;
    };
    let store = TiberiumStore::from_amounts(entity.building_art.take_storage_amounts());
    if storage <= 0 && store.is_empty() {
        return;
    }
    let pricing = ares_storage_pricing(interner, &*houses, owner, rules);
    if let Some(house) = houses.get_mut(&owner) {
        house
            .economy_mut()
            .ares_storage_mut()
            .merge_building(id, store, pricing);
    }
}

pub(crate) fn ares_storage_removed_from_game(
    entities: &mut EntityStore,
    houses: &mut Houses,
    id: u64,
    owner: InternedId,
) {
    let Some(store) = houses
        .get_mut(&owner)
        .and_then(|house| house.economy_mut().ares_storage_mut().withdraw_building(id))
    else {
        return;
    };
    if let Some(entity) = entities.get_mut(id) {
        entity.building_art.restore_storage_amounts(store.amounts());
    }
}

impl Simulation {

    pub(crate) fn ares_destroy_refinery_storage(&mut self, id: u64, rules: &RuleSet) {
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        let owner = entity.owner();
        let location = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        let spill = self
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| object.techno_combat().tiberium().tiberium_spill());
        let Some(house) = self.houses.get_mut(&owner) else {
            return;
        };
        let removed = house
            .economy_mut()
            .ares_storage_mut()
            .destroy_building_store(id);
        if !spill || removed.iter().all(|&bales| bales <= 0) {
            return;
        }
        let grid = cell_grid(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.resolved_terrain.as_ref(),
        );
        if !ares_tiberium_batch_ready(self.resolved_terrain.as_ref(), self.overlay_grid.as_ref()) {
            return;
        }
        let mut placed = Vec::new();
        let result = self.ares_refinery_spill_cells(removed, grid, location, rules, &mut placed);
        finish_ares_tiberium_batch(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate.entities,
            &self.interner,
            &mut self.zone_grid,
            &mut self.path_grid,
            &mut self.structure_navigation_cells,
            &mut self.resolved_terrain,
            self.bridge_state.as_ref(),
            &mut self.overlay_grid,
            &mut self.dirty_cells,
            rules,
            &placed,
            result,
        );
    }

    fn ares_refinery_spill_cells(
        &mut self,
        removed: [i32; STORAGE_SLOTS],
        grid: crate::map::cell_index::CellGrid,
        location: crate::sim::components::DriveCoord,
        rules: &RuleSet,
        placed: &mut Vec<(u16, u16)>,
    ) -> Result<(), crate::sim::crates::RuntimeOverlayError> {
        for (slot, bales) in removed.into_iter().enumerate() {
            for _ in 0..bales.max(0) {
                let distance = self.scenario_rng.next_range_i32_inclusive(256, 768);
                let (x, y) = crate::sim::combat::inviso_scatter::random_direction_coord(
                    grid,
                    &mut self.scenario_rng,
                    location.x,
                    location.y,
                    distance,
                    crate::sim::combat::inviso_scatter::RandomDirectionSnap::CellCenter,
                );
                let cell = (
                    crate::util::lepton::lepton_to_cell(x)
                        .try_into()
                        .unwrap_or(u16::MAX),
                    crate::util::lepton::lepton_to_cell(y)
                        .try_into()
                        .unwrap_or(u16::MAX),
                );
                placed.extend(
                    crate::sim::tiberium::place_tiberium(
                        self,
                        rules,
                        rules.overlay_registry(),
                        cell,
                        TiberiumTypeId(slot as u8),
                        1,
                    )?
                    .map(|placement| placement.cell()),
                );
            }
        }
        Ok(())
    }
}

pub(crate) fn ares_sale_storage_payout(
    entities: &mut EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &mut Houses,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get_mut(id) else {
        return;
    };
    let owner = entity.owner();
    let mut store = TiberiumStore::from_amounts(entity.building_art.take_storage_amounts());
    while let Some(slot) = store.first_non_empty() {
        let removed = store.remove_amount(store.amount(slot), slot);
        let amount = as_float(X87::ftol_i32_low_masked(X87::load_f32(removed)));
        give_tiberium(
            &*entities, interner, session, houses, owner, amount, slot, rules,
        );
    }
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "ares_tiberium_storage_tests.rs"]
mod tests;
