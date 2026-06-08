use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::map::entities::EntityCategory;
use crate::rules::object_type::{FactoryType, ObjectType};
use crate::rules::ruleset::{HouseCostFactors, RuleSet};
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;

#[cfg(feature = "phobos")]
mod phobos;
#[cfg(feature = "phobos")]
pub(crate) use phobos::begin_phobos_map_objects;
#[cfg(feature = "phobos")]
pub(crate) use phobos::finish_phobos_map_objects;
#[cfg(feature = "phobos")]
pub(crate) use phobos::phobos_tracking_before_limbo;
#[cfg(feature = "phobos")]
pub(crate) use phobos::phobos_tracking_before_unlimbo;
#[cfg(feature = "phobos")]
pub(crate) use phobos::phobos_tracking_begin_uninit;
#[cfg(feature = "phobos")]
pub(crate) use phobos::phobos_tracking_change_owner;
#[cfg(feature = "phobos")]
pub(crate) use phobos::phobos_tracking_end_uninit;
#[cfg(feature = "phobos")]
pub(crate) use phobos::{PhobosLimboControl, PhobosPlacement};

pub(super) struct TrackingWrite(());
const WRITE: TrackingWrite = TrackingWrite(());

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackingFacts {

    #[serde(default)]
    dont_score: bool,

    insignificant: bool,

    unit_like_building: bool,

    #[serde(default)]
    naval_combatant: bool,

    resource_gatherer: bool,

    #[serde(default)]
    resource_destination: bool,

    #[serde(default)]
    war_factory: bool,

    #[serde(default)]
    force_value: Option<ForceValueFacts>,

    #[serde(default)]
    factory: Option<FactorySlot>,

    #[serde(default)]
    storage_capacity: i32,

    keep_alive: bool,
}

impl std::hash::Hash for TrackingFacts {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.dont_score.hash(state);
        self.insignificant.hash(state);
        self.unit_like_building.hash(state);
        self.naval_combatant.hash(state);
        self.resource_gatherer.hash(state);
        self.resource_destination.hash(state);
        self.war_factory.hash(state);
        self.force_value.hash(state);
        self.factory.hash(state);
        self.storage_capacity.hash(state);
        if self.keep_alive {
            b"ares-keep-alive-fact-v1".hash(state);
        }
    }
}

impl TrackingFacts {

    pub(crate) fn of(category: EntityCategory, ty: Option<&ObjectType>, rules: &RuleSet) -> Self {
        let Some(ty) = ty else {
            return Self::default();
        };
        let ares = rules.ares_form();
        let unit_like_building = category == EntityCategory::Structure
            && (ty.is_1x1_with_undeploy()
                || ty
                    .undeploys_into
                    .as_deref()

                    .and_then(|undeploys| {
                        rules.object_in_category(
                            crate::rules::object_type::ObjectCategory::Vehicle,
                            undeploys,
                        )
                    })
                    .is_some_and(|undeploys| undeploys.resource_gatherer));
        Self {
            dont_score: ty.dont_score,
            insignificant: ty.insignificant,
            unit_like_building,
            naval_combatant: category == EntityCategory::Unit && ty.naval && ty.passengers == 0,
            resource_gatherer: ty.resource_gatherer,
            resource_destination: ty.resource_destination,
            war_factory: category == EntityCategory::Structure && ty.weapons_factory && !ty.naval,
            force_value: ForceValueFacts::of(category, ty, ares),
            factory: (category == EntityCategory::Structure)
                .then(|| {
                    FactoryType::for_production_rtti(ty.factory_rtti())
                        .map(|factory| FactorySlot::of(factory, ty.naval))
                })
                .flatten(),
            storage_capacity: if category == EntityCategory::Structure {
                ty.storage
            } else {
                0
            },
            keep_alive: ares
                && ty.keep_alive().unwrap_or(
                    category == EntityCategory::Structure && !ty.insignificant && !ty.dont_score,
                ),
        }
    }

    pub(crate) fn hash_retained_inputs(self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        if self.storage_capacity != 0 {
            b"building-storage-capacity-input-v1".hash(hasher);
            self.storage_capacity.hash(hasher);
        }
        if self.keep_alive {
            b"ares-keep-alive-input-v1".hash(hasher);
        }
    }

    pub(crate) const fn dont_score(self) -> bool {
        self.dont_score
    }

    pub(crate) const fn naval_combatant(self) -> bool {
        self.naval_combatant
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_dont_score_for_test(&mut self, value: bool) {
        self.dont_score = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn insignificant_for_test() -> Self {
        Self {
            insignificant: true,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct InfantryTrackingLatches {

    counted_infantry_total: bool,

    skip_infantry_total_on_add: bool,
}

impl InfantryTrackingLatches {

    fn add_total(&mut self) -> bool {
        if self.counted_infantry_total || self.skip_infantry_total_on_add {
            return false;
        }
        self.counted_infantry_total = true;
        true
    }

    fn remove_total(&mut self) -> bool {
        let counted = self.counted_infantry_total;
        self.counted_infantry_total = false;
        counted
    }

    fn set_absorbed(&mut self, absorbed: bool) {
        self.skip_infantry_total_on_add = absorbed;
    }

    fn restore_absorbed(&mut self) -> bool {
        self.skip_infantry_total_on_add = false;
        if self.counted_infantry_total {
            false
        } else {
            self.counted_infantry_total = true;
            true
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn is_counted(&self) -> bool {
        self.counted_infantry_total
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn is_absorbed(&self) -> bool {
        self.skip_infantry_total_on_add
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FactorySlot {
    Aircraft,
    Infantry,
    Vehicle,
    Building,
    Naval,
}

impl FactorySlot {

    pub(crate) const fn of(factory: FactoryType, naval: bool) -> Self {
        match factory {
            FactoryType::AircraftType => Self::Aircraft,
            FactoryType::InfantryType => Self::Infantry,
            FactoryType::UnitType if naval => Self::Naval,
            FactoryType::UnitType => Self::Vehicle,
            FactoryType::BuildingType => Self::Building,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ForceKind {

    Infantry,

    Vehicles,

    Air,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForceValueFacts {
    kind: ForceKind,

    cost: i32,

    factor_slot: u8,

    #[serde(default)]
    ares_form: bool,
}

pub(crate) fn retained_plant_multiplier(
    category: EntityCategory,
    ty: Option<&ObjectType>,
    rules: &RuleSet,
) -> Option<crate::util::native_x87::NativeF64Bits> {
    let ty = ty.filter(|_| rules.ares_form() && category != EntityCategory::Structure)?;
    let multiplier = ty.ares_production().factory_plant_multiplier();
    (multiplier != crate::util::native_x87::NativeF64Bits::ONE).then_some(multiplier)
}

impl std::hash::Hash for ForceValueFacts {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.kind.hash(state);
        self.cost.hash(state);
        self.factor_slot.hash(state);
        if self.ares_form {
            b"ares-force-value-v1".hash(state);
        }
    }
}

impl ForceValueFacts {

    fn priced(
        self,
        factors: &HouseCostFactors,
        plant_multiplier: Option<crate::util::native_x87::NativeF64Bits>,
    ) -> i32 {
        if self.ares_form {
            factors.ares_adjust(
                self.cost,
                self.factor_slot.into(),
                plant_multiplier.unwrap_or(crate::util::native_x87::NativeF64Bits::ONE),
            )
        } else {
            factors.adjust(self.cost, self.factor_slot.into())
        }
    }
}

impl ForceValueFacts {

    fn of(category: EntityCategory, ty: &ObjectType, ares_form: bool) -> Option<Self> {
        let kind = match category {
            EntityCategory::Aircraft => ForceKind::Air,
            EntityCategory::Infantry if ty.considered_aircraft => ForceKind::Air,
            EntityCategory::Infantry => ForceKind::Infantry,
            EntityCategory::Unit if ty.considered_aircraft || ty.spawns.is_some() => ForceKind::Air,
            EntityCategory::Unit => ForceKind::Vehicles,
            EntityCategory::Structure => return None,
        };
        Some(Self {
            kind,
            cost: ty.cost,
            factor_slot: ty.factor_slot() as u8,
            ares_form,
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ForceValues {
    pub infantry: i32,
    pub vehicles: i32,
    pub air: i32,
}

impl ForceValues {
    fn total(&mut self, kind: ForceKind) -> &mut i32 {
        match kind {
            ForceKind::Infantry => &mut self.infantry,
            ForceKind::Vehicles => &mut self.vehicles,
            ForceKind::Air => &mut self.air,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HouseTracking {

    #[cfg(feature = "phobos")]
    #[serde(default)]
    phobos_limbo_counts: [BTreeMap<InternedId, i32>; 4],

    buildings: i32,

    #[serde(default)]
    vehicles: i32,

    #[serde(default)]
    navy: i32,

    #[serde(default)]
    infantry: i32,

    unit_types: BTreeMap<InternedId, i32>,

    #[serde(default)]
    building_types: BTreeMap<InternedId, i32>,

    #[serde(default)]
    infantry_types: BTreeMap<InternedId, i32>,

    #[serde(default)]
    aircraft_types: BTreeMap<InternedId, i32>,

    active_unit_types: BTreeMap<InternedId, i32>,

    active_infantry_types: BTreeMap<InternedId, i32>,

    active_aircraft_types: BTreeMap<InternedId, i32>,

    active_building_types: BTreeMap<InternedId, i32>,

    #[serde(default)]
    resource_gatherers: i32,

    #[serde(default)]
    resource_destinations: i32,

    #[serde(default)]
    war_factories: i32,

    #[serde(default)]
    force_values: ForceValues,

    #[serde(default)]
    airport_docks: i32,

    #[serde(default)]
    factories: [i32; 5],

    #[serde(default)]
    storage_capacity: i32,

    #[serde(default)]
    keep_alive: i32,

    #[serde(default)]
    keep_alive_buildings: i32,
}

impl HouseState {
    pub(super) fn add_airport_docks(&mut self, docks: i32) {
        self.tracking_mut(WRITE).add_airport_docks(docks);
    }

    pub(super) fn limbo_airport_docks(&mut self, docks: i32) {
        self.tracking_mut(WRITE).limbo_airport_docks(docks);
    }

    pub(super) fn add_to_game_tracking(&mut self, entity: &GameEntity) {
        let factors = self.cost_factors();
        self.tracking_mut(WRITE).added_to_game(entity, &factors);
    }

    pub(super) fn remove_from_game_tracking_prefix(&mut self, entity: &GameEntity) {
        self.tracking_mut(WRITE).removed_from_game_prefix(entity);
    }

    pub(super) fn remove_from_game_tracking(&mut self, entity: &GameEntity) {
        let factors = self.cost_factors();
        self.tracking_mut(WRITE).removed_from_game(entity, &factors);
    }
}

impl HouseTracking {

    fn with_current_owner(
        substrate: &mut ObjectSubstrate,
        houses: &mut Houses,
        id: u64,
        update: impl FnOnce(&mut Self, &mut GameEntity),
    ) {
        if let Some(entity) = substrate.entities.get_mut(id)
            && let Some(house) = houses.get_mut(&entity.owner())
        {
            update(house.tracking_mut(WRITE), entity);
        }
    }

    pub(super) fn register_object(substrate: &mut ObjectSubstrate, houses: &mut Houses, id: u64) {
        Self::with_current_owner(substrate, houses, id, Self::add_tracking);
    }

    pub(super) fn unregister_object(substrate: &mut ObjectSubstrate, houses: &mut Houses, id: u64) {
        Self::with_current_owner(substrate, houses, id, Self::remove_tracking);
    }

    pub(super) fn transfer_registration(
        substrate: &mut ObjectSubstrate,
        houses: &mut Houses,
        id: u64,
        new_owner: InternedId,
    ) {
        Self::unregister_object(substrate, houses, id);
        if let Some(entity) = substrate.entities.get_mut(id)
            && let Some(house) = houses.get_mut(&new_owner)
        {
            house.tracking_mut(WRITE).add_tracking(entity);
        }
    }

    pub(super) fn register_factory(substrate: &mut ObjectSubstrate, houses: &mut Houses, id: u64) {
        Self::with_current_owner(substrate, houses, id, |tracking, entity| {
            tracking.increment_factory_count(entity);
        });
    }

    pub(super) fn unregister_factory(
        substrate: &mut ObjectSubstrate,
        houses: &mut Houses,
        id: u64,
    ) {
        Self::with_current_owner(substrate, houses, id, |tracking, entity| {
            tracking.recount(entity);
        });
    }

    pub(super) fn transfer_factory(
        houses: &mut Houses,
        entity: &GameEntity,
        old_owner: InternedId,
        new_owner: InternedId,
    ) {
        if let Some(house) = houses.get_mut(&old_owner) {
            house.tracking_mut(WRITE).recount(entity);
        }
        if let Some(house) = houses.get_mut(&new_owner) {
            house.tracking_mut(WRITE).increment_factory_count(entity);
        }
    }

    fn add_tracking(&mut self, entity: &mut GameEntity) {
        self.track(entity, 1);
    }

    fn remove_tracking(&mut self, entity: &mut GameEntity) {
        self.track(entity, -1);
    }

    fn track(&mut self, entity: &mut GameEntity, delta: i32) {
        let facts = entity.tracking_facts();

        if facts.keep_alive {
            self.keep_alive = self.keep_alive.wrapping_add(delta);
            if entity.category() == EntityCategory::Structure {
                self.keep_alive_buildings = self.keep_alive_buildings.wrapping_add(delta);
            }
        }
        if facts.insignificant || facts.dont_score() {
            return;
        }
        match entity.category() {
            EntityCategory::Structure if !facts.unit_like_building => {
                self.buildings = self.buildings.wrapping_add(delta);
            }
            EntityCategory::Structure | EntityCategory::Unit => {
                self.vehicles = self.vehicles.wrapping_add(delta);
                if facts.naval_combatant() {

                    self.navy = self.navy.wrapping_add(delta);
                }
            }
            EntityCategory::Infantry => {
                let count_total = if delta > 0 {
                    entity.house_tracking_latches_mut(WRITE).add_total()
                } else {
                    entity.house_tracking_latches_mut(WRITE).remove_total()
                };
                if count_total {
                    self.infantry = self.infantry.wrapping_add(delta);
                }
            }
            EntityCategory::Aircraft => {}
        }
        let counts = match entity.category() {
            EntityCategory::Unit => &mut self.unit_types,
            EntityCategory::Structure => &mut self.building_types,
            EntityCategory::Infantry => &mut self.infantry_types,
            EntityCategory::Aircraft => &mut self.aircraft_types,
        };
        let count = counts.entry(entity.type_ref()).or_default();
        *count = count.wrapping_add(delta);
    }

    fn absorber_entry(&mut self, entity: &mut GameEntity) {
        if entity.category() == EntityCategory::Infantry
            && entity.house_tracking_latches_mut(WRITE).remove_total()
        {
            self.infantry = self.infantry.wrapping_sub(1);
        }
    }

    fn restore_absorbed_infantry(&mut self, entity: &mut GameEntity) {
        if entity.category() == EntityCategory::Infantry
            && entity.house_tracking_latches_mut(WRITE).restore_absorbed()
        {
            self.infantry = self.infantry.wrapping_add(1);
        }
    }

    pub fn owns_any_building(&self, building_types: impl IntoIterator<Item = InternedId>) -> bool {
        building_types
            .into_iter()
            .any(|type_id| self.owned_count(EntityCategory::Structure, type_id) > 0)
    }

    pub(crate) const fn airport_docks(&self) -> i32 {
        self.airport_docks
    }

    const fn add_airport_docks(&mut self, docks: i32) {
        self.airport_docks = self.airport_docks.wrapping_add(docks);
    }

    fn limbo_airport_docks(&mut self, docks: i32) {
        self.airport_docks = self.airport_docks.wrapping_sub(docks).max(0);
    }

    fn increment_factory_count(&mut self, entity: &GameEntity) {
        self.count_factory(entity, 1);
    }

    fn recount(&mut self, entity: &GameEntity) {
        self.count_factory(entity, -1);
    }

    fn count_factory(&mut self, entity: &GameEntity, delta: i32) {
        if entity.category() != EntityCategory::Structure {
            return;
        }
        if let Some(slot) = entity.tracking_facts().factory {
            let count = &mut self.factories[slot as usize];
            *count = count.wrapping_add(delta);
        }
    }

    pub(crate) const fn factory_count(&self, slot: FactorySlot) -> i32 {
        self.factories[slot as usize]
    }

    pub(crate) const fn funds_nag_factories(&self) -> i32 {
        let [_, infantry, vehicle, building, naval] = self.factories;
        naval
            .wrapping_add(building)
            .wrapping_add(vehicle)
            .wrapping_add(infantry)
    }

    pub(crate) const fn factories(&self) -> [i32; 5] {
        self.factories
    }

    pub(crate) fn owned_count(&self, category: EntityCategory, type_id: InternedId) -> i32 {
        let counts = match category {
            EntityCategory::Unit => &self.unit_types,
            EntityCategory::Structure => &self.building_types,
            EntityCategory::Infantry => &self.infantry_types,
            EntityCategory::Aircraft => &self.aircraft_types,
        };
        counts.get(&type_id).copied().unwrap_or(0)
    }

    pub(crate) fn hash_ai_team_counters(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        if self.building_types.is_empty()
            && self.infantry_types.is_empty()
            && self.aircraft_types.is_empty()
            && self.active_unit_types.is_empty()
            && self.active_infantry_types.is_empty()
            && self.active_aircraft_types.is_empty()
            && self.resource_destinations == 0
        {
            return;
        }
        b"house-type-counts-v1".hash(hasher);
        self.building_types.hash(hasher);
        self.infantry_types.hash(hasher);
        self.aircraft_types.hash(hasher);
        self.active_unit_types.hash(hasher);
        self.active_infantry_types.hash(hasher);
        self.active_aircraft_types.hash(hasher);
        self.resource_destinations.hash(hasher);
    }

    pub(crate) fn hash_defeat_counters(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        #[cfg(feature = "phobos")]
        {
            b"phobos-house-limbo-v1".hash(hasher);
            self.phobos_limbo_counts.hash(hasher);
        }
        self.buildings.hash(hasher);
        self.unit_types.hash(hasher);

        self.active_units().hash(hasher);
        self.active_infantry().hash(hasher);
        self.active_aircraft().hash(hasher);
        self.active_building_types.hash(hasher);
        if self.navy != 0 {
            b"house-tracked-navy-v1".hash(hasher);
            self.navy.hash(hasher);
        }
        if self.storage_capacity != 0 {
            b"house-storage-capacity-v1".hash(hasher);
            self.storage_capacity.hash(hasher);
        }
        if self.keep_alive != 0 {
            b"ares-house-keep-alive-v1".hash(hasher);
            self.keep_alive.hash(hasher);
        }
        if self.keep_alive_buildings != 0 {
            b"ares-house-keep-alive-buildings-v1".hash(hasher);
            self.keep_alive_buildings.hash(hasher);
        }
    }

    pub(crate) const fn keep_alive_counts(&self) -> (i32, i32) {
        (self.keep_alive, self.keep_alive_buildings)
    }

    pub(crate) const fn storage_capacity(&self) -> i32 {
        self.storage_capacity
    }

    pub(crate) const fn vehicles(&self) -> i32 {
        self.vehicles
    }

    pub(crate) const fn navy(&self) -> i32 {
        self.navy
    }

    pub(crate) const fn infantry(&self) -> i32 {
        self.infantry
    }

    pub(crate) const fn resource_gatherers(&self) -> i32 {
        self.resource_gatherers
    }

    pub(crate) const fn resource_destinations(&self) -> i32 {
        self.resource_destinations
    }

    pub(crate) const fn war_factories(&self) -> i32 {
        self.war_factories
    }

    pub(crate) const fn force_values(&self) -> ForceValues {
        self.force_values
    }

    pub(crate) fn active_count(&self, category: EntityCategory, type_id: InternedId) -> i32 {
        let counts = match category {
            EntityCategory::Unit => &self.active_unit_types,
            EntityCategory::Infantry => &self.active_infantry_types,
            EntityCategory::Aircraft => &self.active_aircraft_types,
            EntityCategory::Structure => &self.active_building_types,
        };
        counts.get(&type_id).copied().unwrap_or(0)
    }

    pub(crate) fn active_total(&self) -> i32 {
        wrapping_total(&self.active_building_types)
            .wrapping_add(self.active_units())
            .wrapping_add(self.active_infantry())
            .wrapping_add(self.active_aircraft())
    }

    fn active_units(&self) -> i32 {
        wrapping_total(&self.active_unit_types)
    }

    fn active_infantry(&self) -> i32 {
        wrapping_total(&self.active_infantry_types)
    }

    fn active_aircraft(&self) -> i32 {
        wrapping_total(&self.active_aircraft_types)
    }

    fn added_to_game(&mut self, entity: &GameEntity, factors: &HouseCostFactors) {
        let facts = entity.tracking_facts();
        if facts.resource_gatherer {
            self.resource_gatherers = self.resource_gatherers.wrapping_add(1);
        }
        if facts.resource_destination {
            self.resource_destinations = self.resource_destinations.wrapping_add(1);
        }
        if facts.war_factory {
            self.war_factories = self.war_factories.wrapping_add(1);
        }

        if entity.category() == EntityCategory::Structure {
            self.storage_capacity = self.storage_capacity.wrapping_add(facts.storage_capacity);
        }
        if let Some(value) = facts.force_value {
            let total = self.force_values.total(value.kind);
            *total = total
                .wrapping_add(value.priced(factors, entity.seldom.ares.factory_plant_multiplier));
        }
        let dont_score = facts.dont_score();
        let counts = match entity.category() {

            EntityCategory::Unit => &mut self.active_unit_types,
            EntityCategory::Aircraft if !dont_score => &mut self.active_aircraft_types,
            EntityCategory::Structure if !dont_score => &mut self.active_building_types,

            EntityCategory::Infantry if !dont_score && !entity.is_nominal_survivor() => {
                &mut self.active_infantry_types
            }
            _ => return,
        };
        let count = counts.entry(entity.type_ref()).or_default();
        *count = count.wrapping_add(1);
    }

    fn removed_from_game_prefix(&mut self, entity: &GameEntity) {
        let facts = entity.tracking_facts();
        if facts.resource_gatherer {
            self.resource_gatherers = self.resource_gatherers.wrapping_sub(1);
        }
        if facts.resource_destination {
            self.resource_destinations = self.resource_destinations.wrapping_sub(1);
        }
    }

    fn removed_from_game(&mut self, entity: &GameEntity, factors: &HouseCostFactors) {
        let facts = entity.tracking_facts();
        if facts.war_factory {
            self.war_factories = self.war_factories.wrapping_sub(1);
        }

        if entity.category() == EntityCategory::Structure {
            self.storage_capacity = self.storage_capacity.wrapping_sub(facts.storage_capacity);
        }
        if let Some(value) = facts.force_value {
            let total = self.force_values.total(value.kind);
            *total = total
                .wrapping_sub(value.priced(factors, entity.seldom.ares.factory_plant_multiplier));
        }
        if facts.dont_score() {
            return;
        }
        let counts = match entity.category() {
            EntityCategory::Unit => &mut self.active_unit_types,
            EntityCategory::Aircraft => &mut self.active_aircraft_types,
            EntityCategory::Structure => &mut self.active_building_types,
            EntityCategory::Infantry => &mut self.active_infantry_types,
        };
        let count = counts.entry(entity.type_ref()).or_default();
        *count = count.wrapping_sub(1);
    }

    pub(crate) fn game_alive(
        &self,
        ares: bool,
        short_game: bool,
        base_units: impl IntoIterator<Item = Option<InternedId>>,
        build_refinery_2: Option<InternedId>,
        foot_present: impl Fn(EntityCategory) -> bool,
    ) -> bool {
        if ares {
            if self.keep_alive != 0 {
                return true;
            }
            if short_game {
                return base_units
                    .into_iter()
                    .flatten()
                    .any(|unit| self.unit_types.get(&unit).copied().unwrap_or(0) != 0);
            }
            [
                (EntityCategory::Unit, self.active_units()),
                (EntityCategory::Infantry, self.active_infantry()),
                (EntityCategory::Aircraft, self.active_aircraft()),
            ]
            .into_iter()
            .any(|(category, total)| total != 0 && foot_present(category))
        } else if short_game {
            let mut units = base_units.into_iter();
            let mut tracked = || {
                units
                    .next()
                    .flatten()
                    .map_or(0, |unit| self.unit_types.get(&unit).copied().unwrap_or(0))
            };
            let first = tracked();
            let second = tracked();
            let third = tracked();
            let base = second.wrapping_add(third).wrapping_add(first);
            self.buildings > 0 || base > 0
        } else {
            let refinery = build_refinery_2.map_or(0, |refinery| {
                self.active_building_types
                    .get(&refinery)
                    .copied()
                    .unwrap_or(0)
            });
            self.buildings
                .wrapping_add(self.active_units())
                .wrapping_add(self.active_infantry())
                .wrapping_add(self.active_aircraft())
                .wrapping_add(refinery)
                != 0
        }
    }

    pub fn buildings(&self) -> i32 {
        self.buildings
    }

    pub fn observer_units(&self) -> i32 {
        wrapping_total(&self.aircraft_types)
            .wrapping_add(self.infantry)
            .wrapping_add(self.buildings)
            .wrapping_add(self.vehicles)
    }

    pub(crate) fn units_destroyed(&self) -> bool {
        self.active_units() <= 0 && self.active_infantry() <= 0
    }

    pub(crate) fn all_destroyed(&self) -> bool {
        self.buildings <= 0 && self.units_destroyed()
    }
}

impl Simulation {

    pub(crate) fn account_infantry_absorber_entry(
        substrate: &mut ObjectSubstrate,
        houses: &mut Houses,
        stable_id: u64,
    ) {
        let Some(owner) = substrate
            .entities
            .get(stable_id)
            .filter(|entity| entity.category() == EntityCategory::Infantry)
            .map(GameEntity::owner)
        else {
            return;
        };
        let (Some(entity), Some(house)) = (
            substrate.entities.get_mut(stable_id),
            houses.get_mut(&owner),
        ) else {
            return;
        };
        house.tracking_mut(WRITE).absorber_entry(entity);
    }

    pub(crate) fn restore_absorbed_infantry_tracking(
        substrate: &mut ObjectSubstrate,
        houses: &mut Houses,
        stable_id: u64,
    ) {
        let Some(owner) = substrate
            .entities
            .get(stable_id)
            .filter(|entity| entity.category() == EntityCategory::Infantry)
            .map(GameEntity::owner)
        else {
            return;
        };
        let (Some(entity), Some(house)) = (
            substrate.entities.get_mut(stable_id),
            houses.get_mut(&owner),
        ) else {
            return;
        };
        house.tracking_mut(WRITE).restore_absorbed_infantry(entity);
    }
}

impl crate::sim::world::ObjectSubstrate {

    pub(crate) fn set_infantry_absorber_entry(&mut self, stable_id: u64, absorbed: bool) {
        if let Some(entity) = self
            .entities
            .get_mut(stable_id)
            .filter(|entity| entity.category() == EntityCategory::Infantry)
        {
            entity
                .house_tracking_latches_mut(WRITE)
                .set_absorbed(absorbed);
        }
    }
}

fn wrapping_total(counts: &BTreeMap<InternedId, i32>) -> i32 {
    counts
        .values()
        .fold(0, |total, &count| total.wrapping_add(count))
}

#[cfg(any(test, feature = "test-support"))]
impl HouseTracking {

    pub fn set_buildings_for_test(&mut self, buildings: i32) {
        self.buildings = buildings;

        if crate::rules::ares_switch::ares_way() {
            self.keep_alive = buildings;
            self.keep_alive_buildings = buildings;
        }
    }

    pub(crate) fn set_naval_land_for_test(&mut self, vehicles: i32, navy: i32, infantry: i32) {
        self.vehicles = vehicles;
        self.navy = navy;
        self.infantry = infantry;
    }

    pub(crate) fn set_economy_for_test(
        &mut self,
        gatherers: i32,
        destinations: i32,
        war_factories: i32,
    ) {
        self.resource_gatherers = gatherers;
        self.resource_destinations = destinations;
        self.war_factories = war_factories;
    }

    pub(crate) fn units_for_test(&self) -> i32 {
        self.unit_types.values().sum()
    }

    pub(crate) fn set_active_units_for_test(&mut self, units: i32) {
        self.active_unit_types = BTreeMap::from([(InternedId::default(), units)]);
    }

    pub(crate) fn active_for_test(&self) -> (i32, i32, i32) {
        (
            self.active_units(),
            self.active_infantry(),
            self.active_aircraft(),
        )
    }

    pub(crate) fn set_owned_for_test(
        &mut self,
        category: EntityCategory,
        type_id: InternedId,
        count: i32,
    ) {
        let counts = match category {
            EntityCategory::Unit => &mut self.unit_types,
            EntityCategory::Structure => &mut self.building_types,
            EntityCategory::Infantry => &mut self.infantry_types,
            EntityCategory::Aircraft => &mut self.aircraft_types,
        };
        counts.insert(type_id, count);
    }

    pub(crate) fn set_active_for_test(
        &mut self,
        category: EntityCategory,
        type_id: InternedId,
        count: i32,
    ) {
        let counts = match category {
            EntityCategory::Unit => &mut self.active_unit_types,
            EntityCategory::Infantry => &mut self.active_infantry_types,
            EntityCategory::Aircraft => &mut self.active_aircraft_types,
            EntityCategory::Structure => &mut self.active_building_types,
        };
        counts.insert(type_id, count);
    }

    pub(crate) fn set_for_test(
        &mut self,
        buildings: i32,
        unit_types: &[(InternedId, i32)],
        active: (i32, i32, i32),
        active_building_types: &[(InternedId, i32)],
    ) {
        self.set_buildings_for_test(buildings);
        self.unit_types = unit_types.iter().copied().collect();

        let untyped = |total: i32| BTreeMap::from([(InternedId::default(), total)]);
        self.active_unit_types = untyped(active.0);
        self.active_infantry_types = untyped(active.1);
        self.active_aircraft_types = untyped(active.2);
        self.active_building_types = active_building_types.iter().copied().collect();
    }
}

#[cfg(all(test, tests_sim_h_o))]
#[path = "house_tracking_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_h_o))]
#[path = "house_storage_capacity_tests.rs"]
mod storage_capacity_tests;

#[cfg(all(test, tests_sim_h_o))]
#[path = "ares_house_survival_tests.rs"]
mod ares_survival_tests;
