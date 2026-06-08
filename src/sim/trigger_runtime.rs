use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};

use crate::map::actions::ActionEntry;
use crate::map::cell_index::NativeCellIdentity;
use crate::map::events::EventCondition;
#[cfg(test)]
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ini_value::crt_atoi;
#[cfg(test)]
use crate::sim::rng::SimRng;
use crate::sim::timer::CdTimer;
#[cfg(test)]
use crate::sim::world::FrameEffects;
#[cfg(test)]
use crate::sim::world::SimSoundEvent;
#[cfg(all(test, tests_sim_trigger))]
use crate::sim::world::Simulation;
use crate::util::state_hasher::hash_indices;

const ACTION_PLAY_SOUND: i32 = 19;
const ACTION_FORCE_TRIGGER: i32 = 22;
const ACTION_SET_GLOBAL: i32 = 28;
const ACTION_CLEAR_GLOBAL: i32 = 29;
const ACTION_CHANGE_VISIBLE_MAP_AREA: i32 = 40;
const ACTION_CENTER_CAMERA: i32 = 48;
const ACTION_ENABLE_TRIGGER: i32 = 53;
const ACTION_DISABLE_TRIGGER: i32 = 54;
const ACTION_SET_LOCAL: i32 = 56;
const ACTION_CLEAR_LOCAL: i32 = 57;

const MAX_TRIGGER_SPRING_DEPTH: usize = 32;
const MAX_TRIGGER_SPRING_ACTIONS: usize = 4096;
const ACTION_DAMAGE_AT_WAYPOINT: i32 = 63;
const ACTION_ANNOUNCE_WIN: i32 = 67;
const ACTION_ANNOUNCE_LOSE: i32 = 68;
const ACTION_END_SCENARIO: i32 = 69;
const ACTION_PLAY_SOUND_AT_WAYPOINT: i32 = 99;
const ACTION_JUMP_CAMERA: i32 = 112;
const ACTION_SET_SUPER_CHARGE_PERCENTAGE: i32 = 129;
const ACTION_SET_ALTERNATE_BASE: i32 = 137;
const ACTION_CLEAR_ALTERNATE_BASE: i32 = 138;

const EVENT_ATTACKED: i32 = 6;
const EVENT_ANY: i32 = 8;
const EVENT_BRIDGE_COLLAPSED: i32 = 31;
const EVENT_GLOBAL_IS_SET: i32 = 27;
const EVENT_GLOBAL_IS_CLEAR: i32 = 28;
const EVENT_LOCAL_IS_SET: i32 = 36;
const EVENT_LOCAL_IS_CLEAR: i32 = 37;
const EVENT_ELAPSED_SCENARIO_TIME: i32 = 47;
const EVENT_TECHTYPE_EXISTS: i32 = 60;
const EVENT_TECHTYPE_DOES_NOT_EXIST: i32 = 61;
const LOGICAL_FRAMES_PER_SECOND: i32 = crate::util::fixed_math::RA2_LOGIC_FRAMES_PER_SECOND as i32;

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ThemeRequest {
    Name(String),
    Index(i32),
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum TriggerEffect {
    CameraAtCoord {
        coord: [i32; 3],
        velocity: Option<i32>,
    },
    RecentEventCell {
        cell: (i16, i16),
    },
    InputLockChanged {
        locked: bool,
        was_locked: bool,
    },

    CancelPlacementModes,
    LocalizedMessage {
        csf_label: String,
    },

    SelectSidebarTab {
        index: i32,
    },

    FlashSidebarCameo {
        category: crate::sim::production::ProductionCategory,
        type_index: i32,
        duration: i32,
        frame: i32,
    },

    BridgeStateChanged,

    RadarMovie {
        index: i32,
        pause_simulation: bool,
    },

    FullscreenMovie {
        index: i32,
    },

    ChronoScreen {
        command: crate::sim::superweapon::chrono_screen::ChronoScreenCommand,
    },

    ScenarioPause {
        duration: i32,
        outermost: bool,
    },
    ScenarioResume,

    MusicTheme {
        request: ThemeRequest,
    },

    HomeCamera {
        coord: Option<[i32; 3]>,
    },

    TalkBubble {
        actor: Option<u64>,
        value: i32,
        duration: i32,
    },

    EvaVoice {
        index: i32,
    },

}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
enum DefinitionReference {
    Team(usize),
    Trigger(usize),
    Tag(usize),
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct RuntimeAction {
    entry: ActionEntry,
    reference: Option<DefinitionReference>,

    value: Option<i32>,

    sound: Option<crate::rules::sound_ini::SoundReference>,
}

impl RuntimeAction {
    fn playback_operand(&self) -> bool {
        let kind = self.entry.kind;
        match self.entry.params.first().map_or(0, |value| crt_atoi(value)) {
            6 => kind == 21,
            7 => matches!(kind, 19 | 98 | 99),
            8 => kind == 20,
            _ => matches!(kind, 19 | 20 | 21 | 98 | 99),
        }
    }

    fn retain_network_playback(&mut self) {
        if !self.playback_operand() || self.entry.kind == 20 {
            return;
        }
        use crate::rules::sound_ini::SoundReference;
        self.sound = match self.entry.params.first().map_or(0, |value| crt_atoi(value)) {
            6 | 7 => self
                .entry
                .params
                .get(1)
                .filter(|name| !name.is_empty())
                .map(|name| SoundReference::Name(name.to_ascii_uppercase())),
            _ => self
                .value
                .filter(|index| *index >= 0)
                .map(SoundReference::Index),
        };
    }
}

impl Hash for RuntimeAction {
    fn hash<H: Hasher>(&self, hasher: &mut H) {
        self.entry.hash(hasher);
        self.reference.hash(hasher);

        if !self.playback_operand() {
            self.value.hash(hasher);
            self.sound.hash(hasher);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct RuntimeEvent {
    condition: EventCondition,
    retained_house: Option<crate::sim::intern::InternedId>,
}
impl From<EventCondition> for RuntimeEvent {
    fn from(condition: EventCondition) -> Self {
        Self {
            condition,
            retained_house: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct TriggerType {
    id: String,
    owner: Option<String>,
    linked: Option<usize>,
    enabled: bool,

    difficulty: [bool; 3],
    events: Vec<RuntimeEvent>,

    transfer_on_capture: bool,
    actions: Vec<RuntimeAction>,
}

impl TriggerType {

    fn new(id: String) -> Self {
        Self {
            id,
            owner: None,
            linked: None,
            enabled: true,
            difficulty: [true; 3],
            events: Vec::new(),
            transfer_on_capture: false,
            actions: Vec::new(),
        }
    }
    fn admits_difficulty(&self, difficulty: i32) -> bool {
        usize::try_from(difficulty)
            .ok()
            .and_then(|i| self.difficulty.get(i))
            .copied()
            .unwrap_or(true)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct TagType {
    id: String,

    name: String,
    repeat: i32,
    trigger: Option<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct RuntimeDefinitions {
    team_types: Vec<String>,

    team_tags: Vec<Option<usize>>,
    trigger_types: Vec<TriggerType>,
    tag_types: Vec<TagType>,
}

mod actions;
mod definitions;
mod dispatch;
mod events;
mod lifecycle;
#[cfg(any(test, feature = "dev-overlays"))]
mod trace;



use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::world::house_by_country_index;
pub(crate) use actions::talk_bubble_set_object_and_frame;
pub(crate) use ares::raise_ares_super_event;
#[cfg(test)]
use definitions::event_classification;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use dispatch::cell_trigger_tag_for_test;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use dispatch::clear_tag_dispatch_trace_for_test;
pub(crate) use dispatch::dispatch_airborne_cell_tag_event;
pub(crate) use dispatch::global_variables;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use dispatch::tag_dispatch_trace_for_test;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use dispatch::trigger_local_is_set_for_test;
pub(crate) use lifecycle::attach_object_trigger_tag;
pub(crate) use lifecycle::attach_team_trigger_tag;
pub(crate) use lifecycle::classify_map_triggers;
pub(crate) use lifecycle::delete_live_tag;
#[cfg(test)]
pub(crate) use lifecycle::inherit_local_variables_for_fresh_load;
pub(crate) use lifecycle::initialize_trigger_definitions;
pub(crate) use lifecycle::install_authored_cell_trigger_tags;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use lifecycle::install_team_ai_registry;
pub(crate) use lifecycle::object_has_trigger_tag;
#[cfg(test)]
pub(crate) use lifecycle::retain_local_variables_for_fresh_load;
pub(crate) use lifecycle::trigger_definitions_prepared;
pub(crate) use lifecycle::validate_restored_trigger_runtime;
#[cfg(any(test, feature = "dev-overlays"))]
use trace::TriggerTrace;
#[cfg(any(test, feature = "dev-overlays"))]
pub(crate) use trace::trace_placement_refused;
#[cfg(any(test, feature = "dev-overlays"))]
pub use trace::{TraceTag, TriggerSpringRecord, TriggerTraceEvent};

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct LiveTrigger {
    type_index: usize,
    timer: CdTimer,
    completed: u32,

    retained_house: Option<crate::sim::intern::InternedId>,
    enabled: bool,
    pending: bool,
}
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct LiveTag {
    type_index: usize,

    triggers: Vec<usize>,

    refs: i32,
    attached_cell: (i16, i16),
    pending: bool,
    dispatch_guard: bool,
}

impl Hash for LiveTag {
    fn hash<H: Hasher>(&self, hasher: &mut H) {
        self.type_index.hash(hasher);
        hash_indices(&self.triggers, hasher);
        self.refs.hash(hasher);
        self.attached_cell.hash(hasher);
        self.pending.hash(hasher);
        self.dispatch_guard.hash(hasher);
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
enum TagAttachment {
    Object(u64),
    Team(u64),
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct TriggerRuntime {
    globals_set: BTreeSet<u32>,
    locals_set: BTreeSet<u32>,
    definitions: RuntimeDefinitions,
    tags: Vec<Option<LiveTag>>,
    triggers: Vec<Option<LiveTrigger>>,

    tag_order: Vec<usize>,
    trigger_order: Vec<usize>,
    logic_tags: Vec<usize>,
    map_tags: Vec<usize>,
    house_tags: BTreeMap<crate::sim::intern::InternedId, Vec<usize>>,
    attachments: BTreeMap<TagAttachment, usize>,

    cell_tags: BTreeMap<NativeCellIdentity, usize>,

    dirty: [bool; 4],
    logic_cursor: i32,
    map_cursor: i32,
    definitions_prepared: bool,
    classified: bool,

    #[serde(skip)]
    detached: bool,

    #[serde(skip)]
    spring_depth: usize,
    #[serde(skip)]
    spring_actions_left: usize,
    #[cfg(any(test, feature = "test-support"))]
    #[serde(skip)]
    fixture_difficulty: Option<i32>,
    #[cfg(any(test, feature = "test-support"))]
    #[serde(skip)]
    action_trace: Vec<(i32, i32)>,
    #[cfg(any(test, feature = "test-support"))]
    #[serde(skip)]
    dispatch_trace: Vec<(usize, i32)>,
    #[cfg(any(test, feature = "test-support"))]
    #[serde(skip)]
    freed_trace: Vec<&'static str>,

    #[cfg(any(test, feature = "test-support"))]
    #[serde(skip)]
    stop_before_action: Option<i32>,

    #[cfg(any(test, feature = "dev-overlays"))]
    #[serde(skip)]
    trace: Option<TriggerTrace>,
}

#[derive(Debug)]
pub struct RetainedLocalVariables {
    set: BTreeSet<u32>,
}

impl PartialEq for TriggerRuntime {
    fn eq(&self, other: &Self) -> bool {
        self.globals_set == other.globals_set
            && self.locals_set == other.locals_set
            && self.definitions == other.definitions
            && self.tags == other.tags
            && self.triggers == other.triggers
            && self.tag_order == other.tag_order
            && self.trigger_order == other.trigger_order
            && self.logic_tags == other.logic_tags
            && self.map_tags == other.map_tags
            && self.house_tags == other.house_tags
            && self.attachments == other.attachments
            && self.cell_tags == other.cell_tags
            && self.dirty == other.dirty
            && self.logic_cursor == other.logic_cursor
            && self.map_cursor == other.map_cursor
            && self.definitions_prepared == other.definitions_prepared
            && self.classified == other.classified
    }
}
impl Eq for TriggerRuntime {}

impl TriggerRuntime {

    pub(crate) fn detached() -> Self {
        Self {
            detached: true,
            ..Self::default()
        }
    }

    #[inline]
    pub(crate) fn check_attached(&self) {
        debug_assert!(
            !self.detached,
            "read of the triggers of a presentation copy of the world: only the live world holds them"
        );
    }

    pub(crate) fn team_type_at(&self, index: usize) -> Option<&str> {
        self.definitions.team_types.get(index).map(String::as_str)
    }

    pub(crate) fn delete_live_trigger(&mut self, index: usize) {
        if self.trigger(index).is_none() {
            return;
        }
        for tag in self.tags.iter_mut().flatten() {
            tag.triggers.retain(|&t| t != index);
        }
        self.trigger_order.retain(|&t| t != index);
        self.triggers[index] = None;
        #[cfg(any(test, feature = "test-support"))]
        self.freed_trace.push("trigger");
    }

    pub(crate) fn has_live_tag(&self, id: usize) -> bool {
        self.tag(id).is_some()
    }
    pub(crate) fn has_live_trigger(&self, id: usize) -> bool {
        self.trigger(id).is_some()
    }

    pub(crate) fn initialize_cell_trigger_lines(
        &self,
        bounds: crate::sim::scenario_bootstrap::NativeStartBounds,
        terrain: &mut ResolvedTerrainGrid,
        cells: impl Iterator<Item = (i32, i32)>,
    ) {
        for (x, y) in cells {
            let source = terrain.native_cell_identity((x as i16, y as i16));
            let Some(tag) = self.cell_tags.get(&source).copied() else {
                continue;
            };
            let Some(tag) = self.tag(tag) else {
                continue;
            };
            let coord = terrain.native_cell_coord(source);
            let (kind, count, flag) = if self.definitions.has_event(tag.type_index, 25) {
                (25, bounds.width, 0x100000)
            } else if self.definitions.has_event(tag.type_index, 26) {
                (26, bounds.height, 0x200000)
            } else {
                continue;
            };
            for offset in 0..count {
                let cell = if kind == 25 {
                    (bounds.min_rx.wrapping_add(offset) as i16, coord.1)
                } else {
                    (coord.0, bounds.min_ry.wrapping_add(offset) as i16)
                };
                let identity = terrain.native_cell_identity(cell);
                let flags = terrain.native_cell_flags(identity) | flag;
                terrain.write_native_cell_flags(identity, flags);
            }
        }
    }
    pub(crate) fn hash_state(&self, hasher: &mut impl Hasher) {

        self.hash_globals(hasher);
        self.hash_locals(hasher);
        self.hash_definitions(hasher);
        self.hash_live(hasher);
    }

    pub(crate) fn hash_globals(&self, hasher: &mut impl Hasher) {
        self.globals_set.hash(hasher);
    }

    pub(crate) fn hash_locals(&self, hasher: &mut impl Hasher) {
        self.locals_set.hash(hasher);
    }

    pub(crate) fn hash_definitions(&self, hasher: &mut impl Hasher) {
        self.definitions.hash(hasher);
    }

    pub(crate) fn hash_live(&self, hasher: &mut impl Hasher) {
        self.tags.hash(hasher);
        self.triggers.hash(hasher);
        hash_indices(&self.tag_order, hasher);
        hash_indices(&self.trigger_order, hasher);
        hash_indices(&self.logic_tags, hasher);
        hash_indices(&self.map_tags, hasher);
        self.house_tags.len().hash(hasher);
        for (house, tags) in &self.house_tags {
            house.hash(hasher);
            hash_indices(tags, hasher);
        }
        self.attachments.hash(hasher);
        self.cell_tags.hash(hasher);
        self.dirty.hash(hasher);
        self.logic_cursor.hash(hasher);
        self.map_cursor.hash(hasher);
        self.definitions_prepared.hash(hasher);
        self.classified.hash(hasher);

    }




    #[inline]
    pub(crate) fn object_event_listened(&self, subject: u64, _kind: i32) -> bool {
        self.attachments
            .contains_key(&TagAttachment::Object(subject))
    }




    pub(crate) fn fold_match_checksum(
        &self,
        frame: i32,
        checksum: &mut crate::sim::multiplayer_checksum::RetailChecksumAccumulator,
    ) {
        for &index in &self.globals_set {
            checksum.fold_value(index);
        }
        for &index in &self.locals_set {
            checksum.fold_value(index | 0x8000_0000);
        }
        for trigger in self.trigger_order.iter().filter_map(|&i| self.trigger(i)) {
            checksum.fold_value(trigger.type_index as u32);
            checksum.fold_value(u32::from(trigger.pending) | u32::from(trigger.enabled) << 1);
            checksum.fold_value(trigger.timer.remaining(frame) as u32);
            checksum.fold_value(trigger.completed);
        }
        for tag in self.tag_order.iter().filter_map(|&i| self.tag(i)) {
            checksum.fold_value(tag.type_index as u32);
            checksum.fold_value(u32::from(tag.pending));
        }
    }
    fn tag(&self, index: usize) -> Option<&LiveTag> {
        self.tags.get(index)?.as_ref()
    }
    fn trigger(&self, index: usize) -> Option<&LiveTrigger> {
        self.triggers.get(index)?.as_ref()
    }
    fn evaluate_event(
        &self,
        condition: &EventCondition,
        current_frame: u32,
        entities: &EntityStore,
        interner: &StringInterner,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> bool {
        match condition.kind {
            EVENT_ELAPSED_SCENARIO_TIME => {
                condition.value <= (current_frame as i32) / LOGICAL_FRAMES_PER_SECOND
            }
            EVENT_GLOBAL_IS_SET
            | EVENT_GLOBAL_IS_CLEAR
            | EVENT_LOCAL_IS_SET
            | EVENT_LOCAL_IS_CLEAR => {
                let global = matches!(condition.kind, EVENT_GLOBAL_IS_SET | EVENT_GLOBAL_IS_CLEAR);
                let limit = if global { 50 } else { 100 };
                if !(0..limit).contains(&condition.value) {

                    return false;
                }
                let values = if global {
                    &self.globals_set
                } else {
                    &self.locals_set
                };
                values.contains(&(condition.value as u32))
                    == matches!(condition.kind, EVENT_GLOBAL_IS_SET | EVENT_LOCAL_IS_SET)
            }
            EVENT_TECHTYPE_EXISTS | EVENT_TECHTYPE_DOES_NOT_EXIST => {

                let Some(object) = condition
                    .type_name
                    .as_deref()
                    .and_then(|name| rules.native_techno_type_exact(name))
                else {
                    return false;
                };
                let count = count_techtype(entities, interner, object);
                if condition.kind == EVENT_TECHTYPE_EXISTS {

                    !entities.is_empty() && count as i64 >= i64::from(condition.value)
                } else {
                    count == 0
                }
            }
            _ => false,
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(crate) struct TagEventInput {
    kind: i32,
    actor: Option<u64>,
    source: Option<u64>,
    cell: (i16, i16),
    force: bool,

    ares_source: Option<AresEventSource>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TagNote {

    Object { subject: u64, input: TagEventInput },

    Live { tag: usize, input: TagEventInput },

    HouseAttacked(crate::sim::intern::InternedId),

    AresSuper {
        owner: crate::sim::intern::InternedId,
        kind: i32,
        source: AresEventSource,
    },
}

impl TagNote {

    pub(crate) fn object(subject: u64, kind: i32, actor: Option<u64>, source: Option<u64>) -> Self {
        Self::Object {
            subject,
            input: TagEventInput {
                kind,
                actor,
                source,
                ..Default::default()
            },
        }
    }

    pub(crate) fn ares(subject: u64, kind: i32, source: Option<AresEventSource>) -> Self {
        Self::Object {
            subject,
            input: TagEventInput {
                kind,
                actor: Some(subject),
                ares_source: source,
                ..Default::default()
            },
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum AresEventSource {

    House(crate::sim::intern::InternedId),

    Super(crate::sim::intern::InternedId),

    Launch {
        sw_type: crate::sim::intern::InternedId,
        cell: (i16, i16),
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum TeamTagOrder {
    Forward,
    Reverse,
}

#[derive(Clone, Copy)]
struct TriggerActionContext {
    live_index: Option<usize>,
    incoming_house: Option<crate::sim::intern::InternedId>,
    input: TagEventInput,
}

pub const SCENARIO_GLOBAL_COUNT: usize = 50;

impl TriggerRuntime {

    pub(super) fn reconstruct_dummy_for_map_resize(&mut self) {
        self.cell_tags.remove(&NativeCellIdentity::Dummy);
    }

    fn replace_cell_trigger_tag(&mut self, cell: NativeCellIdentity, tag: Option<usize>) {
        if let Some(previous) = self.cell_tags.remove(&cell)
            && let Some(old) = self.tags[previous].as_mut()
        {
            old.refs = old.refs.wrapping_sub(1);
            #[cfg(any(test, feature = "dev-overlays"))]
            self.trace_refs(previous);
        }
        if let Some(tag) = tag {
            self.cell_tags.insert(cell, tag);
            let live = self.tags[tag]
                .as_mut()
                .expect("a Tag handed to a cell is a live Tag");
            live.refs = live.refs.wrapping_add(1);
            #[cfg(any(test, feature = "dev-overlays"))]
            self.trace_refs(tag);
        }
    }
    fn replace_trigger_tag_attachment(
        &mut self,
        attachment: TagAttachment,
        tag: Option<usize>,
    ) -> bool {
        if let Some(previous) = self.attachments.remove(&attachment)
            && let Some(old) = self.tags[previous].as_mut()
            && matches!(attachment, TagAttachment::Object(_))
        {
            old.refs = old.refs.wrapping_sub(1);
            #[cfg(any(test, feature = "dev-overlays"))]
            self.trace_refs(previous);
        }
        if let Some(tag) = tag {
            self.attachments.insert(attachment, tag);
            let live = self.tags[tag]
                .as_mut()
                .expect("a Tag handed to an attachment is a live Tag");
            if matches!(attachment, TagAttachment::Object(_)) {
                live.refs = live.refs.wrapping_add(1);
                #[cfg(any(test, feature = "dev-overlays"))]
                self.trace_refs(tag);
            }
        }
        tag.is_some()
    }

    pub(crate) fn finalize_object_trigger_tag_attachment(&mut self, object: u64) {
        self.attachments.remove(&TagAttachment::Object(object));

    }
    pub(crate) fn attach_team_member_trigger_tag(&mut self, team: u64, object: u64) {

        let Some(tag) = self.attachments.get(&TagAttachment::Team(team)).copied() else {
            return;
        };
        self.replace_trigger_tag_attachment(TagAttachment::Object(object), Some(tag));
    }

    pub(crate) fn clear_team_member_trigger_tag(&mut self, team: u64, object: u64) {
        if let Some(&tag) = self.attachments.get(&TagAttachment::Team(team))
            && self.attachments.get(&TagAttachment::Object(object)) == Some(&tag)
        {
            self.replace_trigger_tag_attachment(TagAttachment::Object(object), None);
        }
    }
    fn detach_live_tag(&mut self, index: usize) {

        self.logic_tags.retain(|&tag| tag != index);
        self.map_tags.retain(|&tag| tag != index);
        for tags in self.house_tags.values_mut() {
            tags.retain(|&tag| tag != index);
        }
        let attachments: Vec<_> = self
            .attachments
            .iter()
            .filter_map(|(&id, &tag)| (tag == index).then_some(id))
            .collect();
        for attachment in attachments {
            self.replace_trigger_tag_attachment(attachment, None);
        }
        let cells: Vec<_> = self
            .cell_tags
            .iter()
            .filter_map(|(&cell, &tag)| (tag == index).then_some(cell))
            .collect();
        for cell in cells {
            self.replace_cell_trigger_tag(cell, None);
        }
    }
    fn adjust_tag_destructor_cursors(&mut self, flags: u8, game_state: i32, started: bool) {
        if (game_state as u8) == 0 || !started {
            return;
        }
        for (bit, cursor, count) in [
            (16, &mut self.logic_cursor, self.logic_tags.len()),
            (4, &mut self.map_cursor, self.map_tags.len()),
        ] {
            if flags & bit != 0 && *cursor >= -1 {
                *cursor = cursor.wrapping_sub(1);
                if *cursor < 0 && count == 0 {
                    *cursor = 0;
                }
            }
        }
    }

    pub(crate) fn mark_crate_pickup_event(&mut self) {
        self.dirty[3] = true;
    }

    pub(crate) fn mark_ambient_light_changed(&mut self) {
        self.dirty[2] = true;
    }

    pub(crate) fn object_tag_is_transferable(&self, object: u64) -> bool {
        self.attachments
            .get(&TagAttachment::Object(object))
            .and_then(|&tag| self.tag(tag))
            .is_some_and(|tag| {
                tag.triggers.iter().any(|&live| {
                    self.trigger(live).is_some_and(|trigger| {
                        self.definitions.trigger_types[trigger.type_index].transfer_on_capture
                    })
                })
            })
    }

    pub(crate) fn transfer_object_tag(&mut self, source: u64, target: u64) {
        if self.object_tag_is_transferable(source) {
            let attachment = TagAttachment::Object(source);
            let tag = self.attachments.get(&attachment).copied();
            self.replace_trigger_tag_attachment(TagAttachment::Object(target), tag);
        }
    }
}

fn validate_live_registry<T>(
    family: &str,
    entries: &[Option<T>],
    order: &[usize],
) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for &index in order {
        if !seen.insert(index) || entries.get(index).is_none_or(Option::is_none) {
            return Err(format!("{family} registry has an invalid identity {index}"));
        }
    }
    if seen.len() != entries.iter().flatten().count() {
        return Err(format!("{family} storage and active registry disagree"));
    }
    Ok(())
}

fn resolve_trigger_house(
    interner: &StringInterner,
    houses: &Houses,
    trigger_owner: Option<&str>,
    rules: &crate::rules::ruleset::RuleSet,
) -> Option<crate::sim::intern::InternedId> {
    let trigger_house_type = rules.trigger_house_type_index(trigger_owner?)?;
    house_by_country_index(interner, houses, trigger_house_type, rules)
}

fn parse_visible_map_area(fields: &[String]) -> Option<[i32; 4]> {
    let atoi = |index: usize| {
        fields
            .get(index)
            .map(|field| crate::rules::ini_value::crt_atoi(field))
    };
    Some([atoi(2)?, atoi(3)?, atoi(4)?, atoi(5)?])
}

fn count_techtype(
    entities: &EntityStore,
    interner: &StringInterner,
    object: &crate::rules::object_type::ObjectType,
) -> usize {

    let Some(type_id) = interner.get(&object.id) else {
        return 0;
    };
    let category = crate::map::entities::EntityCategory::from(object.category);
    entities
        .values()
        .filter(|e| e.category() == category && e.type_ref() == type_id)
        .count()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggerEventView {
    pub kind: i32,
    pub value: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggerActionView {
    pub kind: i32,
    pub team_type: Option<String>,
    pub value: Option<i32>,
    pub waypoint: Option<u32>,

    pub enable_trigger: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TriggerDefinitionView {
    pub events: Vec<TriggerEventView>,
    pub actions: Vec<TriggerActionView>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArmedTriggerView {

    pub trigger_id: String,
    pub enabled: bool,

    pub completed_event_bits: u32,

    pub timer_remaining_frames: Option<i32>,

    pub definition: TriggerDefinitionView,
}

impl TriggerRuntime {

    fn definition_view(&self, head: Option<usize>) -> TriggerDefinitionView {
        let mut view = TriggerDefinitionView::default();
        let mut next = head;
        let mut visited = BTreeSet::new();
        while let Some(index) = next {
            if !visited.insert(index) {
                break;
            }
            let typ = &self.definitions.trigger_types[index];
            view.events
                .extend(typ.events.iter().map(|event| TriggerEventView {
                    kind: event.condition.kind,
                    value: event.condition.value,
                }));
            view.actions
                .extend(typ.actions.iter().map(|action| TriggerActionView {
                    kind: action.entry.kind,
                    team_type: match action.reference {
                        Some(DefinitionReference::Team(team)) => {
                            Some(self.definitions.team_types[team].clone())
                        }
                        _ => None,
                    },
                    value: action.value,
                    waypoint: action.entry.waypoint_index,
                    enable_trigger: match action.reference {
                        Some(DefinitionReference::Trigger(trigger)) => {
                            Some(self.definitions.trigger_types[trigger].id.clone())
                        }
                        _ => None,
                    },
                }));
            next = typ.linked;
        }
        view
    }

    pub fn armed_trigger_views(&self, current_frame: i32) -> Vec<ArmedTriggerView> {
        self.check_attached();
        self.trigger_order
            .iter()
            .filter_map(|&index| {
                let live = self.trigger(index)?;
                let typ = &self.definitions.trigger_types[live.type_index];
                let has_timer_event = typ
                    .events
                    .iter()
                    .any(|event| matches!(event.condition.kind, 13 | 51));
                Some(ArmedTriggerView {
                    trigger_id: typ.id.clone(),
                    enabled: live.enabled,
                    completed_event_bits: live.completed,
                    timer_remaining_frames: has_timer_event
                        .then(|| live.timer.remaining(current_frame)),
                    definition: self.definition_view(Some(live.type_index)),
                })
            })
            .collect()
    }

    pub fn trigger_definition_view(&self, trigger_id: &str) -> Option<TriggerDefinitionView> {
        self.check_attached();
        let index = self
            .definitions
            .trigger_types
            .iter()
            .position(|typ| typ.id == trigger_id)?;
        Some(self.definition_view(Some(index)))
    }

    pub fn object_tag_definition_views(&self, object: u64) -> Vec<TriggerDefinitionView> {
        self.check_attached();
        match self.attachments.get(&TagAttachment::Object(object)) {
            Some(&tag) => self
                .tag(tag)
                .map(|live| {
                    vec![self.definition_view(self.definitions.tag_types[live.type_index].trigger)]
                })
                .unwrap_or_default(),
            None => Vec::new(),
        }
    }

    pub(crate) fn cell_tag(&self, cell: NativeCellIdentity) -> Option<usize> {
        self.cell_tags.get(&cell).copied()
    }

    pub(crate) fn object_tag(&self, object: u64) -> Option<usize> {
        self.attachments
            .get(&TagAttachment::Object(object))
            .copied()
    }

    pub fn global_variable_is_set(&self, index: u32) -> bool {
        self.check_attached();
        self.globals_set.contains(&index)
    }

    pub fn local_variable_is_set(&self, index: u32) -> bool {
        self.check_attached();
        self.locals_set.contains(&index)
    }
}

#[path = "trigger_runtime_ares.rs"]
mod ares;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_ares_tests.rs"]
mod ares_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_factory_owner_tests.rs"]
mod factory_owner_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_duplicate_ini_tests.rs"]
mod duplicate_ini_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_zone_entry_tests.rs"]
mod zone_entry_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_native_tests.rs"]
mod native_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_superweapon_state_tests.rs"]
mod superweapon_state_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_superweapon_grant_tests.rs"]
mod superweapon_grant_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_defense_target_tests.rs"]
mod defense_target_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_type_tech_level_tests.rs"]
mod type_tech_level_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_all_to_hunt_tests.rs"]
mod all_to_hunt_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_no_factories_tests.rs"]
mod no_factories_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_damage_event_tests.rs"]
mod damage_event_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_reveal_zone_tests.rs"]
mod reveal_zone_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_ai_activation_tests.rs"]
mod ai_activation_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_crate_tests.rs"]
mod crate_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_build_type_tests.rs"]
mod build_type_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_house_notification_tests.rs"]
mod house_notification_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_house_attacked_tests.rs"]
mod house_attacked_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_group_wakeup_tests.rs"]
mod group_wakeup_tests;
#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_wakeup_tests.rs"]
mod wakeup_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_chrono_reinforcement_tests.rs"]
mod chrono_reinforcement_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_lightning_tests.rs"]
mod lightning_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_building_power_tests.rs"]
mod building_power_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_house_directive_tests.rs"]
mod house_directive_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_home_camera_tests.rs"]
mod home_camera_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_explosion_tests.rs"]
mod explosion_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_movement_event_tests.rs"]
mod movement_event_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_shroud_spy_tests.rs"]
mod shroud_spy_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_periodic_cell_tests.rs"]
mod periodic_cell_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_infantry_psycho_tests.rs"]
mod infantry_psycho_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_ore_tests.rs"]
mod ore_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_particle_tests.rs"]
mod particle_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_map_lighting_tests.rs"]
mod map_lighting_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_tint_tests.rs"]
mod tint_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_ambient_event_tests.rs"]
mod ambient_event_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_nuke_tests.rs"]
mod nuke_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_direct_strike_tests.rs"]
mod direct_strike_tests;

#[cfg(all(test, tests_sim_trigger))]
mod meteor_action_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_talk_tests.rs"]
mod talk_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_cargo_tests.rs"]
mod cargo_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_restore_tests.rs"]
mod restore_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_scenario_pause_tests.rs"]
mod scenario_pause_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_outcome_tests.rs"]
mod outcome_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_digest_ini_tests.rs"]
mod digest_ini_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "world/building_sale_trigger_tests.rs"]
mod building_sale_trigger_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_building_sale_tests.rs"]
mod building_sale_native_tests;

#[cfg(all(test, tests_sim_trigger))]
#[path = "trigger_runtime_skirmish_map_tests.rs"]
mod skirmish_map_tests;
