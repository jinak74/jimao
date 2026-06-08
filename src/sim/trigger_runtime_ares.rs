use super::{
    AresEventSource, RuntimeAction, TagEventInput, TagNote, TriggerActionContext, TriggerEffect,
};
use crate::map::entities::EntityCategory;
use crate::map::events::EventCondition;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::trigger_runtime::actions::live_action_house;
use crate::sim::trigger_runtime::actions::tag_contains_live_trigger;
use crate::sim::trigger_runtime::events::event_value_house;
use crate::sim::vehicle_theft::ares_can_kill_driver;
use crate::sim::world::CallFollowUps;
use crate::sim::world::base_reservation_house_index;
use crate::sim::world::house_kind;
use crate::sim::world::{FrameEffects, Simulation, UninitContext};

pub(super) fn ares_has_occurred(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    condition: &EventCondition,
    input: TagEventInput,
    incoming_house: Option<InternedId>,
    rules: &RuleSet,
) -> Option<bool> {
    let kind = condition.kind;
    let value = condition.value;
    let raised = input.kind == kind;

    let actor = || input.actor.and_then(|id| entities.get(id));

    let source_house_is_value = || {
        input
            .source
            .and_then(|id| entities.get(id))
            .and_then(|source| base_reservation_house_index(houses, source.owner()))
            .is_some_and(|index| index == value)
    };

    let source_house_index = || match input.ares_source {
        Some(AresEventSource::House(house)) => base_reservation_house_index(houses, house),
        _ => None,
    };
    Some(match kind {

        60 => ares_tech_type_exists(entities, interner, houses, condition, value, None, rules),
        61 => !ares_tech_type_exists(entities, interner, houses, condition, 1, None, rules),

        62..=65 => {
            raised
                && actor().is_some_and(|actor| {
                    (!matches!(kind, 63 | 65) || source_house_is_value())
                        && (actor.emp_remaining() > 0) == matches!(kind, 62 | 63)
                })
        }

        66 => true,

        67..=70 => {
            raised && actor().is_some() && (matches!(kind, 67 | 69) || source_house_is_value())
        }

        71..=74 => {
            raised
                && actor().is_some()
                && match kind {
                    72 => source_house_is_value(),
                    74 => source_house_index() == Some(value),
                    _ => true,
                }
        }

        75 | 76 => {
            raised
                && matches!(input.ares_source, Some(AresEventSource::Super(typ))
                    if rules.super_weapon_index(interner.resolve(typ))
                        == usize::try_from(value).ok())
        }

        77 => {
            let Some(AresEventSource::Launch { sw_type, cell }) = input.ares_source else {
                return Some(false);
            };
            let named = condition.type_name.as_deref().is_some_and(|name| {
                crate::rules::ini_value::truncate_native_bytes(interner.resolve(sw_type), 24)
                    .eq_ignore_ascii_case(name)
            });
            raised
                && named
                && session.waypoint_cell(value).is_some_and(|waypoint| {
                    let dx = i64::from(cell.0) - i64::from(waypoint.0);
                    let dy = i64::from(cell.1) - i64::from(waypoint.1);
                    dx * dx + dy * dy <= 25
                })
        }

        78 => condition
            .type_name
            .as_deref()
            .and_then(|name| rules.ares_find_techno_type(name))
            .zip(incoming_house.and_then(|house| houses.get(&house)))
            .is_some_and(|(object, house)| {
                house.has_ares_reverse_engineered(object.category, &object.id)
            }),

        79 => raised,
        80 => {
            raised
                && condition
                    .type_name
                    .as_deref()
                    .and_then(|name| rules.ares_find_techno_type(name))
                    .zip(input.source.and_then(|id| entities.get(id)))
                    .is_some_and(|(object, source)| {
                        source.category() == EntityCategory::from(object.category)
                            && interner.resolve(source.type_ref()) == object.id
                    })
        }

        81 => ares_tech_type_exists(
            entities,
            interner,
            houses,
            condition,
            value,
            incoming_house,
            rules,
        ),
        82 => !ares_tech_type_exists(
            entities,
            interner,
            houses,
            condition,
            value.wrapping_add(1),
            incoming_house,
            rules,
        ),

        83 => raised,
        84 => raised && source_house_is_value(),

        85 => raised && source_house_index() == Some(value),

        86 => !ares_tech_type_exists(
            entities,
            interner,
            houses,
            condition,
            value.wrapping_add(1),
            None,
            rules,
        ),

        87 | 88 => event_value_house(interner, session, houses, value, rules)
            .and_then(|house| houses.get(&house))
            .is_some_and(|house| {
                let (all, buildings) = house.tracking().keep_alive_counts();
                (if kind == 87 { all } else { buildings }) <= 0
            }),
        _ => return None,
    })
}

fn ares_tech_type_exists(
    entities: &EntityStore,
    interner: &StringInterner,
    houses_owner: &Houses,
    condition: &EventCondition,
    count: i32,
    house: Option<InternedId>,
    rules: &RuleSet,
) -> bool {
    let Some(object) = condition
        .type_name
        .as_deref()
        .and_then(|name| rules.ares_find_techno_type(name))
    else {
        return false;
    };
    if count < 1 {
        return true;
    }
    let category = EntityCategory::from(object.category);
    let Some(type_id) = interner.get(&object.id) else {
        return false;
    };
    if object.insignificant || object.dont_score {
        let found = entities
            .values()
            .filter(|entity| {
                entity.category() == category
                    && entity.type_ref() == type_id
                    && house.is_none_or(|house| entity.owner() == house)
            })
            .take(count as usize)
            .count();
        return found >= count as usize;
    }
    let houses = match house.as_ref() {
        Some(house) => std::slice::from_ref(house),
        None => houses_owner.order(),
    };
    let mut remaining = count;
    for &house in houses {
        let owned = houses_owner
            .get(&house)
            .map_or(0, |state| state.tracking().owned_count(category, type_id));
        remaining = remaining.wrapping_sub(owned);
        if remaining < 1 {
            return true;
        }
    }
    false
}

impl Simulation {

    pub(crate) fn dispatch_object_ares_event(
        &mut self,
        subject: u64,
        kind: i32,
        source: Option<AresEventSource>,
        context: UninitContext<'_>,
    ) -> bool {
        self.dispatch_object_tag_input(
            subject,
            TagEventInput {
                kind,
                actor: Some(subject),
                ares_source: source,
                ..Default::default()
            },
            context,
        )
    }

    pub(crate) fn raise_ares_super_event(
        &mut self,
        owner: InternedId,
        kind: i32,
        source: AresEventSource,
    ) {
        raise_ares_super_event(&mut self.substrate.call_follow_ups, owner, kind, source)
    }
}

pub(crate) fn raise_ares_super_event(
    call_follow_ups: &mut CallFollowUps,
    owner: InternedId,
    kind: i32,
    source: AresEventSource,
) {
    call_follow_ups.tag(TagNote::AresSuper {
        owner,
        kind,
        source,
    });
}

impl Simulation {

    pub(super) fn raise_ares_owner_tags(
        &mut self,
        owner: InternedId,
        kind: i32,
        source: AresEventSource,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        self.raise_house_tags_forward(
            owner,
            TagEventInput {
                kind,
                ares_source: Some(source),
                ..Default::default()
            },
            rules,
            Some(rules.overlay_registry()),
            frame_effects,
        );

    }

    pub(super) fn ares_execute_action(
        &mut self,
        action: &RuntimeAction,
        context: TriggerActionContext,
        effects: &mut Vec<TriggerEffect>,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Option<bool> {
        let value = action.value;
        Some(match action.entry.kind {
            92 | 93 => {

                let Some(house) = context.incoming_house else {
                    return Some(false);
                };
                self.ares_set_firestorm_state(
                    house,
                    action.entry.kind == 92,
                    rules,
                    overlay_registry,
                    frame_effects,
                );
                true
            }
            146 => {

                let Some(house) = context.live_index.zip(value).and_then(|(live, value)| {
                    live_action_house(
                        &self.interner,
                        &self.session,
                        &self.houses,
                        &self.trigger_runtime,
                        live,
                        value,
                        rules,
                    )
                }) else {
                    return Some(false);
                };
                self.power_states
                    .house_mut(house)
                    .add_aux_power(action.entry.auxiliary_value());
                true
            }
            147 => self.ares_trigger_kill_drivers(
                context,
                value,
                rules,
                overlay_registry,
                frame_effects,
            ),
            148 => {

                let Some(index) = value else {
                    return Some(false);
                };
                effects.push(TriggerEffect::EvaVoice {
                    index: index.max(-1),
                });
                true
            }
            149 => {

                let Some(value) = value else {
                    return Some(false);
                };
                if let Some(entity) = context
                    .input
                    .actor
                    .and_then(|id| self.substrate.entities.get_mut(id))
                    .filter(|entity| entity.lifecycle.object_alive())
                {
                    entity.assign_object_group(value);
                }
                true
            }
            _ => return None,
        })
    }

    fn ares_trigger_kill_drivers(
        &mut self,
        context: TriggerActionContext,
        value: Option<i32>,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(live) = context.live_index else {
            return false;
        };
        let Some(owner) = value
            .and_then(|value| {
                live_action_house(
                    &self.interner,
                    &self.session,
                    &self.houses,
                    &self.trigger_runtime,
                    live,
                    value,
                    rules,
                )
            })
            .or_else(|| {
                house_kind(
                    &self.interner,
                    &self.houses,
                    crate::rules::ares_warhead::HouseSelector::Special,
                    None,
                    None,
                    None,
                    None,
                    rules,
                    None,
                )
            })
        else {
            return false;
        };
        let mut any = false;
        loop {
            let mut changed = false;
            let mut ordinal = 0;
            while let Some(id) = self.substrate.entities.foot_registry_at(ordinal) {
                let eligible = self.substrate.entities.get(id).is_some_and(|foot| {
                    foot.health.current() > 0
                        && foot.lifecycle.object_alive()
                        && foot.lifecycle.cell_marked()
                        && !foot.lifecycle.in_limbo()
                        && !foot.driver_killed()
                }) && tag_contains_live_trigger(
                    &self.trigger_runtime,
                    super::TagAttachment::Object(id),
                    live,
                ) && ares_can_kill_driver(
                    &self.substrate.occupancy,
                    &self.substrate.entities,
                    &self.interner,
                    self.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    id,
                    crate::util::native_x87::NativeF64Bits::ONE,
                    rules,
                );
                if eligible {
                    any = true;
                    if self.ares_replace_driver(
                        id,
                        None,
                        owner,
                        false,
                        rules,
                        overlay_registry,
                        frame_effects,
                    ) {
                        changed = true;
                        continue;
                    }
                }
                ordinal += 1;
            }
            if !changed {
                return any;
            }
        }
    }
}
