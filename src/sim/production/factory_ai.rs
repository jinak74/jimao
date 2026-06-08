use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectCategory;
use crate::rules::object_type::ObjectType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::ai_base_building::{self, BuildingExit};
use crate::sim::ai_unit_choice::UnitChoiceKind;
use crate::sim::intern::InternedId;
use crate::sim::timer::CdTimer;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;

use super::factory::{FactoryHolder, PRODUCTION_STEPS};
use super::factory_lifecycle::{
    BuiltObject, abandon_production, record_last_built, start_active_production,
};
use super::production_queue::exit_produced_object;
use super::production_tech::production_category_for_object;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::production::ProductionState;
use crate::sim::world::CallFollowUps;
use crate::sim::world::cost_of;
use crate::sim::world::entity_object_type;

pub(crate) fn factory_ai(
    sim: &mut Simulation,
    rules: &RuleSet,
    building: u64,
    overlay_registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    let Some(owner) = sim.substrate.entities.get(building).map(|b| b.owner()) else {
        return;
    };
    exit_finished_object(sim, rules, building, owner, overlay_registry, effects);

    let Some(entity) = sim.substrate.entities.get(building) else {
        return;
    };
    let production = sim
        .houses
        .get(&owner)
        .is_some_and(|house| house.ai_activation().production);
    if !production || entity.constructing_or_selling() {
        return;
    }

    let Some(factory_rtti) = sim
        .substrate
        .entities
        .get(building)
        .and_then(|entity| entity_object_type(&sim.interner, entity, rules))
        .map(|ty| ty.factory_rtti())
        .filter(|&factory| factory != 0)
    else {
        return;
    };
    if sim
        .production
        .factories()
        .building_factory(building)
        .is_some()
    {
        abandon_stopped_factory(
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.production,
            sim.session.binary_frame(),
            building,
            owner,
        );
        sim.apply_call_follow_ups(rules, effects);
        return;
    }

    start_factory(sim, rules, building, owner, factory_rtti, effects);
}

fn exit_finished_object(
    sim: &mut Simulation,
    rules: &RuleSet,
    building: u64,
    owner: InternedId,
    overlay_registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    let Some(product) = sim
        .production
        .factories()
        .building_factory(building)
        .filter(|factory| factory.progress() >= PRODUCTION_STEPS)
        .and_then(|factory| factory.object())
        .map(|object| object.entity_id)
    else {
        return;
    };
    if !placement_wait_over(
        &sim.substrate.entities,
        sim.session.binary_frame(),
        building,
    ) {
        return;
    }
    let Some(product) = product else {
        return;
    };
    let Some(product_type) = sim
        .substrate
        .entities
        .get(product)
        .and_then(|entity| entity_object_type(&sim.interner, entity, rules))
    else {
        return;
    };
    let is_building = product_type.category == ObjectCategory::Building;
    let exit = exit_produced_object(
        sim,
        rules,
        building,
        product,
        (0, 0),
        overlay_registry,
        effects,
    );
    if !is_building && exit == BuildingExit::Placed {
        sim.note_mission_spawned_entities();
    }
    match exit {
        BuildingExit::Placed => {

            let object = BuiltObject::capture(&sim.substrate.entities, product);
            record_last_built(
                &sim.interner,
                &mut sim.sound_events,
                &mut sim.houses,
                rules,
                owner,
                object,
            );


            sim.production
                .edit_factories()
                .remove_building_factory(building);
        }
        BuildingExit::TryLater => {
            let frame = sim.session.binary_frame() as i32;
            let delay = rules.general.placement_delay_frames();
            if let Some(entity) = sim.substrate.entities.get_mut(building) {
                entity.building.ai_placement_timer.restart(frame, delay);
            }
        }
        BuildingExit::Failed => {

            let naval_building = sim
                .substrate
                .entities
                .get(product)
                .and_then(|entity| entity_object_type(&sim.interner, entity, rules))
                .is_some_and(|ty| ty.category == ObjectCategory::Building && ty.naval);
            if naval_building && let Some(house) = sim.houses.get_mut(&owner) {
                house.ai_production_mut().forbid_naval();
            }
            abandon_production(
                &mut sim.substrate.call_follow_ups,
                &sim.production,
                FactoryHolder::Building(building),
                owner,
            );
            sim.apply_call_follow_ups(rules, effects);
        }
    }
}

fn abandon_stopped_factory(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    production: &ProductionState,
    binary_frame: u32,
    building: u64,
    owner: InternedId,
) {
    if !placement_wait_over(entities, binary_frame, building) {
        return;
    }
    let stopped = production
        .factories()
        .building_factory(building)
        .is_some_and(|factory| !factory.view().is_running());
    if stopped {
        abandon_production(
            &mut *call_follow_ups,
            production,
            FactoryHolder::Building(building),
            owner,
        );
    }
}

fn start_factory(
    sim: &mut Simulation,
    rules: &RuleSet,
    building: u64,
    owner: InternedId,
    factory_rtti: i32,
    effects: &mut FrameEffects<'_>,
) {

    let factory_naval = sim
        .substrate
        .entities
        .get(building)
        .and_then(|entity| entity_object_type(&sim.interner, entity, rules))
        .is_some_and(|ty| ty.naval);

    if !parallel_start_allowed(
        &mut sim.houses,
        rules,
        building,
        owner,
        factory_rtti,
        factory_naval,
    ) {
        return;
    }
    if crate::sim::credit_income::available_money(&sim.houses, owner) <= 10 {
        return;
    }
    let Some(object) = ai_base_building::suggest_new_object(
        &sim.houses,
        rules,
        owner,
        factory_rtti,
        factory_naval,
    ) else {
        return;
    };

    if rules.npatch()
        && (ai_build_limit_blocks(
            &sim.interner,
            &sim.houses,
            rules,
            owner,
            object,
            object.aibuild_limit,
        ) || rules.general.enable_ai_build_limitation
            && ai_build_limit_blocks(
                &sim.interner,
                &sim.houses,
                rules,
                owner,
                object,
                object.build_limit,
            ))
    {
        clear_aibuild_limit_choice(&mut sim.houses, owner, object, rules.npatch());
        return;
    }

    if rules.general.disable_parallel_ai_queues
        && !sim.houses.get_mut(&owner).is_some_and(|house| {
            house
                .ai_production_mut()
                .reserve_parallel(object.category, object.naval)
        })
    {
        return;
    }
    if object.category == ObjectCategory::Vehicle && object.naval != factory_naval {
        return;
    }

    let type_id = sim.interner.intern(&object.id);
    let category = production_category_for_object(object);
    let cost = cost_of(&sim.interner, &sim.houses, owner, object, rules);

    sim.production
        .create_building_factory(building, owner, category, type_id, cost);
    if start_active_production(
        sim,
        rules,
        FactoryHolder::Building(building),
        type_id,
        effects,
        false,
    )
    .is_none()
    {

        sim.production
            .edit_factories()
            .remove_building_factory(building);
    }
}

fn parallel_start_allowed(
    houses: &mut Houses,
    rules: &RuleSet,
    building: u64,
    owner: InternedId,
    factory_rtti: i32,
    naval: bool,
) -> bool {
    use crate::sim::ai_base_building::AiFactorySlot;
    use crate::sim::ai_unit_choice::UnitChoiceKind;
    let serial = rules.serial_ai_queues_act();
    if !serial && !rules.parallel_ai_queues_act() {
        return true;
    }
    let switches = rules.parallel_ai_queues();
    let Some(slot) = AiFactorySlot::for_producer(factory_rtti, naval) else {
        return true;
    };
    let current = houses
        .get(&owner)
        .and_then(|house| house.ai_production().parallel_factory(slot));
    let Some(current) = current else {
        if let Some(house) = houses.get_mut(&owner) {
            house
                .ai_production_mut()
                .set_parallel_factory(slot, Some(building));
        }
        return true;
    };
    if current == building {
        return true;
    }
    if serial {
        return false;
    }
    let category = match slot {
        AiFactorySlot::Building => ObjectCategory::Building,
        AiFactorySlot::Infantry => ObjectCategory::Infantry,
        AiFactorySlot::Vehicle | AiFactorySlot::Navy => ObjectCategory::Vehicle,
        AiFactorySlot::Aircraft => ObjectCategory::Aircraft,
    };
    if switches.forbids_category(category, naval) {
        return false;
    }
    let choice = match slot {
        AiFactorySlot::Building => rules.building_type_at(
            houses
                .get(&owner)
                .map_or(-1, |house| house.ai_production().building_choice()),
        ),
        AiFactorySlot::Infantry => choice_product(&*houses, rules, owner, UnitChoiceKind::Infantry),
        AiFactorySlot::Aircraft => choice_product(&*houses, rules, owner, UnitChoiceKind::Aircraft),
        AiFactorySlot::Vehicle | AiFactorySlot::Navy => {
            let Some(kind) = UnitChoiceKind::of(ObjectCategory::Vehicle, naval, rules.npatch())
            else {
                return true;
            };
            choice_product(&*houses, rules, owner, kind)
        }
    };
    !choice.is_some_and(|object| object.forbid_parallel_ai_queues)
}

fn choice_product<'r>(
    houses: &Houses,
    rules: &'r RuleSet,
    owner: InternedId,
    kind: crate::sim::ai_unit_choice::UnitChoiceKind,
) -> Option<&'r ObjectType> {
    let index = houses.get(&owner)?.ai_unit_choices().get(kind);
    rules.type_array_at(kind.category(), index)
}

fn placement_wait_over(entities: &EntityStore, binary_frame: u32, building: u64) -> bool {
    let frame = binary_frame as i32;
    entities
        .get(building)
        .is_some_and(|entity| entity.building.ai_placement_timer.expired(frame))
}

fn ai_build_limit_blocks(
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    object: &ObjectType,
    limit: i32,
) -> bool {
    let owned = interner
        .get(&object.id)
        .zip(houses.get(&owner))
        .map_or(0, |(type_id, house)| {
            house
                .tracking()
                .owned_count(EntityCategory::from(object.category), type_id)
        });
    if limit > 0 {
        return owned >= limit;
    }
    let produced = rules
        .type_array_index(object.category, &object.id)
        .zip(houses.get(&owner))
        .map_or(0, |(index, house)| {
            house.produced_count(object.category, index)
        });
    produced.wrapping_neg() <= limit || owned.wrapping_neg() <= limit
}

fn clear_aibuild_limit_choice(
    houses: &mut Houses,
    owner: InternedId,
    object: &ObjectType,
    npatch: bool,
) {
    let Some(house) = houses.get_mut(&owner) else {
        return;
    };
    match UnitChoiceKind::of(object.category, object.naval, npatch) {
        Some(kind) => house.ai_unit_choices_mut().clear(kind),
        None => house.ai_production_mut().clear_building_choice(),
    }
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(transparent)]
pub(crate) struct AiPlacementTimer {
    timer: CdTimer,
}

impl AiPlacementTimer {

    pub(crate) fn timer(self) -> CdTimer {
        self.timer
    }

    fn restart(&mut self, frame: i32, delay: i32) {
        self.timer = CdTimer::started(frame, delay);
    }

    fn expired(self, frame: i32) -> bool {
        self.timer.expired(frame)
    }
}

pub(crate) fn detach_all(
    call_follow_ups: &mut CallFollowUps,
    production: &ProductionState,
    building: u64,
) {
    let Some(factory) = production.factories().building_factory(building) else {
        return;
    };
    let owner = factory.owner();
    abandon_production(
        call_follow_ups,
        production,
        FactoryHolder::Building(building),
        owner,
    );
}

#[cfg(all(test, tests_sim_production))]
#[path = "factory_ai_tests.rs"]
mod tests;
