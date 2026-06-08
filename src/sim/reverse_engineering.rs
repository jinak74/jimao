use crate::map::entities::EntityCategory;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::TechnoTypeReference;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::production::ProductionState;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::trigger_runtime::TagNote;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::house_is_human_player;
use crate::sim::world::{CallFollowUp, SimSoundEvent, Simulation};

#[cfg(all(test, tests_sim_p_s))]
#[path = "reverse_engineering_tests.rs"]
mod tests;

pub(crate) fn ares_entered_grinder(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &mut Houses,
    triggers: &TriggerRuntime,
    victim: u64,
    grinder: u64,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get(victim) else {
        return;
    };
    let victim_owner = entity.owner();
    let vehicle = entity.category() == EntityCategory::Unit;
    let Some(victim_type) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    if ares_reverse_engineer(
        entities,
        interner,
        type_tech_levels,
        production,
        session,
        debug_tools,
        &mut *houses,
        triggers,
        grinder,
        victim_type,
        rules,
    ) {

        if house_is_human_player(session, &*houses, victim_owner) {
            for event in [
                if vehicle {
                    "EVA_ReverseEngineeredVehicle"
                } else {
                    "EVA_ReverseEngineeredInfantry"
                },
                "EVA_NewTechnologyAcquired",
            ] {
                sounds.emit(SimSoundEvent::HouseEva {
                    owner: victim_owner,
                    event,
                });
            }
        }

        let follow_ups = &mut *call_follow_ups;
        follow_ups.tag(TagNote::object(grinder, 80, Some(grinder), Some(victim)));
        follow_ups.tag(TagNote::object(grinder, 79, Some(grinder), None));
    }
    if vehicle {
        call_follow_ups.push(CallFollowUp::HijackerRefund {
            vehicle: victim,
            grinder,
        });
    }
}

fn ares_reverse_engineer(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &mut Houses,
    triggers: &TriggerRuntime,
    grinder: u64,
    victim_type: &ObjectType,
    rules: &RuleSet,
) -> bool {
    let Some(building) = entities.get(grinder) else {
        return false;
    };
    let owner = building.owner();
    if !interner
        .object_type(building.type_ref(), rules)
        .is_some_and(|object| object.building_type_ext().reverse_engineers_victims())
    {
        return false;
    }
    let (can_be_reversed, reversed_as) = victim_type.techno_combat().reverse_engineering();
    if !can_be_reversed {
        return false;
    }
    let reversed = reversed_as.cloned().unwrap_or_else(|| TechnoTypeReference {
        category: victim_type.category,
        id: victim_type.id.clone(),
    });
    if houses
        .get(&owner)
        .is_none_or(|house| house.has_ares_reverse_engineered(reversed.category, &reversed.id))
    {
        return false;
    }
    let was_buildable = match rules.object_in_category(reversed.category, &reversed.id) {
        Some(object) => {
            crate::sim::production::can_build(
                entities,
                interner,
                type_tech_levels,
                production,
                session,
                debug_tools,
                &*houses,
                triggers,
                rules,
                owner,
                object,
                false,
                true,
            ) == crate::sim::production::CanBuild::Yes
        }
        None => false,
    };
    let Some(house) = houses.get_mut(&owner) else {
        return false;
    };
    house.record_ares_reverse_engineered(&reversed);

    let recheck = !was_buildable
        && rules
            .object_in_category(reversed.category, &reversed.id)
            .is_none_or(|object| {
                crate::sim::production::requirements_met(
                    entities,
                    interner,
                    type_tech_levels,
                    session,
                    debug_tools,
                    &*houses,
                    rules,
                    owner,
                    &houses[&owner],
                    object,
                ) >= crate::sim::production::RequirementStatus::Incomplete
            });
    if recheck && let Some(house) = houses.get_mut(&owner) {
        house.request_tech_recheck();
    }
    true
}

pub(crate) fn refund_ground_hijacker(
    entities: &EntityStore,
    session: &ScenarioSession,
    houses: &mut Houses,
    vehicle: u64,
    grinder: u64,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get(vehicle) else {
        return;
    };
    let captor = entity.seldom.capture_infantry_type_index.get();
    let owner = entity.owner();
    if captor < 0 {
        return;
    }
    let Some(hijacker) = rules.type_array_at(ObjectCategory::Infantry, captor) else {
        return;
    };
    let (Some(house), Some(factors)) = (
        houses.get(&owner),
        Simulation::house_cost_factors(&*houses, owner),
    ) else {
        return;
    };
    let refund = crate::sim::production::type_refund(
        rules,
        hijacker,
        house,
        &factors,
        session.rule_policy(),
        false,
    );
    if let Some(receiver) = entities.get(grinder).map(|b| b.owner()) {
        crate::sim::credit_income::add_credits(&mut *houses, receiver, refund);
    }
}
