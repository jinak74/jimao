use super::{EVENT_ANY, TagEventInput, TriggerRuntime};
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::trigger_runtime::dispatch::trigger_action_context;
use crate::sim::world::{FrameEffects, Simulation};
use std::collections::BTreeMap;

#[cfg(any(test, feature = "dev-overlays"))]
#[derive(Debug, Clone, Default)]
pub(super) struct TriggerTrace {
    pub(super) springs: Vec<TriggerSpringRecord>,
    pub(super) events: Vec<TriggerTraceEvent>,
    pub(super) next_seq: u32,

    pub(super) parents: Vec<(u32, usize)>,

    pub(super) window: bool,

    frame: u32,

    predicates: BTreeMap<(usize, usize), (bool, bool)>,
}

#[cfg(any(test, feature = "dev-overlays"))]
impl TriggerTrace {
    pub(super) fn next_seq(&mut self) -> u32 {
        self.next_seq += 1;
        self.next_seq - 1
    }
}

#[cfg(any(test, feature = "dev-overlays"))]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "event")]
pub enum TriggerTraceEvent {

    Poll {
        seq: u32,
        binary_frame: u32,
        end: bool,
    },

    HouseRaise {
        seq: u32,
        binary_frame: u32,
        house: String,
        end: bool,
    },

    Variable {
        seq: u32,
        binary_frame: u32,
        parent: Option<(u32, usize)>,
        global: bool,
        index: i32,
        set: bool,
    },

    TagConstructed {
        seq: u32,
        binary_frame: u32,
        parent: Option<(u32, usize)>,
        tag: TraceTag,
    },

    Init {
        seq: u32,
        binary_frame: u32,
        tags: Vec<TraceTag>,
        logic: Vec<usize>,
        map: Vec<usize>,
        houses: Vec<(String, Vec<usize>)>,
        dirty: [bool; 4],
        globals: Vec<u32>,
        locals: Vec<u32>,
    },

    Dispatch {
        seq: u32,
        binary_frame: u32,
        parent: Option<(u32, usize)>,
        tag: usize,
        kind: i32,
        force: bool,
        actor: Option<u64>,
        cell: (i16, i16),
    },

    Predicate {
        seq: u32,
        binary_frame: u32,
        parent: Option<(u32, usize)>,
        trigger: usize,
        ordinal: usize,
        result: bool,
        persist: bool,
    },

    PlacementRefused {
        seq: u32,
        binary_frame: u32,
        parent: Option<(u32, usize)>,
        cell: (i16, i16),
    },

    Refs {
        seq: u32,
        binary_frame: u32,
        parent: Option<(u32, usize)>,
        tag: usize,
        refs: i32,
    },
}

#[cfg(any(test, feature = "dev-overlays"))]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct TraceTag {
    pub tag: usize,
    pub tag_type: String,
    pub refs: i32,
    pub triggers: Vec<(usize, String, bool)>,
}

#[cfg(any(test, feature = "dev-overlays"))]
const REPLAYED_EVENT_KINDS: [i32; 8] = [EVENT_ANY, 13, 14, 27, 28, 36, 37, 47];

#[cfg(any(test, feature = "dev-overlays"))]
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct TriggerSpringRecord {

    pub seq: u32,

    pub parent: Option<(u32, usize)>,
    pub binary_frame: u32,

    pub trigger: String,

    pub tag: Option<(usize, String)>,

    pub forced: bool,

    pub raised_kind: i32,

    pub actor: Option<(u64, String)>,

    pub cell: (i16, i16),

    pub actions: Vec<(i32, bool)>,
}

#[cfg(any(test, feature = "dev-overlays"))]
pub(super) fn trace_spring(
    entities: &EntityStore,
    interner: &StringInterner,
    triggers: &mut crate::sim::trigger_runtime::TriggerRuntime,
    binary_frame: u32,
    live: usize,
    type_index: usize,
    input: TagEventInput,
) -> Option<(usize, u32)> {
    let runtime = &*triggers;
    runtime.trace.as_ref()?;
    let tag = runtime.tag_order.iter().copied().find(|&tag| {
        runtime
            .tag(tag)
            .is_some_and(|live_tag| live_tag.triggers.contains(&live))
    });
    let tag = tag.map(|tag| {
        let tag_type = runtime
            .tag(tag)
            .expect("the Tag was found live just above")
            .type_index;
        (tag, runtime.definitions.tag_types[tag_type].id.clone())
    });
    let record = TriggerSpringRecord {
        seq: 0,
        parent: None,
        binary_frame,
        trigger: runtime.definitions.trigger_types[type_index].id.clone(),
        tag,
        forced: input.force,
        raised_kind: input.kind,
        actor: input.actor.map(|id| {
            let type_id = entities
                .get(id)
                .map_or("?", |entity| interner.resolve(entity.type_ref()));
            (id, type_id.to_owned())
        }),
        cell: input.cell,
        actions: Vec::new(),
    };
    let trace = triggers.trace.as_mut()?;
    let seq = trace.next_seq();
    let parent = trace.parents.last().copied();
    trace.springs.push(TriggerSpringRecord {
        seq,
        parent,
        ..record
    });
    Some((trace.springs.len() - 1, seq))
}

impl Simulation {

    #[cfg(any(test, feature = "dev-overlays"))]
    pub(super) fn trace_event(
        trigger_runtime: &mut TriggerRuntime,
        binary_frame: u32,
        event: impl FnOnce(u32, u32, Option<(u32, usize)>) -> TriggerTraceEvent,
    ) {
        if let Some(trace) = trigger_runtime.trace.as_mut() {
            let seq = trace.next_seq();
            let parent = trace.parents.last().copied();
            let event = event(seq, binary_frame, parent);
            if let TriggerTraceEvent::Poll { end, .. } | TriggerTraceEvent::HouseRaise { end, .. } =
                event
            {
                trace.window = !end;
            }
            trace.frame = binary_frame;
            trace.events.push(event);
        }
    }
}

#[cfg(any(test, feature = "dev-overlays"))]
pub(crate) fn trace_placement_refused(
    triggers: &mut crate::sim::trigger_runtime::TriggerRuntime,
    u32: u32,
    cell: (i16, i16),
) {
    Simulation::trace_event(&mut *triggers, u32, |seq, binary_frame, parent| {
        TriggerTraceEvent::PlacementRefused {
            seq,
            binary_frame,
            parent,
            cell,
        }
    });
}

#[cfg(any(test, feature = "dev-overlays"))]
pub(super) fn trace_predicate(
    triggers: &mut crate::sim::trigger_runtime::TriggerRuntime,
    binary_frame: u32,
    trigger: usize,
    ordinal: usize,
    result: bool,
    persist: bool,
) {
    let runtime = &mut *triggers;
    let Some(trace) = runtime.trace.as_mut() else {
        return;
    };
    let type_index = runtime.triggers[trigger]
        .as_ref()
        .expect("callers trace a live Trigger")
        .type_index;
    let kind = runtime.definitions.trigger_types[type_index].events[ordinal]
        .condition
        .kind;
    if REPLAYED_EVENT_KINDS.contains(&kind)
        || trace
            .predicates
            .insert((trigger, ordinal), (result, persist))
            == Some((result, persist))
    {
        return;
    }
    let seq = trace.next_seq();
    let parent = trace.parents.last().copied();
    trace.events.push(TriggerTraceEvent::Predicate {
        seq,
        binary_frame,
        parent,
        trigger,
        ordinal,
        result,
        persist,
    });
}

impl Simulation {

    #[cfg(any(test, feature = "dev-overlays"))]
    pub fn record_trigger_springs(&mut self, on: bool) {
        record_trigger_springs(
            &self.interner,
            &mut self.trigger_runtime,
            self.session.binary_frame(),
            on,
        )
    }
}

#[cfg(any(test, feature = "dev-overlays"))]
pub fn record_trigger_springs(
    interner: &StringInterner,
    triggers: &mut crate::sim::trigger_runtime::TriggerRuntime,
    binary_frame: u32,
    on: bool,
) {
    triggers.trace = on.then(TriggerTrace::default);
    if !on {
        return;
    }
    let runtime = &*triggers;
    let tags = runtime
        .tag_order
        .iter()
        .map(|&tag| runtime.trace_tag(tag))
        .collect();
    let houses = runtime
        .house_tags
        .iter()
        .map(|(&house, tags)| (interner.resolve(house).to_owned(), tags.clone()))
        .collect();
    let init = TriggerTraceEvent::Init {
        seq: 0,
        binary_frame,
        tags,
        logic: runtime.logic_tags.clone(),
        map: runtime.map_tags.clone(),
        houses,
        dirty: runtime.dirty,
        globals: runtime.globals_set.iter().copied().collect(),
        locals: runtime.locals_set.iter().copied().collect(),
    };
    let trace = triggers
        .trace
        .as_mut()
        .expect("recording was switched on at the top");
    trace.next_seq = 1;
    trace.frame = binary_frame;
    trace.events.push(init);
}

impl Simulation {

    #[cfg(any(test, feature = "dev-overlays"))]
    pub fn take_trigger_trace(&mut self) -> (Vec<TriggerSpringRecord>, Vec<TriggerTraceEvent>) {
        take_trigger_trace(&mut self.trigger_runtime)
    }
}

#[cfg(any(test, feature = "dev-overlays"))]
pub fn take_trigger_trace(
    triggers: &mut crate::sim::trigger_runtime::TriggerRuntime,
) -> (Vec<TriggerSpringRecord>, Vec<TriggerTraceEvent>) {
    triggers
        .trace
        .as_mut()
        .map(|trace| {
            (
                std::mem::take(&mut trace.springs),
                std::mem::take(&mut trace.events),
            )
        })
        .unwrap_or_default()
}

impl Simulation {

    #[cfg(any(test, feature = "dev-overlays"))]
    pub fn dev_replay_scenario_timer_actions(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
        trigger_id: &str,
    ) -> Option<usize> {
        let source = self.trigger_runtime.definitions.trigger_type(trigger_id)?;
        let actions: Vec<_> = self.trigger_runtime.definitions.trigger_types[source]
            .actions
            .iter()
            .filter(|action| matches!(action.entry.kind, 23..=27 | 103))
            .cloned()
            .collect();
        if actions.is_empty() {
            return None;
        }
        let mut effects = Vec::with_capacity(actions.len());
        for action in &actions {
            if !self.apply_live_trigger_action(
                action,
                trigger_action_context(
                    &self.interner,
                    &self.houses,
                    &self.trigger_runtime,
                    source,
                    None,
                    TagEventInput::default(),
                    rules,
                ),
                &mut effects,
                rules,
                None,
                &mut FrameEffects::default(),
            ) {
                return None;
            }
        }
        debug_assert!(effects.is_empty());
        Some(actions.len())
    }
}

impl TriggerRuntime {

    #[cfg(any(test, feature = "dev-overlays"))]
    pub(super) fn trace_tag(&self, tag: usize) -> TraceTag {
        let live = self.tag(tag).expect("callers trace a live Tag");
        TraceTag {
            tag,
            tag_type: self.definitions.tag_types[live.type_index].id.clone(),
            refs: live.refs,
            triggers: live
                .triggers
                .iter()
                .map(|&trigger| {
                    let live = self
                        .trigger(trigger)
                        .expect("a live Tag chains only live Triggers");
                    let id = self.definitions.trigger_types[live.type_index].id.clone();
                    (trigger, id, live.enabled)
                })
                .collect(),
        }
    }

    #[cfg(any(test, feature = "dev-overlays"))]
    pub(super) fn trace_refs(&mut self, tag: usize) {
        let refs = self.tag(tag).expect("callers trace a live Tag").refs;
        if let Some(trace) = self.trace.as_mut() {
            let seq = trace.next_seq();
            let parent = trace.parents.last().copied();
            trace.events.push(TriggerTraceEvent::Refs {
                seq,
                binary_frame: trace.frame,
                parent,
                tag,
                refs,
            });
        }
    }
}
