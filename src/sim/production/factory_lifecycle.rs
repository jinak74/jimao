use super::CancelOutcome;
use super::can_build::{check_build_limit, find_factory};
use super::factory::{
    AbandonedObject, EnqueueOutcome, FactoryHolder, held_time_to_build, object_time_to_build,
};
use super::production_tech::{
    factory_category_for_building, production_category_for_object, strip_keeps,
};
use super::production_types::ProductionCategory;
use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::ai_unit_choice::UnitChoiceKind;
#[cfg(feature = "debug-tools")]
use crate::sim::cheats::debug_flags_for;
#[cfg(feature = "debug-tools")]
use crate::sim::cheats::trainer_owner;
use crate::sim::command::CommandRefusal;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::intern::{InternKey, InternedId};
use crate::sim::movement::ground_pose::Position;
use crate::sim::power_system::PowerStates;
use crate::sim::production::ProductionState;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::LifecycleOutput;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::cost_of;
use crate::sim::world::encode_selected_production_record;
use crate::sim::world::entity_object_type;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::lifecycle::raise_factory_building_limbo;
use crate::sim::world::lifecycle::restore_factory_building_limbo;
use crate::sim::world::{SimSoundEvent, Simulation};

struct HouseFactoryAbandonment {
    owner: InternedId,
    category: ProductionCategory,
    construction_order: u64,
    held_building: Option<u64>,
}

impl HouseFactoryAbandonment {
    fn capture(
        entities: &EntityStore,
        production: &ProductionState,
        owner: InternedId,
        category: ProductionCategory,
    ) -> Option<Self> {
        let factory = production.factories().view(owner, category)?;
        Some(Self {
            owner,
            category,
            construction_order: factory.construction_order(),

            held_building: factory.object.and_then(|object| object.entity_id).filter(
                |&stable_id| {
                    entities
                        .get(stable_id)
                        .is_some_and(|entity| entity.category() == EntityCategory::Structure)
                },
            ),
        })
    }

    fn begin(
        &self,
        session: &ScenarioSession,
        lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    ) {
        if session.current_house() == Some(self.owner) {
            lifecycle_outputs.emit(
                crate::sim::world::LifecycleOutput::ProductionFactoryAbandoning {
                    owner: self.owner,
                    category: self.category,
                    construction_order: self.construction_order,
                    held_building: self.held_building,
                },
            );
        }
    }

    fn finish(
        self,
        session: &ScenarioSession,
        lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    ) {
        if session.current_house() == Some(self.owner) {
            lifecycle_outputs.emit(
                crate::sim::world::LifecycleOutput::ProductionFactoryUnlinked {
                    owner: self.owner,
                    category: self.category,
                    construction_order: self.construction_order,
                },
            );
        }
    }
}

pub fn enqueue_by_type<'k>(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: impl Into<InternKey<'k>>,
    type_id: impl Into<InternKey<'k>>,
    effects: &mut FrameEffects<'_>,
    force: bool,
) -> Result<(), CommandRefusal> {
    let Some(obj) = sim.interner.key_object_type(type_id.into(), rules) else {
        return Err(CommandRefusal::Other);
    };
    let Some(selection) = super::ProductionSelection::for_type(rules, obj) else {
        return Err(CommandRefusal::Other);
    };
    enqueue_selected(sim, rules, owner, selection, effects, force)
}

pub(crate) fn enqueue_selected<'k>(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: impl Into<InternKey<'k>>,
    selection: super::ProductionSelection,
    effects: &mut FrameEffects<'_>,
    force: bool,
) -> Result<(), CommandRefusal> {
    let Some(obj) = selection.object_type(rules) else {
        return Err(CommandRefusal::Other);
    };
    let Some(category) = selection.category(rules) else {
        return Err(CommandRefusal::Other);
    };
    let type_id = obj.id.as_str();
    let owner_id = sim.interner.intern_key(owner.into());

    if sim.session.current_house() == Some(owner_id) {
        sim.lifecycle_outputs.emit(
            crate::sim::world::LifecycleOutput::ProductionBeginAttempted {
                owner: owner_id,
                category,
                naval: selection.naval,
            },
        );
    }
    let held_start = if find_factory(
        &sim.substrate.entities,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.production,
        &sim.session,
        &sim.debug_tools,
        &sim.houses,
        &sim.trigger_runtime,
        rules,
        owner_id,
        obj,
        false,
        true,
        true,
    )
    .is_some()
    {
        false
    } else if force
        && find_factory(
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            &sim.trigger_runtime,
            rules,
            owner_id,
            obj,
            true,
            false,
            true,
        )
        .is_some()
    {

        true
    } else {
        return Err(CommandRefusal::Prerequisite);
    };
    let type_interned = sim.interner.intern(type_id);
    let building = obj.category == ObjectCategory::Building;
    let building_production_queue = rules.general.building_production_queue;

    if selection.rtti == 7
        && !building_production_queue
        && sim
            .production
            .factories()
            .view(owner_id, category)
            .is_some_and(|factory| factory.is_running())
    {
        return Err(CommandRefusal::QueueFull);
    }
    if let Some((active, suspended)) = sim.production.factories().active_object(owner_id, category)
        && active == type_interned
        && suspended
    {

        let time_to_build = sim
            .production
            .factories()
            .view(owner_id, category)
            .and_then(|factory| factory.object)
            .map_or(0, |held| {
                held_time_to_build(
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.houses,
                    &sim.power_states,
                    rules,
                    held,
                )
            });
        let frame = sim.session.binary_frame();
        let money = crate::sim::credit_income::available_money(&sim.houses, owner_id);
        sim.production.edit_factories().resume(
            FactoryHolder::House(owner_id, category),
            time_to_build,
            frame,
            held_start,
            money,
        );
        publish_cameo_factory_link(
            &sim.production,
            &sim.session,
            &mut sim.lifecycle_outputs,
            owner_id,
            category,
            type_interned,
        );
        return Ok(());
    }

    let holder = FactoryHolder::House(owner_id, category);

    if building
        && !building_production_queue
        && let Some(abandoned) = sim.production.factories().pending_abandonment(holder)
    {
        settle_abandoned(sim, rules, owner_id, holder, abandoned, effects);
    }
    let cost = cost_of(&sim.interner, &sim.houses, owner_id, obj, rules);
    let at_build_limit = check_build_limit(
        &sim.substrate.entities,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.production,
        &sim.session,
        &sim.debug_tools,
        &sim.houses,
        &sim.trigger_runtime,
        rules,
        owner_id,
        obj,
    );
    let outcome = sim.production.enqueue(
        owner_id,
        category,
        type_interned,
        cost,
        rules.general.maximum_queued_objects,
        at_build_limit,
        force,
    );
    if outcome == EnqueueOutcome::AppendRefused {
        sim.sound_events
            .emit(SimSoundEvent::ProductionRefused { owner: owner_id });
        return Err(CommandRefusal::QueueFull);
    }
    if outcome == EnqueueOutcome::Started {
        start_active_production(
            sim,
            rules,
            FactoryHolder::House(owner_id, category),
            type_interned,
            effects,
            held_start,
        )
        .expect("validated StartProduction type must construct one Techno");
    }
    Ok(())
}

pub(crate) fn suspend_production<'k>(
    interner: &StringInterner,
    production: &mut ProductionState,
    session: &ScenarioSession,
    owner: impl Into<InternKey<'k>>,
    category: ProductionCategory,
) -> bool {
    let Some(owner_id) = interner.key_id(owner.into()) else {
        return false;
    };
    let frame = session.binary_frame();
    production
        .edit_factories()
        .suspend(owner_id, category, frame, true)
}

pub(super) fn start_active_production(
    sim: &mut Simulation,
    rules: &RuleSet,
    holder: FactoryHolder,
    type_id: InternedId,
    effects: &mut FrameEffects<'_>,
    held_start: bool,
) -> Option<u64> {
    let (owner_id, category) = sim
        .production
        .factories()
        .factory(holder)
        .map(|factory| (factory.owner(), factory.category()))?;
    let obj = sim
        .interner
        .object_type_in_category(type_id, category.object_category(), rules)?;

    let stable_id =
        sim.construct_resolved_object_limbo_at_height(obj, owner_id, 0, 0, 0, 0, rules, effects)?;

    let product_owner = sim.substrate.entities.get(stable_id)?.owner();
    let start_price = cost_of(&sim.interner, &sim.houses, product_owner, obj, rules);
    let linked = sim
        .production
        .edit_factories()
        .link_active_entity(holder, stable_id, start_price);
    if linked != Some(stable_id) {
        let _ = sim.discard_constructed_limbo(stable_id, rules, effects);
        return None;
    }
    sim.substrate
        .entities
        .get_mut(stable_id)?
        .record_production_start_price(start_price);
    let time_to_build = object_time_to_build(
        &sim.interner,
        &sim.houses,
        &sim.power_states,
        rules,
        owner_id,
        obj,
    );
    let frame = sim.session.binary_frame();
    let money = crate::sim::credit_income::available_money(&sim.houses, owner_id);
    sim.production
        .edit_factories()
        .resume(holder, time_to_build, frame, held_start, money);
    if let FactoryHolder::House(owner, category) = holder {
        publish_cameo_factory_link(
            &sim.production,
            &sim.session,
            &mut sim.lifecycle_outputs,
            owner,
            category,
            type_id,
        );
    }
    Some(stable_id)
}

fn publish_cameo_factory_link(
    production: &ProductionState,
    session: &ScenarioSession,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    owner: InternedId,
    category: ProductionCategory,
    type_id: InternedId,
) {
    if session.current_house() != Some(owner) {
        return;
    }
    if let Some(factory) = production.factories().view(owner, category) {
        lifecycle_outputs.emit(
            crate::sim::world::LifecycleOutput::ProductionFactoryLinked {
                owner,
                type_id,
                category,
                construction_order: factory.construction_order(),
            },
        );
    }
}

pub(crate) fn settle_abandoned(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner_id: InternedId,
    holder: FactoryHolder,
    abandoned: AbandonedObject,
    effects: &mut FrameEffects<'_>,
) {

    if rules.npatch()
        && let Some((owner, category, naval)) = abandoned.entity_id.and_then(|id| {
            let entity = sim.substrate.entities.get(id)?;
            let ty = entity_object_type(&sim.interner, entity, rules)?;
            Some((entity.owner(), ty.category, ty.naval))
        })
        && let Some(house) = sim.houses.get_mut(&owner)
    {
        house.ai_production_mut().release_parallel(category, naval);
    }
    let category = sim
        .production
        .factories()
        .factory(holder)
        .map(|factory| factory.category());
    if let Some(category) = category {
        refund_abandoned(
            &sim.substrate.entities,
            &sim.interner,
            &mut sim.houses,
            rules,
            owner_id,
            category,
            &abandoned,
        );
    }
    clear_abandoned_parallel_factory(
        &sim.interner,
        &mut sim.houses,
        rules,
        holder,
        owner_id,
        abandoned.type_id,
    );
    let category = category.map(ProductionCategory::object_category);

    let naval = sim
        .object_type(abandoned.type_id, rules)
        .is_some_and(|ty| ty.naval);
    sim.production
        .edit_factories()
        .reset_for_abandon(holder, sim.session.binary_frame());
    if let Some(category) = category
        && let Some(house) = sim.houses.get_mut(&owner_id)
        && !house.is_controlled_by_human(sim.session.rule_policy())
    {
        match UnitChoiceKind::of(category, naval, rules.npatch()) {
            Some(kind) => house.ai_unit_choices_mut().clear(kind),
            None => house.ai_production_mut().clear_building_choice(),
        }
    }

    sim.with_object_placement_scope(|sim| {
        if let Some(entity_id) = abandoned.entity_id {
            let discarded = sim.discard_constructed_limbo(entity_id, rules, effects);
            debug_assert!(
                discarded,
                "AbandonProduction destroys the held limbo object"
            );
        }
        sim.production.edit_factories().finish_abandon(holder);
    });
}

pub(crate) fn abandon_house_factories(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    effects: &mut FrameEffects<'_>,
) {
    for holder in sim.production.factories().owner_holders_last_first(owner) {
        abandon_production(
            &mut sim.substrate.call_follow_ups,
            &sim.production,
            holder,
            owner,
        );
        sim.apply_call_follow_ups(rules, effects);
    }
}

pub(super) fn abandon_production(
    call_follow_ups: &mut CallFollowUps,
    production: &ProductionState,
    holder: FactoryHolder,
    owner: InternedId,
) {
    if let Some(abandoned) = production.factories().pending_abandonment(holder) {
        call_follow_ups.push(crate::sim::world::CallFollowUp::SettleAbandoned {
            owner,
            holder,
            abandoned,
        });
    }
    call_follow_ups.push(crate::sim::world::CallFollowUp::DeleteFactory { holder });
}

fn clear_abandoned_parallel_factory(
    interner: &StringInterner,
    houses: &mut Houses,
    rules: &RuleSet,
    holder: FactoryHolder,
    owner: InternedId,
    type_id: InternedId,
) {
    let serial = rules.serial_ai_queues_act();
    if !serial && !(matches!(holder, FactoryHolder::Building(_)) && rules.parallel_ai_queues_act())
    {
        return;
    }
    let product = interner.object_type(type_id, rules).map(|object| {
        (
            object.category,
            object.naval,
            object.forbid_parallel_ai_queues,
        )
    });
    let Some((category, naval, forbidden)) = product else {
        return;
    };
    if !serial && !forbidden && !rules.parallel_ai_queues().forbids_category(category, naval) {
        return;
    }
    let slot = crate::sim::ai_base_building::AiFactorySlot::for_product(category, naval);
    if let Some(house) = houses.get_mut(&owner) {
        house.ai_production_mut().set_parallel_factory(slot, None);
    }
}

fn refund_abandoned(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &mut Houses,
    rules: &RuleSet,
    owner_id: InternedId,
    category: ProductionCategory,
    abandoned: &AbandonedObject,
) {

    let (cost_owner, object) = abandoned
        .entity_id
        .and_then(|id| entities.get(id))
        .map_or_else(
            || {
                (
                    owner_id,
                    interner.object_type_in_category(
                        abandoned.type_id,
                        category.object_category(),
                        rules,
                    ),
                )
            },
            |entity| (entity.owner(), entity_object_type(interner, entity, rules)),
        );
    let Some(object) = object else {
        return;
    };
    let refund =
        cost_of(interner, &*houses, cost_owner, object, rules).wrapping_sub(abandoned.balance);
    crate::sim::credit_income::add_credits(&mut *houses, owner_id, refund);
}

#[derive(Debug, Clone, Copy)]
pub enum ProductionCancellation<'a> {
    Type { type_id: InternKey<'a>, naval: bool },
    Category(ProductionCategory),
    Selected(super::ProductionSelection),
}

pub fn cancel_production_for_owner<'k>(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: impl Into<InternKey<'k>>,
    request: ProductionCancellation<'_>,
    all: bool,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let request = match request {
        ProductionCancellation::Type { type_id, naval } => {
            let Some(object) = sim.interner.key_object_type(type_id, rules) else {
                return false;
            };
            let Some(mut selection) = super::ProductionSelection::for_type(rules, object) else {
                return false;
            };

            selection.naval = naval;
            ProductionCancellation::Selected(selection)
        }
        request => request,
    };
    let (category, type_id, build_cat) = match request {
        ProductionCancellation::Selected(selection) => {
            let Some(category) = selection.category(rules) else {
                return false;
            };

            if selection.type_index == -1 {
                (category, None, None)
            } else {
                let Some(object) = selection.object_type(rules) else {
                    return false;
                };
                (
                    category,
                    Some(sim.interner.intern(&object.id)),
                    object
                        .build_cat
                        .filter(|_| object.category == ObjectCategory::Building),
                )
            }
        }
        ProductionCancellation::Type { .. } => unreachable!("normalized the type selector above"),
        ProductionCancellation::Category(category) => (category, None, None),
    };
    let owner_id = sim.interner.intern_key(owner.into());
    let abandonment = HouseFactoryAbandonment::capture(
        &sim.substrate.entities,
        &sim.production,
        owner_id,
        category,
    );
    let building_queue = rules.general.building_production_queue;
    let outcome = sim.production.edit_factories().cancel_one(
        owner_id,
        category,
        type_id,
        all,
        build_cat,
        building_queue,
    );
    match outcome {
        CancelOutcome::NoMatch => false,
        CancelOutcome::QueuedRemoved => true,
        CancelOutcome::AdmittedEmpty | CancelOutcome::AbandonedActive(_) => {
            let abandonment = abandonment.expect("admitted House abandon has a Factory");
            abandonment.begin(&sim.session, &mut sim.lifecycle_outputs);
            if let CancelOutcome::AbandonedActive(object) = outcome {
                settle_abandoned(
                    sim,
                    rules,
                    owner_id,
                    FactoryHolder::House(owner_id, category),
                    object,
                    effects,
                );
            }
            abandonment.finish(&sim.session, &mut sim.lifecycle_outputs);
            finish_house_abandon(sim, rules, owner_id, category, effects);
            true
        }
    }
}

fn finish_house_abandon(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner_id: InternedId,
    category: ProductionCategory,
    effects: &mut FrameEffects<'_>,
) {
    let queued = sim
        .production
        .factories()
        .view(owner_id, category)
        .is_some_and(|factory| !factory.queue.is_empty());
    if queued {
        start_next_queued(sim, rules, owner_id, category, effects);
    } else {
        sim.production
            .delete_factory(FactoryHolder::House(owner_id, category));
    }
}

pub(super) fn start_next_queued(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    category: ProductionCategory,
    effects: &mut FrameEffects<'_>,
) {
    if let Some(type_id) = sim
        .production
        .edit_factories()
        .start_next_queued(owner, category)
    {

        if let Some(object) =
            sim.interner
                .object_type_in_category(type_id, category.object_category(), rules)
            && let Some(selection) = super::ProductionSelection::for_type(rules, object)
        {
            let _ = enqueue_selected(sim, rules, owner, selection, effects, true);
        }
    }
}

pub(super) fn active_entity_id(
    entities: &EntityStore,
    production: &ProductionState,
    owner_id: InternedId,
    category: ProductionCategory,
) -> Option<u64> {
    production
        .factories()
        .view(owner_id, category)
        .and_then(|view| view.object.and_then(|object| object.entity_id))
        .filter(|&stable_id| entities.contains(stable_id))
}

pub(super) fn publish_completion(
    interner: &StringInterner,
    production: &mut ProductionState,
    sound_events: &mut FrameChannel<SimSoundEvent>,
    rules: &RuleSet,
    owner: InternedId,
    category: ProductionCategory,
) {
    let Some(type_id) = production
        .factories()
        .view(owner, category)
        .and_then(|view| view.object.map(|object| object.type_id))
    else {
        return;
    };
    if !production
        .edit_factories()
        .account_completed_object_once(owner, category)
    {
        return;
    }
    if interner
        .object_type_in_category(type_id, category.object_category(), rules)
        .is_some_and(|object| object.category == ObjectCategory::Building)
    {
        sound_events.emit(SimSoundEvent::BuildingComplete { owner, type_id });
    }
}

pub(in crate::sim) fn release_delivered_mobile(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    category: ProductionCategory,
    cancellation: ProductionCancellation<'_>,
    effects: &mut FrameEffects<'_>,
) {
    let product = sim
        .production
        .factories()
        .view(owner, category)
        .and_then(|factory| factory.object)
        .map(|object| {
            object
                .entity_id
                .expect("a factory product owns its constructed identity")
        });
    sim.production.edit_factories().complete_production(
        owner,
        category,
        sim.session.binary_frame(),
    );
    let _ = cancel_production_for_owner(sim, rules, owner, cancellation, false, effects);

    if let Some(product) = product {
        let object = BuiltObject::capture(&sim.substrate.entities, product);
        record_last_built(
            &sim.interner,
            &mut sim.sound_events,
            &mut sim.houses,
            rules,
            owner,
            object,
        );

    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct BuiltObject {
    type_id: InternedId,
    category: ObjectCategory,
    location: Position,
}

impl BuiltObject {
    pub(super) fn capture(entities: &EntityStore, product: u64) -> Self {
        let entity = entities.get(product).unwrap_or_else(|| {
            panic!("successfully produced object {product} must remain available for recording")
        });
        Self {
            type_id: entity.type_ref(),
            category: entity.category().into(),
            location: entity.position,
        }
    }
}

pub(super) fn record_last_built(
    interner: &StringInterner,
    sound_events: &mut FrameChannel<SimSoundEvent>,
    houses: &mut Houses,
    rules: &RuleSet,
    owner: InternedId,
    object: BuiltObject,
) {
    let type_id = object.type_id;
    let Some(ty) = interner.object_type_in_category(type_id, object.category, rules) else {
        return;
    };
    let (category, scores) = (ty.category, !ty.dont_score);
    let sound = ty
        .create_sound()
        .or_else(|| match category {
            ObjectCategory::Vehicle => rules.general.create_unit_sound(),
            ObjectCategory::Infantry => rules.general.create_infantry_sound(),
            ObjectCategory::Aircraft => rules.general.create_aircraft_sound(),
            ObjectCategory::Building => None,
        })
        .map(|sound| rules.sound_name(sound));
    let type_index = interner
        .type_array_index(type_id, category, rules)
        .expect("a produced object belongs to its class Type registry");
    if let Some(house) = houses.get_mut(&owner) {
        house.record_built_type(category, type_index);
        if scores {
            house.record_scored_production(category, type_index);
        }
    }
    if let Some(sound) = sound {
        sound_events.emit(SimSoundEvent::voc_at(sound, &object.location));
    }
    if let Some(house) = houses.get_mut(&owner) {
        house.request_tech_recheck();
    }
}

pub(super) fn refund_failed_delivery(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    cancellation: ProductionCancellation<'_>,
    effects: &mut FrameEffects<'_>,
) {
    let _ = cancel_production_for_owner(sim, rules, owner, cancellation, false, effects);
}

pub(super) struct ReadyFactoryObject {
    owner: InternedId,
    category: ProductionCategory,
    entity_id: u64,
}

impl ReadyFactoryObject {
    pub(super) fn entity_id(&self) -> u64 {
        self.entity_id
    }

    pub(super) fn complete_placement(
        &self,
        production: &mut ProductionState,
        session: &ScenarioSession,
    ) {
        production.edit_factories().complete_production(
            self.owner,
            self.category,
            session.binary_frame(),
        );
    }

    pub(super) fn abandon_after_placement(
        self,
        sim: &mut Simulation,
        rules: &RuleSet,
        selection: super::ProductionSelection,
        effects: &mut FrameEffects<'_>,
    ) {

        let _ = cancel_production_for_owner(
            sim,
            rules,
            self.owner,
            ProductionCancellation::Selected(selection),
            false,
            effects,
        );
    }
}

pub(super) fn ready_object(
    entities: &EntityStore,
    production: &ProductionState,
    owner: InternedId,
    category: ProductionCategory,
    type_id: InternedId,
) -> Option<ReadyFactoryObject> {
    let object = production
        .factories()
        .view(owner, category)?
        .complete_object()?;
    if object.type_id != type_id {
        return None;
    }
    let entity_id = object.entity_id.filter(|&id| entities.contains(id))?;
    Some(ReadyFactoryObject {
        owner,
        category,
        entity_id,
    })
}

pub fn ready_building_entity_for_owner(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    type_id: InternedId,
) -> Option<u64> {
    let object_type = sim.object_type(type_id, rules)?;
    if object_type.category != ObjectCategory::Building {
        return None;
    }
    let category = production_category_for_object(object_type);
    ready_object(
        &sim.substrate.entities,
        &sim.production,
        owner,
        category,
        type_id,
    )
    .map(|object| object.entity_id())
}

#[cfg(any(test, feature = "test-support"))]
pub fn complete_held_building_for_test(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    type_id: InternedId,
) -> u64 {
    let object = sim
        .object_type(type_id, rules)
        .expect("completed-building fixture type");
    let (category, cost) = (production_category_for_object(object), object.cost.max(0));
    assert_eq!(
        sim.production
            .enqueue(owner, category, type_id, cost, i32::MAX, false, false),
        EnqueueOutcome::Started,
        "the fixture arms one fresh factory head"
    );
    let held = start_active_production(
        sim,
        rules,
        FactoryHolder::House(owner, category),
        type_id,
        &mut FrameEffects::default(),
        false,
    )
    .expect("the fixture constructs its object at StartProduction");
    assert!(
        sim.production
            .factories_mut()
            .test_arm_ready(owner, category)
    );
    super::production_queue::publish_production_changes_for_tests(sim, rules, owner);
    assert!(
        sim.production
            .factories()
            .view(owner, category)
            .and_then(|factory| factory.complete_object())
            .is_some_and(|object| object.completion_accounted),
        "the Strip publishes the completed building"
    );
    held
}

#[cfg(any(test, feature = "test-support"))]
pub(in crate::sim) fn construct_active_factory_fixture(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    category: ProductionCategory,
    type_id: InternedId,
) -> Option<u64> {
    start_active_production(
        sim,
        rules,
        FactoryHolder::House(owner, category),
        type_id,
        &mut FrameEffects::default(),
        false,
    )
}

pub(in crate::sim) fn update_factory_queue(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    category: ProductionCategory,
    effects: &mut FrameEffects<'_>,
) {

    if rules.ares_form() && category == ProductionCategory::Building {
        update_factory_queue(sim, rules, owner, ProductionCategory::Defense, effects);
    }
    let queued: Vec<_> = sim
        .production
        .factories()
        .view(owner, category)
        .map(|factory| factory.queue.iter().map(|entry| entry.type_id).collect())
        .unwrap_or_default();
    for (index, type_id) in queued.into_iter().enumerate().rev() {
        let lost = sim
            .interner
            .object_type_in_category(type_id, category.object_category(), rules)
            .is_none_or(|object| {
                find_factory(
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.type_tech_levels,
                    &sim.production,
                    &sim.session,
                    &sim.debug_tools,
                    &sim.houses,
                    &sim.trigger_runtime,
                    rules,
                    owner,
                    object,
                    true,
                    false,
                    true,
                )
                .is_none()
            });
        if lost {
            sim.production
                .edit_factories()
                .remove_queued(owner, category, index);
        }
    }
    let active = sim
        .production
        .factories()
        .view(owner, category)
        .and_then(|factory| factory.object.map(|object| object.type_id));
    if active.is_some_and(|type_id| {
        sim.interner
            .object_type_in_category(type_id, category.object_category(), rules)
            .is_none_or(|object| {
                find_factory(
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.type_tech_levels,
                    &sim.production,
                    &sim.session,
                    &sim.debug_tools,
                    &sim.houses,
                    &sim.trigger_runtime,
                    rules,
                    owner,
                    object,
                    true,
                    false,
                    true,
                )
                .is_none()
            })
    }) {
        if let Some(abandoned) = sim
            .production
            .factories()
            .pending_abandonment(FactoryHolder::House(owner, category))
        {
            settle_abandoned(
                sim,
                rules,
                owner,
                FactoryHolder::House(owner, category),
                abandoned,
                effects,
            );
        }
        start_next_queued(sim, rules, owner, category, effects);
    } else if let Some(type_id) = active
        && let Some(object) =
            sim.interner
                .object_type_in_category(type_id, category.object_category(), rules)
    {

        if find_factory(
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            &sim.trigger_runtime,
            rules,
            owner,
            object,
            true,
            true,
            true,
        )
        .is_none()
        {
            let frame = sim.session.binary_frame();
            sim.production
                .edit_factories()
                .suspend(owner, category, frame, false);

        } else if sim
            .production
            .factories()
            .automatic_resume_pending(owner, category)
        {
            let time_to_build = sim
                .production
                .factories()
                .view(owner, category)
                .and_then(|factory| factory.object)
                .map_or(0, |held| {
                    held_time_to_build(
                        &sim.substrate.entities,
                        &sim.interner,
                        &sim.houses,
                        &sim.power_states,
                        rules,
                        held,
                    )
                });
            let frame = sim.session.binary_frame();
            let money = crate::sim::credit_income::available_money(&sim.houses, owner);
            sim.production.edit_factories().resume(
                FactoryHolder::House(owner, category),
                time_to_build,
                frame,
                false,
                money,
            );
        }
    }
    if sim
        .production
        .factories()
        .view(owner, category)
        .is_some_and(|factory| factory.object.is_none() && factory.queue.is_empty())
    {

        sim.production
            .delete_factory(FactoryHolder::House(owner, category));
    }
}

pub(in crate::sim) fn delete_building_factory(
    call_follow_ups: &mut CallFollowUps,
    production: &ProductionState,
    building: u64,
    game_active: bool,
) {
    if game_active {
        super::factory_ai::detach_all(call_follow_ups, production, building);
    }
    call_follow_ups.push(crate::sim::world::CallFollowUp::DeleteFactory {
        holder: FactoryHolder::Building(building),
    });
}

pub(in crate::sim) fn detach_building_production(
    sim: &mut Simulation,
    rules: &RuleSet,
    building: u64,
    effects: &mut FrameEffects<'_>,
) {
    super::factory_ai::detach_all(
        &mut sim.substrate.call_follow_ups,
        &sim.production,
        building,
    );
    sim.apply_call_follow_ups(rules, effects);
    let Some((owner, category, factory_rtti)) =
        sim.substrate.entities.get(building).and_then(|entity| {
            let object = entity_object_type(&sim.interner, entity, rules)?;
            Some((
                entity.owner(),
                factory_category_for_building(object)?,
                object.factory_rtti(),
            ))
        })
    else {
        return;
    };

    let categories = if category == ProductionCategory::Building {
        &[ProductionCategory::Building, ProductionCategory::Defense][..]
    } else {
        std::slice::from_ref(&category)
    };
    for &category in categories {
        let Some(type_id) = sim
            .production
            .factories()
            .view(owner, category)
            .and_then(|factory| factory.object.map(|object| object.type_id))
        else {
            continue;
        };
        let prior = raise_factory_building_limbo(&mut sim.substrate.entities, building);
        let selection = sim
            .interner
            .object_type_in_category(type_id, category.object_category(), rules)
            .filter(|object| {
                find_factory(
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.type_tech_levels,
                    &sim.production,
                    &sim.session,
                    &sim.debug_tools,
                    &sim.houses,
                    &sim.trigger_runtime,
                    rules,
                    owner,
                    object,
                    true,
                    false,
                    false,
                )
                .is_none()
            })
            .and_then(|object| {

                Some(super::ProductionSelection {
                    rtti: factory_rtti,
                    type_index: rules.type_array_index(object.category, &object.id)?,
                    naval: false,
                })
            });
        if let Some(selection) = selection {
            let _ = cancel_production_for_owner(
                sim,
                rules,
                owner,
                ProductionCancellation::Selected(selection),
                false,
                effects,
            );
        }
        restore_factory_building_limbo(&mut sim.substrate.entities, building, prior);
    }
}

pub(in crate::sim) fn step_factories(
    production: &mut ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &mut Houses,
) {
    #[cfg(not(feature = "debug-tools"))]
    let _ = debug_tools;
    let frame = session.binary_frame();
    production.edit_factories().step_all(&mut *houses, frame);
    #[cfg(feature = "debug-tools")]
    if let Some(owner) = trainer_owner(debug_tools)
        && debug_flags_for(session, debug_tools, &*houses, owner).instant_build
    {
        production.edit_factories().complete_now(
            &mut *houses,
            frame,
            owner,
            super::factory::ALL_FACTORY_KINDS,
        );
    }
}

pub(in crate::sim) fn recalculate_strips(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    owner: InternedId,
) -> Vec<crate::sim::command::CommandEnvelope> {
    use crate::sim::command::{CommandEnvelope, ProductionEvent};
    if !houses.get(&owner).is_some_and(|house| house.is_human()) {
        return Vec::new();
    }
    let mut abandons = Vec::new();
    for (category, types) in production.factories().house_build_types(owner) {
        let active = production
            .factories()
            .active_object(owner, category)
            .map(|(type_id, ..)| type_id);
        let kind = match category {
            ProductionCategory::Defense => ProductionCategory::Building,
            other => other,
        };
        let kind_factory = production.factories().view(owner, kind).is_some();
        for type_id in types {
            let object =
                interner.object_type_in_category(type_id, category.object_category(), rules);
            if let Some(object) = object
                && !strip_keeps(
                    entities,
                    interner,
                    type_tech_levels,
                    production,
                    session,
                    debug_tools,
                    houses,
                    triggers,
                    rules,
                    owner,
                    object,
                )
                && let Some(selection) = super::ProductionSelection::for_type(rules, object)
            {
                abandons.push((type_id, selection, active == Some(type_id), kind_factory));
            }
        }
    }
    // Each abandoned type can emit Abandon and AbandonAll.
    let mut events = Vec::with_capacity(abandons.len().saturating_mul(2));
    let execute_tick = session.tick().saturating_add(1);
    for (_, selection, own_factory, kind_factory) in abandons {
        for event in [
            own_factory.then_some(ProductionEvent::Abandon),
            kind_factory.then_some(ProductionEvent::AbandonAll),
        ]
        .into_iter()
        .flatten()
        {
            if let Some(record) =
                encode_selected_production_record(session, houses, owner, event, selection)
            {
                events.push(CommandEnvelope::synchronized(record, execute_tick));
            }
        }
    }
    events
}

pub(in crate::sim) fn refresh_factory_rates_for_house(
    entities: &EntityStore,
    interner: &StringInterner,
    production: &mut ProductionState,
    houses: &Houses,
    power_states: &PowerStates,
    rules: &RuleSet,
    owner: InternedId,
) {
    let rates: Vec<_> = production
        .factories()
        .holders_insertion_ordered()
        .filter(|(_, factory)| factory.owner() == owner)
        .map(|(holder, factory)| {
            let time = factory.object().map_or(0, |held| {
                held_time_to_build(
                    entities,
                    interner,
                    houses,
                    power_states,
                    rules,
                    held,
                )
            });
            (holder, time)
        })
        .collect();
    let mut factories = production.edit_factories();
    for (holder, time) in rates {
        factories.set_build_rate(holder, time);
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("factory state for owner {owner}: {reason}")]
pub struct FactoryRestoreError {
    pub(crate) owner: InternedId,
    pub(crate) reason: &'static str,
}

pub(crate) fn validate_restored_factory_state(
    entities: &EntityStore,
    interner: &StringInterner,
    production: &ProductionState,
    rules: &RuleSet,
) -> Result<(), FactoryRestoreError> {
    use std::collections::BTreeSet;

    let fail = |owner, reason| FactoryRestoreError { owner, reason };
    let mut roots = BTreeSet::new();
    for (&holder, factory) in production.factories().keyed_factories() {
        let (owner, category) = (factory.owner(), factory.category());
        match holder {
            FactoryHolder::House(key_owner, key_category) => {
                if owner != key_owner || category != key_category {
                    return Err(fail(owner, "registry key disagrees with factory identity"));
                }
            }

            FactoryHolder::Building(building) => {
                let held_by_owner = entities.get(building).is_some_and(|entity| {
                    entity.category() == EntityCategory::Structure && entity.owner() == owner
                });
                if !held_by_owner {
                    return Err(fail(
                        owner,
                        "factory's building is absent or another house's",
                    ));
                }
                if !factory.queue().is_empty() {
                    return Err(fail(owner, "building factory has a queued tail"));
                }
                if factory
                    .object()
                    .as_ref()
                    .is_some_and(|object| object.completion_accounted)
                {
                    return Err(fail(owner, "building factory accounted a completion"));
                }
            }
        }
        if interner.try_resolve(owner).is_none() {
            return Err(fail(owner, "factory owner is absent from the interner"));
        }
        for queued in factory.queue() {
            let object = interner
                .try_resolve(queued.type_id)
                .and_then(|name| rules.object_in_category(category.object_category(), name))
                .ok_or_else(|| fail(owner, "queued type is absent from bound rules"))?;

            if object.category == ObjectCategory::Building
                && production_category_for_object(object) != category
            {
                return Err(fail(owner, "queued type disagrees with factory category"));
            }
        }

        let Some(held) = &factory.object() else {
            continue;
        };
        let object = interner
            .try_resolve(held.type_id)
            .and_then(|name| rules.object_in_category(category.object_category(), name))
            .ok_or_else(|| fail(owner, "active type is absent from bound rules"))?;
        if object.category == ObjectCategory::Building
            && production_category_for_object(object) != category
        {
            return Err(fail(owner, "active type disagrees with factory category"));
        }
        let entity_id = held
            .entity_id
            .ok_or_else(|| fail(owner, "active object has no constructed identity"))?;
        if !roots.insert(entity_id) {
            return Err(fail(
                owner,
                "constructed identity belongs to multiple factories",
            ));
        }
        let entity = entities.get(entity_id).ok_or_else(|| {
            fail(
                owner,
                "constructed identity is absent from the entity store",
            )
        })?;
        if interner.try_resolve(entity.owner()).is_none() {
            return Err(fail(owner, "constructed identity owner is not interned"));
        }

        if entity.type_ref() != held.type_id {
            return Err(fail(
                owner,
                "constructed identity disagrees with factory type",
            ));
        }
        let expected_category = EntityCategory::from(object.category);
        if entity.category() != expected_category {
            return Err(fail(
                owner,
                "constructed identity has the wrong concrete category",
            ));
        }
        if entity.seldom.spawn_owner_id.owner().is_some() || entity.seldom.slave.owner().is_some() {
            return Err(fail(owner, "factory root is itself a manager child"));
        }

        if !entity.lifecycle.in_limbo()
            || entity.lifecycle.cell_marked()
            || entity.seldom.in_logic_vector.is_member()
        {
            return Err(fail(
                owner,
                "factory object is already admitted to the world",
            ));
        }
        if held.completion_accounted && factory.progress() < super::PRODUCTION_STEPS {
            return Err(fail(
                owner,
                "completion accounting precedes completed progress",
            ));
        }
    }

    for (_, factory) in production.factories().keyed_factories() {
        let owner = factory.owner();
        let Some(parent) = factory.object().and_then(|object| object.entity_id) else {
            continue;
        };
        let entity = entities.get(parent).expect("validated factory root");
        let spawn_alias = entity.spawn_manager().is_some_and(|manager| {
            manager
                .slots()
                .iter()
                .filter_map(|slot| slot.spawn())
                .any(|id| roots.contains(&id))
        });
        let slave_alias = entity
            .slave_manager()
            .is_some_and(|manager| manager.slaves().any(|id| roots.contains(&id)));
        if spawn_alias || slave_alias {
            return Err(fail(owner, "factory root aliases a held constructor child"));
        }
    }
    Ok(())
}
