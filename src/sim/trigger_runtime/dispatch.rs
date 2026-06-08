#[cfg(any(test, feature = "dev-overlays"))]
use super::TriggerTraceEvent;
use super::{
    EVENT_ANY, EVENT_ATTACKED, EVENT_BRIDGE_COLLAPSED, MAX_TRIGGER_SPRING_ACTIONS,
    MAX_TRIGGER_SPRING_DEPTH, SCENARIO_GLOBAL_COUNT, TagAttachment, TagEventInput, TagNote,
    TeamTagOrder, TriggerActionContext, TriggerEffect, TriggerRuntime, resolve_trigger_house,
};
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::foot_navigation_coordinate;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::trigger_runtime::events::register_live_trigger_event;
#[cfg(any(test, feature = "dev-overlays"))]
use crate::sim::trigger_runtime::trace::trace_spring;
use crate::sim::world::CallFollowUps;
use crate::sim::world::map_size_diamond;
use crate::sim::world::{FrameEffects, Simulation};

impl Simulation {

    pub(crate) fn raise_house_tags(
        &mut self,
        house: crate::sim::intern::InternedId,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if (self.session.binary_frame() as i32) % 8 != 0 {
            return;
        }
        #[cfg(any(test, feature = "dev-overlays"))]
        let trace_house = |sim: &mut Self, end: bool| {
            let house = sim.interner.resolve(house).to_owned();
            Self::trace_event(
                &mut sim.trigger_runtime,
                sim.session.binary_frame(),
                |seq, binary_frame, _| TriggerTraceEvent::HouseRaise {
                    seq,
                    binary_frame,
                    house,
                    end,
                },
            );
        };
        #[cfg(any(test, feature = "dev-overlays"))]
        trace_house(self, false);
        let count = self
            .trigger_runtime
            .house_tags
            .get(&house)
            .map_or(0, Vec::len);
        let mut effects = Vec::new();
        for slot in (0..count).rev() {
            let Some(&tag) = self
                .trigger_runtime
                .house_tags
                .get(&house)
                .and_then(|tags| tags.get(slot))
            else {
                continue;
            };
            self.dispatch_live_tag_event(
                tag,
                TagEventInput {
                    kind: EVENT_ANY,
                    ..Default::default()
                },
                &mut effects,
                rules,
                overlay_registry,
                frame_effects,
            );
        }
        #[cfg(any(test, feature = "dev-overlays"))]
        trace_house(self, true);
        self.publish_trigger_effects(effects);
    }

    pub(crate) fn raise_tag_note(
        &mut self,
        note: TagNote,
        rules: &crate::rules::ruleset::RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        match note {
            TagNote::Object { subject, input } => {
                let context =
                    crate::sim::world::UninitContext::new(rules).with_effects(frame_effects);
                self.dispatch_object_tag_input(subject, input, context);
            }
            TagNote::Live { tag, input } => {
                let mut effects = Vec::new();
                self.dispatch_live_tag_event(
                    tag,
                    input,
                    &mut effects,
                    rules,
                    Some(rules.overlay_registry()),
                    frame_effects,
                );
                self.publish_trigger_effects(effects);
            }
            TagNote::HouseAttacked(house) => {
                self.raise_house_attacked_tags(
                    house,
                    rules,
                    Some(rules.overlay_registry()),
                    frame_effects,
                );
            }
            TagNote::AresSuper {
                owner,
                kind,
                source,
            } => self.raise_ares_owner_tags(owner, kind, source, rules, frame_effects),
        }
    }

    pub(crate) fn raise_house_attacked_tags(
        &mut self,
        house: crate::sim::intern::InternedId,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        self.raise_house_tags_forward(
            house,
            TagEventInput {
                kind: EVENT_ATTACKED,
                ..Default::default()
            },
            rules,
            overlay_registry,
            frame_effects,
        );
    }

    pub(super) fn raise_house_tags_forward(
        &mut self,
        house: crate::sim::intern::InternedId,
        input: TagEventInput,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let mut effects = Vec::new();
        let mut slot = 0;
        while let Some(&tag) = self
            .trigger_runtime
            .house_tags
            .get(&house)
            .and_then(|tags| tags.get(slot))
        {
            self.dispatch_live_tag_event(
                tag,
                input,
                &mut effects,
                rules,
                overlay_registry,
                frame_effects,
            );
            slot += 1;
        }
        self.publish_trigger_effects(effects);
    }

    pub(crate) fn raise_team_left_map_tags(
        &mut self,
        order: TeamTagOrder,
        rules: &crate::rules::ruleset::RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let mut ordinal = match order {
            TeamTagOrder::Forward => Some(0),
            TeamTagOrder::Reverse => self.trigger_runtime.logic_tags.len().checked_sub(1),
        };
        let mut effects = Vec::new();
        while let Some(slot) = ordinal {
            if let Some(&tag) = self.trigger_runtime.logic_tags.get(slot) {
                let repeating = self.trigger_runtime.tag(tag).is_some_and(|live| {
                    self.trigger_runtime.definitions.tag_types[live.type_index].repeat == 2
                });
                let raised = self.dispatch_live_tag_event(
                    tag,
                    TagEventInput {
                        kind: 23,
                        ..Default::default()
                    },
                    &mut effects,
                    rules,
                    registry,
                    frame_effects,
                );
                if raised && self.trigger_runtime.logic_tags.is_empty() {
                    break;
                }
                if raised
                    && order == TeamTagOrder::Forward
                    && (!repeating || self.trigger_runtime.logic_tags.get(slot) != Some(&tag))
                {
                    continue;
                }
            } else if order == TeamTagOrder::Forward {
                break;
            }

            ordinal = match order {
                TeamTagOrder::Forward => slot.checked_add(1),
                TeamTagOrder::Reverse => slot.checked_sub(1),
            };
        }
        self.publish_trigger_effects(effects);

    }

    pub(crate) fn dispatch_object_tag_event(
        &mut self,
        subject: u64,
        kind: i32,
        actor: Option<u64>,
        source: Option<u64>,
        context: crate::sim::world::UninitContext<'_>,
    ) -> bool {
        self.dispatch_object_tag_input(
            subject,
            TagEventInput {
                kind,
                actor,
                source,
                ..Default::default()
            },
            context,
        )
    }

    pub(super) fn dispatch_object_tag_input(
        &mut self,
        subject: u64,
        input: TagEventInput,
        mut context: crate::sim::world::UninitContext<'_>,
    ) -> bool {
        let tag = self
            .trigger_runtime
            .attachments
            .get(&TagAttachment::Object(subject))
            .copied();
        if let Some(tag) = tag {
            let mut effects = Vec::new();
            self.dispatch_live_tag_event(
                tag,
                input,
                &mut effects,
                context.rules(),
                context.registry(),
                context.effects(),
            );
            self.publish_trigger_effects(effects);
        }

        tag.is_some()
    }

    #[cfg(test)]
    pub(crate) fn dispatch_airborne_cell_tag_event(
        &mut self,
        actor: u64,
        context: crate::sim::world::UninitContext<'_>,
    ) {
        dispatch_airborne_cell_tag_event(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            self.resolved_terrain.as_ref(),
            &self.trigger_runtime,
            self.session.binary_frame(),
            actor,
            context,
        )
    }
}

pub(crate) fn dispatch_airborne_cell_tag_event(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    triggers: &crate::sim::trigger_runtime::TriggerRuntime,
    binary_frame: u32,
    actor: u64,
    context: crate::sim::world::UninitContext<'_>,
) {
    if binary_frame & 15 != 0 {
        return;
    }
    let (tag, cell) = {
        let Some(entity) = entities.get(actor) else {
            return;
        };
        if !entity.category().is_foot() {
            return;
        }
        let Some(terrain) = context.terrain().or(resolved_terrain) else {
            return;
        };
        let cells = NativeCellQuery::canonical(terrain);
        if !crate::sim::movement::air_movement::is_high_flying_in_query(
            entity,
            &cells,
            Some((context.rules(), interner)),
        ) {
            return;
        }
        let physical = || crate::sim::movement::ground_pose::position_world_coord(&entity.position);

        let first = crate::sim::movement::ground_pose::query_object_cell(&cells, physical());
        if !triggers.cell_tags.contains_key(&first) {
            return;
        }
        let cell = crate::sim::movement::coord_cell(physical());
        let second = crate::sim::movement::ground_pose::query_object_cell(&cells, physical());
        let Some(&tag) = triggers.cell_tags.get(&second) else {
            return;
        };
        (tag, cell)
    };
    call_follow_ups.tag(TagNote::Live {
        tag,
        input: TagEventInput {
            kind: 59,
            actor: Some(actor),
            cell,
            ..Default::default()
        },
    });
}

impl Simulation {

    pub(crate) fn dispatch_bridge_cell_tag_event(
        &mut self,
        cell: crate::map::cell_index::NativeCellIdentity,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(&tag) = self.trigger_runtime.cell_tags.get(&cell) else {
            return;
        };
        let mut effects = Vec::new();
        self.dispatch_live_tag_event(
            tag,
            TagEventInput {
                kind: EVENT_BRIDGE_COLLAPSED,
                ..Default::default()
            },
            &mut effects,
            rules,
            overlay_registry,
            frame_effects,
        );
        self.publish_trigger_effects(effects);
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn tag_dispatch_trace_for_test(
    triggers: &crate::sim::trigger_runtime::TriggerRuntime,
) -> &[(usize, i32)] {
    &triggers.dispatch_trace
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn clear_tag_dispatch_trace_for_test(
    triggers: &mut crate::sim::trigger_runtime::TriggerRuntime,
) {
    triggers.dispatch_trace.clear();
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn trigger_local_is_set_for_test(
    triggers: &crate::sim::trigger_runtime::TriggerRuntime,
    index: u32,
) -> bool {
    triggers.locals_set.contains(&index)
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn cell_trigger_tag_for_test(
    triggers: &crate::sim::trigger_runtime::TriggerRuntime,
    cell: crate::map::cell_index::NativeCellIdentity,
) -> Option<usize> {
    triggers.cell_tags.get(&cell).copied()
}

impl Simulation {

    pub(crate) fn dispatch_foot_cell_tag_events(
        &mut self,
        actor: u64,
        mut context: crate::sim::world::UninitContext<'_>,
    ) {
        let Some(entity) = self.substrate.entities.get(actor) else {
            return;
        };
        let cell = crate::sim::movement::coord_cell(
            crate::sim::movement::ground_pose::position_world_coord(&entity.position),
        );
        let Some(terrain) = context.terrain().or(self.resolved_terrain.as_ref()) else {
            return;
        };
        let mut identity = NativeCellQuery::canonical(terrain).lookup(cell);
        let direct_tag = (terrain.native_cell_flags(identity) & 0x500 == 0 || entity.on_bridge())
            .then(|| self.trigger_runtime.cell_tags.get(&identity).copied())
            .flatten();
        let mut effects = Vec::new();
        if let Some(tag) = direct_tag {
            for kind in [1, 59] {
                let Some(entity) = self.substrate.entities.get(actor) else {
                    break;
                };
                let cell = crate::sim::movement::coord_cell(
                    crate::sim::movement::ground_pose::position_world_coord(&entity.position),
                );
                self.dispatch_live_tag_event(
                    tag,
                    TagEventInput {
                        kind,
                        actor: Some(actor),
                        cell,
                        ..Default::default()
                    },
                    &mut effects,
                    context.rules(),
                    context.registry(),
                    context.effects(),
                );
            }
        }

        let rules = context.rules();
        if let Some(tag) = direct_tag
            && self.substrate.entities.get(actor).is_some_and(|entity| {
                entity.category() == crate::map::entities::EntityCategory::Infantry
                    && self
                        .object_type(entity.type_ref(), rules)
                        .is_some_and(|ty| ty.agent)
            })
        {
            for kind in [53, 54] {
                let Some(entity) = self.substrate.entities.get(actor) else {
                    break;
                };
                let cell = crate::sim::movement::coord_cell(
                    crate::sim::movement::ground_pose::position_world_coord(&entity.position),
                );
                self.dispatch_live_tag_event(
                    tag,
                    TagEventInput {
                        kind,
                        actor: Some(actor),
                        cell,
                        ..Default::default()
                    },
                    &mut effects,
                    context.rules(),
                    context.registry(),
                    context.effects(),
                );
            }
        }

        for kind in [25, 26] {
            let Some(terrain) = context.terrain().or(self.resolved_terrain.as_ref()) else {
                break;
            };
            let flag = if kind == 25 { 0x100000 } else { 0x200000 };
            if terrain.native_cell_flags(identity) & flag == 0 {
                continue;
            }
            let bounds = crate::sim::scenario_bootstrap::NativeStartBounds::from_session(
                self.session(),
                terrain,
            );
            let count = if kind == 25 {
                bounds.width
            } else {
                bounds.height
            };
            for offset in 0..count {
                let Some(terrain) = context.terrain().or(self.resolved_terrain.as_ref()) else {
                    break;
                };
                let queried = if kind == 25 {
                    (bounds.min_rx.wrapping_add(offset) as i16, cell.1)
                } else {
                    (cell.0, bounds.min_ry.wrapping_add(offset) as i16)
                };
                let selected = NativeCellQuery::canonical(terrain).lookup(queried);

                if kind == 25 {
                    identity = selected;
                }
                let Some(tag) = self.trigger_runtime.cell_tags.get(&selected).copied() else {
                    continue;
                };
                let Some(live) = self.trigger_runtime.tag(tag) else {
                    continue;
                };
                if !self
                    .trigger_runtime
                    .definitions
                    .has_event(live.type_index, kind)
                {
                    continue;
                }
                let Some(entity) = self.substrate.entities.get(actor) else {
                    break;
                };
                let cell = crate::sim::movement::coord_cell(
                    crate::sim::movement::ground_pose::position_world_coord(&entity.position),
                );
                self.dispatch_live_tag_event(
                    tag,
                    TagEventInput {
                        kind,
                        actor: Some(actor),
                        cell,
                        ..Default::default()
                    },
                    &mut effects,
                    context.rules(),
                    context.registry(),
                    context.effects(),
                );
            }
        }

        self.trigger_runtime.map_cursor = 0;
        while let Some(&tag) = self
            .trigger_runtime
            .map_tags
            .get(self.trigger_runtime.map_cursor as usize)
        {
            let attached = self.trigger_runtime.tag(tag).and_then(|live| {
                self.trigger_runtime
                    .definitions
                    .has_event(live.type_index, 24)
                    .then_some(live.attached_cell)
            });
            if let Some(attached) = attached {
                let reachable = (|| {

                    let destination = crate::sim::movement::coord_cell(
                        foot_navigation_coordinate(
                            &self.substrate.entities,
                            self.resolved_terrain.as_ref(),
                            actor,
                        )
                        .ok()?,
                    );
                    let entity = self.substrate.entities.get(actor)?;
                    let current =
                        crate::sim::movement::ground_pose::position_world_coord(&entity.position);
                    let in_tube = entity.active_tube().is_some();
                    let head = if in_tube {
                        current
                    } else {
                        foot_navigation_coordinate(
                            &self.substrate.entities,
                            self.resolved_terrain.as_ref(),
                            actor,
                        )
                        .ok()?
                    };
                    let terrain = context.terrain().or(self.resolved_terrain.as_ref())?;
                    let cells = NativeCellQuery::canonical(terrain);
                    let destination_bridge =
                        crate::sim::movement::ground_pose::navigation_should_be_on_bridge(
                            &cells,
                            head,
                            current,
                            entity.on_bridge(),
                            in_tube,
                        )
                        .ok()?;

                    let source_bridge = cells.flags(cells.lookup(attached)) & 0x100 != 0;
                    let movement_zone = self.object_type(entity.type_ref(), rules)?.movement_zone;
                    self.zone_grid.as_ref()?.can_reach_native(
                        &cells,
                        crate::sim::pathfinding::zone_map::ZoneQueryCell::Copied(attached),
                        crate::sim::pathfinding::zone_map::ZoneQueryCell::Copied(destination),
                        movement_zone,
                        source_bridge,
                        destination_bridge,
                        false,
                        self.playfield_bounds()?,
                        map_size_diamond(self.playfield_bounds(), self.playfield_size_height())?,
                    )
                })();
                if reachable == Some(true) {

                    let Ok(coordinate) = foot_navigation_coordinate(
                        &self.substrate.entities,
                        self.resolved_terrain.as_ref(),
                        actor,
                    ) else {
                        break;
                    };
                    self.dispatch_live_tag_event(
                        tag,
                        TagEventInput {
                            kind: 24,
                            actor: Some(actor),
                            cell: crate::sim::movement::coord_cell(coordinate),
                            ..Default::default()
                        },
                        &mut effects,
                        rules,
                        context.registry(),
                        context.effects(),
                    );
                }
            }
            self.trigger_runtime.map_cursor = self.trigger_runtime.map_cursor.wrapping_add(1);
        }
        self.publish_trigger_effects(effects);


    }
}

pub(super) fn trigger_action_context(
    interner: &StringInterner,
    houses: &Houses,
    triggers: &crate::sim::trigger_runtime::TriggerRuntime,
    type_index: usize,
    live_index: Option<usize>,
    input: TagEventInput,
    rules: &crate::rules::ruleset::RuleSet,
) -> TriggerActionContext {
    TriggerActionContext {
        live_index,
        input,
        incoming_house: resolve_trigger_house(
            interner,
            houses,
            triggers.definitions.trigger_types[type_index]
                .owner
                .as_deref(),
            rules,
        ),
    }
}

impl Simulation {
    pub(super) fn spring_live_trigger(
        &mut self,
        index: usize,
        input: TagEventInput,
        effects: &mut Vec<TriggerEffect>,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {

        let Some(trigger) = self.trigger_runtime.trigger(index) else {
            return false;
        };
        if !trigger.enabled || trigger.pending {
            return false;
        }
        if self.trigger_runtime.spring_depth >= MAX_TRIGGER_SPRING_DEPTH {
            return false;
        }
        let type_index = trigger.type_index;
        let count = self.trigger_runtime.definitions.trigger_types[type_index]
            .actions
            .len();
        if self.trigger_runtime.spring_depth == 0 {
            self.trigger_runtime.spring_actions_left = MAX_TRIGGER_SPRING_ACTIONS;
        }
        self.trigger_runtime.spring_depth += 1;
        #[cfg(any(test, feature = "dev-overlays"))]
        let record = trace_spring(
            &self.substrate.entities,
            &self.interner,
            &mut self.trigger_runtime,
            self.session.binary_frame(),
            index,
            type_index,
            input,
        );
        let mut result = false;
        for ordinal in 0..count {
            if self.trigger_runtime.spring_actions_left == 0 {
                break;
            }
            self.trigger_runtime.spring_actions_left -= 1;

            let context = trigger_action_context(
                &self.interner,
                &self.houses,
                &self.trigger_runtime,
                type_index,
                Some(index),
                input,
                rules,
            );

            let action =
                self.trigger_runtime.definitions.trigger_types[type_index].actions[ordinal].clone();
            #[cfg(any(test, feature = "dev-overlays"))]
            if let (Some((_, seq)), Some(trace)) = (record, self.trigger_runtime.trace.as_mut()) {
                trace.parents.push((seq, ordinal));
            }
            let handled = self.apply_live_trigger_action(
                &action,
                context,
                effects,
                rules,
                overlay_registry,
                frame_effects,
            );
            #[cfg(any(test, feature = "dev-overlays"))]
            if let (Some((record, _)), Some(trace)) = (record, self.trigger_runtime.trace.as_mut())
            {
                trace.parents.pop();
                trace.springs[record]
                    .actions
                    .push((action.entry.kind, handled));
            }
            result |= handled;
        }
        self.trigger_runtime.spring_depth -= 1;
        result
    }
}

impl Simulation {
    pub(super) fn dispatch_live_tag_event(
        &mut self,
        index: usize,
        input: TagEventInput,
        effects: &mut Vec<TriggerEffect>,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        #[cfg(any(test, feature = "test-support"))]
        self.trigger_runtime
            .dispatch_trace
            .push((index, input.kind));
        #[cfg(any(test, feature = "dev-overlays"))]
        if self.trigger_runtime.tag(index).is_some()
            && let Some(trace) = self.trigger_runtime.trace.as_mut()
        {
            let parent = trace.parents.last().copied();
            if parent.is_some() || !trace.window {
                let seq = trace.next_seq();
                trace.events.push(TriggerTraceEvent::Dispatch {
                    seq,
                    binary_frame: self.session.binary_frame(),
                    parent,
                    tag: index,
                    kind: input.kind,
                    force: input.force,
                    actor: input.actor,
                    cell: input.cell,
                });
            }
        }
        let Some(tag) = self.trigger_runtime.tag(index) else {
            return false;
        };
        if self.buildup_bypass_active() || tag.pending || tag.dispatch_guard {
            return false;
        }
        let repeat = self.trigger_runtime.definitions.tag_types[tag.type_index].repeat;
        self.trigger_runtime.tags[index]
            .as_mut()
            .expect("the Tag was read live just above")
            .dispatch_guard = true;
        let mut result = false;
        let mut detach_attachment = false;
        let mut detach_all = false;

        let mut position = 0;
        while let Some(&trigger) = self
            .trigger_runtime
            .tag(index)
            .and_then(|tag| tag.triggers.get(position))
        {
            position += 1;
            if !register_live_trigger_event(
                self.buildup_bypass_active(),
                &self.substrate.entities,
                &self.interner,
                &self.session,
                &mut self.scenario_rng,
                &self.team_script_vm,
                &self.houses,
                self.resolved_terrain.as_ref(),
                &self.power_states,
                &mut self.trigger_runtime,
                trigger,
                input,
                repeat == 2,
                rules,
            ) {
                continue;
            }
            match repeat {
                0 => {
                    self.spring_live_trigger(
                        trigger,
                        input,
                        effects,
                        rules,
                        overlay_registry,
                        frame_effects,
                    );
                    Self::mark_live_trigger_for_delete(
                        &mut self.substrate,
                        &mut self.trigger_runtime,
                        trigger,
                    );
                    result = true;
                    detach_attachment = true;
                    detach_all = true;
                }
                1 => {
                    if self
                        .trigger_runtime
                        .tag(index)
                        .expect("the walk read this Tag's chain just above")
                        .refs
                        == 1
                    {
                        self.spring_live_trigger(
                            trigger,
                            input,
                            effects,
                            rules,
                            overlay_registry,
                            frame_effects,
                        );
                        Self::mark_live_trigger_for_delete(
                            &mut self.substrate,
                            &mut self.trigger_runtime,
                            trigger,
                        );
                        result = true;
                        detach_all = true;
                    } else {

                        detach_attachment = true;
                    }
                }
                2 => {
                    self.spring_live_trigger(
                        trigger,
                        input,
                        effects,
                        rules,
                        overlay_registry,
                        frame_effects,
                    );
                    result = true;
                }
                _ => {}
            }

            if self.trigger_runtime.tag(index).is_none() {
                return result;
            }
        }
        self.trigger_runtime.tags[index]
            .as_mut()
            .expect("the Tag was checked live just above")
            .dispatch_guard = false;
        let object = input.actor;
        let cell = input.cell;
        if detach_attachment {
            if let Some(object) = object
                && self
                    .trigger_runtime
                    .attachments
                    .get(&TagAttachment::Object(object))
                    == Some(&index)
            {
                self.trigger_runtime
                    .replace_trigger_tag_attachment(TagAttachment::Object(object), None);
            }
            if cell != (0, 0) {
                let identity = Self::trigger_cell_identity(&self.resolved_terrain, cell);
                self.trigger_runtime
                    .replace_cell_trigger_tag(identity, None);
            }
        }
        if detach_all {
            self.trigger_runtime.detach_live_tag(index);
            self.substrate.pending_delete.queue_tag(index);
        }
        result
    }

    pub fn global_variables(&self) -> [bool; SCENARIO_GLOBAL_COUNT] {
        global_variables(&self.trigger_runtime)
    }
}

pub fn global_variables(
    triggers: &crate::sim::trigger_runtime::TriggerRuntime,
) -> [bool; SCENARIO_GLOBAL_COUNT] {
    triggers.check_attached();
    std::array::from_fn(|index| triggers.globals_set.contains(&(index as u32)))
}

impl Simulation {

    #[cfg(feature = "dev-overlays")]
    pub fn dev_set_scenario_global(&mut self, index: i32, set: bool) {
        dev_set_scenario_global(
            &self.session,
            &mut self.scenario_rng,
            &mut self.trigger_runtime,
            index,
            set,
        )
    }
}

#[cfg(feature = "dev-overlays")]
pub fn dev_set_scenario_global(
    session: &ScenarioSession,
    rng: &mut SimRng,
    triggers: &mut crate::sim::trigger_runtime::TriggerRuntime,
    index: i32,
    set: bool,
) {
    Simulation::set_trigger_variable(session, &mut *rng, &mut *triggers, true, index, set);
}

impl Simulation {

    pub(crate) fn set_trigger_variable(
        session: &ScenarioSession,
        scenario_rng: &mut SimRng,
        trigger_runtime: &mut TriggerRuntime,
        global: bool,
        index: i32,
        set: bool,
    ) -> bool {
        let count = if global { SCENARIO_GLOBAL_COUNT } else { 100 };
        if !(0..count as i32).contains(&index) {
            return false;
        }
        #[cfg(any(test, feature = "dev-overlays"))]
        Self::trace_event(
            trigger_runtime,
            session.binary_frame(),
            |seq, binary_frame, parent| TriggerTraceEvent::Variable {
                seq,
                binary_frame,
                parent,
                global,
                index,
                set,
            },
        );
        let values = if global {
            &mut trigger_runtime.globals_set
        } else {
            &mut trigger_runtime.locals_set
        };
        let previous = values.contains(&(index as u32));
        if set {
            values.insert(index as u32);
        } else {
            values.remove(&(index as u32));
        }
        if previous != set {

            trigger_runtime.dirty[0] = true;
            let events = if global { [27, 28] } else { [36, 37] };

            let mut tag_ordinal = 0;
            while tag_ordinal < trigger_runtime.tag_order.len() {
                let tag = trigger_runtime.tag_order[tag_ordinal];

                let mut position = 0;
                while let Some(&live) = trigger_runtime
                    .tag(tag)
                    .and_then(|tag| tag.triggers.get(position))
                {
                    position += 1;
                    let typ = trigger_runtime
                        .trigger(live)
                        .expect("a live Tag chains only live Triggers")
                        .type_index;
                    if trigger_runtime.definitions.trigger_types[typ]
                        .events
                        .iter()
                        .any(|e| events.contains(&e.condition.kind) && e.condition.value == index)
                    {
                        Self::reset_trigger_timers(session, scenario_rng, trigger_runtime, live);
                    }
                }
                tag_ordinal += 1;
            }
        }
        previous
    }

    pub fn advance_triggers(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Vec<TriggerEffect> {
        let mut effects = Vec::new();
        #[cfg(any(test, feature = "dev-overlays"))]
        Self::trace_event(
            &mut self.trigger_runtime,
            self.session.binary_frame(),
            |seq, binary_frame, _| TriggerTraceEvent::Poll {
                seq,
                binary_frame,
                end: false,
            },
        );
        self.trigger_runtime.logic_cursor = 0;
        while let Some(&tag) = self
            .trigger_runtime
            .logic_tags
            .get(self.trigger_runtime.logic_cursor as usize)
        {
            let mut fired = false;
            if self.trigger_runtime.dirty[3] {
                fired = self.dispatch_live_tag_event(
                    tag,
                    TagEventInput {
                        kind: 50,
                        ..Default::default()
                    },
                    &mut effects,
                    rules,
                    overlay_registry,
                    frame_effects,
                );
            }
            if !fired && self.trigger_runtime.dirty[0] {
                for event in [27, 28, 36, 37] {
                    if self.dispatch_live_tag_event(
                        tag,
                        TagEventInput {
                            kind: event,
                            ..Default::default()
                        },
                        &mut effects,
                        rules,
                        overlay_registry,
                        frame_effects,
                    ) {
                        fired = true;
                        break;
                    }
                }
            }
            if !fired && self.trigger_runtime.dirty[2] {
                for event in [45, 46] {
                    if self.dispatch_live_tag_event(
                        tag,
                        TagEventInput {
                            kind: event,
                            ..Default::default()
                        },
                        &mut effects,
                        rules,
                        overlay_registry,
                        frame_effects,
                    ) {
                        fired = true;
                        break;
                    }
                }
            }
            if !fired {
                fired = self.dispatch_live_tag_event(
                    tag,
                    TagEventInput {
                        kind: 13,
                        ..Default::default()
                    },
                    &mut effects,
                    rules,
                    overlay_registry,
                    frame_effects,
                );
            }
            if !fired {
                fired = self.dispatch_live_tag_event(
                    tag,
                    TagEventInput {
                        kind: 51,
                        ..Default::default()
                    },
                    &mut effects,
                    rules,
                    overlay_registry,
                    frame_effects,
                );
            }

            if !fired && self.session.scenario_timer_elapsed() {
                self.dispatch_live_tag_event(
                    tag,
                    TagEventInput {
                        kind: 14,
                        ..Default::default()
                    },
                    &mut effects,
                    rules,
                    overlay_registry,
                    frame_effects,
                );
            }
            self.trigger_runtime.logic_cursor = self.trigger_runtime.logic_cursor.wrapping_add(1);
        }
        self.session.finish_scenario_timer_poll();
        self.trigger_runtime.dirty = [false; 4];
        #[cfg(any(test, feature = "dev-overlays"))]
        Self::trace_event(
            &mut self.trigger_runtime,
            self.session.binary_frame(),
            |seq, binary_frame, _| TriggerTraceEvent::Poll {
                seq,
                binary_frame,
                end: true,
            },
        );
        effects
    }
}
