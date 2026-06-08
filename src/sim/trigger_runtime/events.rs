use super::{EVENT_ANY, TagEventInput, resolve_trigger_house};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::cloak_disguise::forced_disguise_type;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::power_system::PowerStates;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::trigger_runtime::ares::ares_has_occurred;
#[cfg(any(test, feature = "dev-overlays"))]
use crate::sim::trigger_runtime::trace::trace_predicate;
use crate::sim::world::Simulation;
use crate::sim::world::base_reservation_house_index;
use crate::sim::world::house_by_country_index;
use crate::sim::world::house_by_trigger_selector;
use crate::sim::world::trigger_waypoint_location;

pub(super) fn event_value_house(
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    value: i32,
    rules: &crate::rules::ruleset::RuleSet,
) -> Option<crate::sim::intern::InternedId> {
    if rules.ares_form() {
        (value != 0x2325)
            .then(|| house_by_trigger_selector(interner, session, houses, value, rules))
            .flatten()
    } else {
        u16::try_from(value).ok().and_then(|country| {
            house_by_country_index(
                interner,
                houses,
                crate::rules::ruleset::CountryIdx(country),
                rules,
            )
        })
    }
}

fn event_house_lookup_rejects(
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    value: i32,
    rules: &crate::rules::ruleset::RuleSet,
) -> bool {
    rules.ares_form()
        && crate::rules::native_processing::HOUSE_TYPE_PLAYER_AT_SELECTORS.contains(&value)
        && house_by_trigger_selector(interner, session, houses, value, rules).is_none()
}

pub(super) fn has_occurred(
    buildup_bypass: bool,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    teams: &TeamScriptVm,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    power_states: &PowerStates,
    triggers: &mut TriggerRuntime,
    ordinal: usize,
    input: TagEventInput,
    incoming_house: Option<crate::sim::intern::InternedId>,
    persistence: &mut bool,
    rules: &crate::rules::ruleset::RuleSet,
    live_index: usize,
) -> bool {
    crate::sim::ra2_all02_diagnostic::on_trigger_evaluation(
        interner,
        houses,
        session.binary_frame(),
        rules,
    );
    let type_index = triggers
        .trigger(live_index)
        .expect("callers pass a live Trigger")
        .type_index;

    let condition = &triggers.definitions.trigger_types[type_index].events[ordinal].condition;

    let ares = rules.ares_form();
    if ares
        && let Some(occurred) = ares_has_occurred(
            entities,
            interner,
            session,
            houses,
            condition,
            input,
            incoming_house,
            rules,
        )
    {
        return occurred;
    }
    match condition.kind {

        kind if !(0..=61).contains(&kind) => true,
        53 => {

            if input.kind != 53 || buildup_bypass {
                return false;
            }
            let Some(actor) = input.actor.and_then(|id| entities.get(id)) else {
                return false;
            };

            let viewer = (!session.execution_topology().is_lockstep())
                .then(|| session.current_house())
                .flatten();
            let displayed = actor.disguise_house(true, viewer, false);
            let selected = event_value_house(interner, session, houses, condition.value, rules);
            let matched = displayed.is_some() && displayed == selected;
            if matched {
                *persistence = true;
            }
            matched
        }
        54 => {

            let (54, Some(actor)) = (input.kind, input.actor) else {
                return false;
            };
            if buildup_bypass {
                return false;
            }
            let Some(kind) =
                forced_disguise_type(entities, interner, session, houses, actor, rules)
            else {
                return false;
            };
            let matched = condition.value != -1
                && rules
                    .object_in_category(
                        crate::rules::object_type::ObjectCategory::Infantry,
                        interner.resolve(kind),
                    )
                    .is_some()
                && interner.type_array_index(
                    kind,
                    crate::rules::object_type::ObjectCategory::Infantry,
                    rules,
                ) == Some(condition.value);
            if matched {
                *persistence = true;
            }
            matched
        }
        23 => {

            if input.kind != 23 || buildup_bypass {
                return false;
            }
            if incoming_house.is_none() {
                return !event_house_lookup_rejects(
                    interner,
                    session,
                    houses,
                    condition.value,
                    rules,
                );
            }
            let team_type = match condition.team_name.as_deref() {
                Some(name) => {
                    let Some(id) = interner.get(name) else {
                        return false;
                    };
                    Some(id)
                }
                None => None,
            };
            if teams.has_empty_leaving_team(team_type) {
                *persistence = true;
                true
            } else {
                false
            }
        }
        34 => {

            if input.kind != 34 || buildup_bypass {
                return false;
            }
            input.actor.is_some_and(|actor| {
                near_waypoint(entities, session, terrain, condition.value, actor)
            })
        }
        14 => session.scenario_timer_elapsed(),

        45 => session.lighting().current_ambient() <= condition.value,
        46 => session.lighting().current_ambient() >= condition.value,
        17 => {

            let Some(owner) = incoming_house else {
                return !event_house_lookup_rejects(
                    interner,
                    session,
                    houses,
                    condition.value,
                    rules,
                );
            };
            house_event_holds(
                entities,
                interner,
                houses,
                power_states,
                17,
                condition.value,
                owner,
                rules,
            )
        }
        18 => {

            incoming_house.is_none_or(|owner| {
                house_event_holds(
                    entities,
                    interner,
                    houses,
                    power_states,
                    18,
                    0,
                    owner,
                    rules,
                )
            })
        }
        19..=22 => {

            let Some(owner) = incoming_house else {
                return !event_house_lookup_rejects(
                    interner,
                    session,
                    houses,
                    condition.value,
                    rules,
                );
            };
            let matched = house_event_holds(
                entities,
                interner,
                houses,
                power_states,
                condition.kind,
                condition.value,
                owner,
                rules,
            );
            if matched {
                *persistence = true;
            }
            matched
        }
        12 | 52 => {

            let Some(owner) = incoming_house else {
                return !event_house_lookup_rejects(
                    interner,
                    session,
                    houses,
                    condition.value,
                    rules,
                );
            };
            house_event_holds(
                entities,
                interner,
                houses,
                power_states,
                condition.kind,
                condition.value,
                owner,
                rules,
            )
        }
        1 | 24 | 25 | 26 | 59 => {

            if input.kind != condition.kind || buildup_bypass {
                return false;
            }
            let Some(owner) = input
                .actor
                .and_then(|actor| entities.get(actor))
                .map(|actor| actor.owner())
            else {
                return false;
            };
            if !houses.contains_key(&owner) {
                return false;
            }
            let selected_house =
                event_value_house(interner, session, houses, condition.value, rules);
            if condition.value != -1 && selected_house != Some(owner) {
                return false;
            }
            triggers.definitions.trigger_types[type_index].events[ordinal].retained_house =
                Some(owner);
            *persistence = true;
            true
        }
        32 | 57 => {

            let Some(owner) = incoming_house else {
                let fallback =
                    !event_house_lookup_rejects(interner, session, houses, condition.value, rules);
                crate::sim::ra2_all02_diagnostic::on_building_count_event(
                    interner,
                    houses,
                    session.binary_frame(),
                    rules,
                    None,
                    condition.kind,
                    condition.value,
                    -1,
                    fallback,
                );
                return fallback;
            };
            let Some(count) = house_building_count(interner, houses, condition.value, owner, rules)
            else {
                return false;
            };
            let result = (count != 0) == (condition.kind == 32);
            crate::sim::ra2_all02_diagnostic::on_building_count_event(
                interner,
                houses,
                session.binary_frame(),
                rules,
                Some(owner),
                condition.kind,
                condition.value,
                count,
                result,
            );
            if result {
                *persistence = true;
            }
            result
        }
        15 | 16 => {

            let Some(owner) = incoming_house else {
                return !event_house_lookup_rejects(
                    interner,
                    session,
                    houses,
                    condition.value,
                    rules,
                );
            };
            house_event_holds(
                entities,
                interner,
                houses,
                power_states,
                condition.kind,
                condition.value,
                owner,
                rules,
            )
        }
        3 | 5 | 9 | 10 | 11 | 55 | 56 => {

            if condition.kind == 3 && (input.kind != 3 || buildup_bypass) {
                return false;
            }

            if event_house_lookup_rejects(interner, session, houses, condition.value, rules) {
                return false;
            }
            let owner = event_value_house(interner, session, houses, condition.value, rules);
            owner.is_none_or(|owner| {
                house_event_holds(
                    entities,
                    interner,
                    houses,
                    power_states,
                    condition.kind,
                    condition.value,
                    owner,
                    rules,
                )
            })
        }
        30 | 58 => {

            if event_house_lookup_rejects(interner, session, houses, condition.value, rules) {
                return false;
            }
            let owner = event_value_house(interner, session, houses, condition.value, rules);
            owner.is_none_or(|owner| {
                house_event_holds(
                    entities,
                    interner,
                    houses,
                    power_states,
                    condition.kind,
                    condition.value,
                    owner,
                    rules,
                )
            })
        }
        44 => {

            if input.kind != 44 || buildup_bypass {
                return false;
            }

            let expected = if ares
                && crate::rules::native_processing::HOUSE_TYPE_PLAYER_AT_SELECTORS
                    .contains(&condition.value)
            {
                house_by_trigger_selector(interner, session, houses, condition.value, rules)
                    .and_then(|house| base_reservation_house_index(houses, house))
                    .unwrap_or(-1)
            } else {
                condition.value
            };
            input
                .source
                .and_then(|source| entities.get(source))
                .and_then(|source| base_reservation_house_index(houses, source.owner()))
                .is_some_and(|index| index == expected)
        }
        13 | 51 => triggers
            .trigger(live_index)
            .expect("callers pass a live Trigger")
            .timer
            .expired(session.binary_frame() as i32),

        35 => {
            input.kind == 35
                && !buildup_bypass
                && !event_house_lookup_rejects(interner, session, houses, condition.value, rules)
        }
        2 | 4 | 6 | 7 | 29 | 31 | 33 | 38 | 39 | 40 | 41 | 42 | 43 | 48 | 49 | 50 => {
            input.kind == condition.kind
                && !buildup_bypass
                && !event_house_lookup_rejects(interner, session, houses, condition.value, rules)
        }

        EVENT_ANY => true,
        _ => triggers.evaluate_event(condition, session.binary_frame(), entities, interner, rules),
    }
}

fn house_building_count(
    interner: &StringInterner,
    houses: &Houses,
    value: i32,
    owner: crate::sim::intern::InternedId,
    rules: &crate::rules::ruleset::RuleSet,
) -> Option<i32> {
    let type_name = usize::try_from(value).ok().and_then(|index| {
        rules
            .type_array_ids(crate::rules::object_type::ObjectCategory::Building)
            .get(index)
    })?;
    Some(houses.get(&owner).map_or(0, |house| {
        interner.get(type_name).map_or(0, |id| {
            house
                .tracking()
                .active_count(crate::map::entities::EntityCategory::Structure, id)
        })
    }))
}

pub(super) fn house_event_holds(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    power_states: &PowerStates,
    kind: i32,
    value: i32,
    owner: crate::sim::intern::InternedId,
    rules: &crate::rules::ruleset::RuleSet,
) -> bool {
    use crate::rules::object_type::ObjectCategory;
    match kind {
        17 => {
            let Some(house) = houses.get(&owner) else {
                return false;
            };
            if house.tracking().buildings() <= 0 {
                return true;
            }
            !house.base_projection().buildings().iter().any(|&id| {
                entities.get(id).is_some_and(|building| {
                    !building.lifecycle.in_limbo()
                        && interner
                            .object_type(building.type_ref(), rules)
                            .is_some_and(|ty| ty.has_factory())
                })
            })
        }
        18 => houses
            .get(&owner)
            .is_some_and(|house| house.civilians_evacuated()),
        19..=22 => {
            let category = match kind {
                19 => ObjectCategory::Building,
                20 => ObjectCategory::Vehicle,
                21 => ObjectCategory::Infantry,
                _ => ObjectCategory::Aircraft,
            };
            houses
                .get(&owner)
                .is_some_and(|house| house.last_built_type_index(category) == value)
        }
        12 | 52 => {
            let funds = crate::sim::credit_income::available_money(houses, owner);
            if kind == 12 {
                funds >= value
            } else {
                funds <= value
            }
        }
        32 | 57 => house_building_count(interner, houses, value, owner, rules)
            .is_some_and(|count| (count != 0) == (kind == 32)),
        15 | 16 => {
            let Some(house) = houses.get(&owner) else {
                return false;
            };
            let losses = if kind == 15 {
                house.stats().buildings_lost()
            } else {
                house.stats().units_lost()
            };
            (losses as i32) >= value
        }
        3 | 5 | 9 | 10 | 11 | 55 | 56 => houses.get(&owner).is_none_or(|house| match kind {
            3 => house.building_capture_notified(),
            5 => house.discovered_by_current_house(),
            9 => house.tracking().units_destroyed(),
            10 => house.tracking().buildings() <= 0,
            11 => house.tracking().all_destroyed(),
            55 => house.tracking().navy() <= 0,
            _ => {
                house
                    .tracking()
                    .vehicles()
                    .wrapping_sub(house.tracking().navy())
                    <= 0
                    && house.tracking().infantry() <= 0
            }
        }),
        30 | 58 => {
            power_states
                .get(&owner)
                .is_none_or(crate::sim::power_system::PowerState::has_full_power)
                == (kind == 58)
        }
        _ => false,
    }
}

pub(super) fn near_waypoint(
    entities: &EntityStore,
    session: &ScenarioSession,
    terrain: Option<&ResolvedTerrainGrid>,
    waypoint: i32,
    actor: u64,
) -> bool {
    let Some(location) = trigger_waypoint_location(session, terrain, waypoint) else {
        return false;
    };
    let Some(actor) = entities.get(actor) else {
        return false;
    };
    let point = crate::sim::movement::ground_pose::object_get_coords(actor, terrain);
    crate::util::native_x87::distance_3d_leptons([point.x, point.y, point.z], location) <= 0x500
}

pub(super) fn register_live_trigger_event(
    buildup_bypass: bool,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    rng: &mut SimRng,
    teams: &TeamScriptVm,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    power_states: &PowerStates,
    triggers: &mut TriggerRuntime,
    index: usize,
    input: TagEventInput,
    mut persistence: bool,
    rules: &crate::rules::ruleset::RuleSet,
) -> bool {

    let Some(trigger) = triggers.trigger(index) else {
        return false;
    };
    if !trigger.enabled || trigger.pending {
        return false;
    }
    let type_index = trigger.type_index;
    let incoming_house = resolve_trigger_house(
        interner,
        houses,
        triggers.definitions.trigger_types[type_index]
            .owner
            .as_deref(),
        rules,
    );
    let mut result = true;
    if !input.force {
        let count = triggers.definitions.trigger_types[type_index].events.len();
        for ordinal in 0..count {
            let bit = 1u32.wrapping_shl(ordinal as u32);
            let completed = triggers
                .trigger(index)
                .expect("the Trigger was read live at the top of this check")
                .completed
                & bit
                != 0;
            if !completed {
                #[cfg(any(test, feature = "dev-overlays"))]
                let before = persistence;
                let occurred = has_occurred(
                    buildup_bypass,
                    entities,
                    interner,
                    session,
                    teams,
                    houses,
                    terrain,
                    power_states,
                    triggers,
                    ordinal,
                    input,
                    incoming_house,
                    &mut persistence,
                    rules,
                    index,
                );
                #[cfg(any(test, feature = "dev-overlays"))]
                trace_predicate(
                    &mut *triggers,
                    session.binary_frame(),
                    index,
                    ordinal,
                    occurred,
                    persistence && !before,
                );
                if !occurred {
                    result = false;
                    continue;
                }
                let kind = triggers.definitions.trigger_types[type_index].events[ordinal]
                    .condition
                    .kind;

                if persistence
                    && matches!(
                        kind,
                        2 | 3
                            | 4
                            | 7
                            | 18
                            | 19
                            | 20
                            | 21
                            | 22
                            | 23
                            | 24
                            | 25
                            | 26
                            | 29
                            | 33
                            | 34
                            | 35
                            | 38
                            | 39
                            | 40
                            | 41
                            | 42
                            | 43
                            | 48
                            | 49
                            | 50
                            | 53
                            | 54
                    )
                {
                    triggers.triggers[index]
                        .as_mut()
                        .expect("the Trigger was read live at the top of this check")
                        .completed |= bit;
                }
            }

            if let Some(house) =
                triggers.definitions.trigger_types[type_index].events[ordinal].retained_house
            {
                triggers.triggers[index]
                    .as_mut()
                    .expect("the Trigger was read live at the top of this check")
                    .retained_house = Some(house);
            }
        }
    }
    if result && persistence {
        Simulation::reset_trigger_timers(session, &mut *rng, &mut *triggers, index);
    }
    result
}
