use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

use serde::{Deserialize, Serialize};

use crate::rules::locomotor_type::MovementZone;
use crate::rules::object_type::ObjectCategory;
use crate::rules::rule_policy::TeamLimitScope;
use crate::rules::ruleset::{CountryIdx, GeneralRules};
use crate::rules::team_ai_ini::TeamAiDefinitionSource;
use crate::sim::intern::InternedId;
use crate::sim::timer::CdTimer;
use crate::util::lookup_hash::LookupMap;
use crate::util::native_x87::{MaskedX87Chop53, MaskedX87Ordering, NativeF64Bits};

mod actions;
mod follow_friendlies;
#[cfg(all(test, tests_sim_t_z))]
mod follow_friendlies_tests;
mod membership;
mod orders;
mod registry_install;
mod reinforcements;
mod super_actions;
mod team_ai;
mod team_array;

pub(crate) use actions::member_team_is_moving_outside_playfield;
pub(crate) use actions::team_assign_mission_target;
pub(crate) use actions::team_fire_once_complete;
pub(crate) use actions::team_leader;
pub(crate) use actions::team_scan_limit;
pub(crate) use membership::leave_team;
#[cfg(test)]
pub(crate) use membership::team_can_add;
pub(crate) use membership::team_has_entered_map;
pub(crate) use membership::team_remove_member;
pub(crate) use membership::team_type_can_recruit;
pub(crate) use reinforcements::create_team;
pub(crate) use team_ai::team_stray;
pub(crate) use team_ai::team_took_damage;
use team_array::TeamArray;

#[cfg(all(test, tests_sim_t_z))]
mod ground_strike_tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamScriptAction {
    pub action_id: i32,
    pub argument: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamScriptDefinition {
    pub id: InternedId,
    pub actions: Vec<TeamScriptAction>,
    pub source: TeamAiDefinitionSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct TeamMemberTypeIdentity {
    pub category: ObjectCategory,
    pub id: InternedId,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamTaskForceEntry {
    pub member_type: TeamMemberTypeIdentity,
    pub count: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamTaskForceDefinition {
    pub id: InternedId,

    pub group: i32,
    pub entries: Vec<TeamTaskForceEntry>,
    pub source: TeamAiDefinitionSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamTypeDefinition {
    pub id: InternedId,
    pub script_id: InternedId,
    pub task_force_id: InternedId,

    pub priority: i32,

    pub is_base_defense: bool,

    #[serde(default)]
    pub suicide: bool,

    #[serde(default)]
    pub aggressive: bool,

    pub combined_movement_zone: MovementZone,

    pub base_zone_relation_enforced: bool,

    pub transport_crossing_required: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamTypeIniMetadata {
    #[serde(default)]
    house: Option<TeamTypeHouse>,

    #[serde(default = "one")]
    veteran_level: i32,

    #[serde(default = "minus_one")]
    waypoint: i32,

    #[serde(default)]
    use_transport_origin: bool,

    #[serde(default = "minus_one")]
    transport_waypoint: i32,
    #[serde(default)]
    full: bool,
    #[serde(default)]
    whiner: bool,

    pub max_teams: i32,

    pub autocreate: bool,
    pub are_team_members_recruitable: bool,

    #[serde(default)]
    reinforce: bool,

    #[serde(default = "minus_one")]
    group: i32,

    #[serde(default)]
    avoid_threats: bool,

    #[serde(default)]
    on_trans_only: bool,

    #[serde(default)]
    recruiter: bool,

    #[serde(default)]
    annoyance: bool,

    #[serde(default)]
    guard_slower: bool,

    #[serde(default)]
    transports_return_on_unload: bool,

    #[serde(default)]
    mind_control_decision: i32,

    #[serde(default)]
    droppod: bool,

    #[serde(default)]
    only_target_house_enemy: bool,

    #[serde(default)]
    loadable: bool,
    pub source: TeamAiDefinitionSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum TeamTypeHouse {
    Country(CountryIdx),
    PlayerAt(u8),
}

const fn one() -> i32 {
    1
}

const fn minus_one() -> i32 {
    -1
}

impl Default for TeamTypeIniMetadata {
    fn default() -> Self {
        Self {
            house: None,
            veteran_level: 1,
            waypoint: -1,
            use_transport_origin: false,
            transport_waypoint: -1,
            full: false,
            whiner: false,
            max_teams: -1,
            autocreate: false,
            are_team_members_recruitable: true,
            reinforce: false,
            group: -1,
            avoid_threats: false,
            on_trans_only: false,
            recruiter: false,
            annoyance: false,
            guard_slower: false,
            transports_return_on_unload: false,
            mind_control_decision: 0,
            droppod: false,
            only_target_house_enemy: false,
            loadable: false,
            source: TeamAiDefinitionSource::FixedAimd,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TeamAiTriggerOwner {
    All,
    Country(CountryIdx),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamAiTriggerDefinition {
    pub id: InternedId,
    pub tokens: [String; 18],
    pub display_name: String,

    pub enabled: bool,

    pub primary_team_type: Option<InternedId>,

    pub owner: Option<TeamAiTriggerOwner>,

    pub threshold: i32,

    pub condition: i32,

    pub object_type: Option<TeamMemberTypeIdentity>,

    pub comparison_mask: [u8; 32],

    pub weights: [NativeF64Bits; 3],

    pub multiplayer: bool,

    pub side: i32,
    pub storage_flag_d1: bool,

    pub secondary_team_type: Option<InternedId>,

    pub difficulty_enabled: [bool; 3],
    pub source: TeamAiDefinitionSource,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct AiTriggerTrackRecord {
    weight: NativeF64Bits,
    successes: i32,
    attempts: i32,
}

impl AiTriggerTrackRecord {
    const fn new(weight: NativeF64Bits) -> Self {
        Self {
            weight,
            successes: 0,
            attempts: 0,
        }
    }

    pub(crate) const fn weight(&self) -> NativeF64Bits {
        self.weight
    }

    fn record(
        &mut self,
        succeeded: bool,
        bounds: [NativeF64Bits; 2],
        rules: &AiTriggerFeedbackRules,
    ) {
        type X = MaskedX87Chop53;
        let zero = X::load_i32(0);
        let mut adjustment = zero;
        if self.attempts > 0 {
            let attempts = X::load_i32(self.attempts);
            let ratio = X::div(X::load_i32(self.successes), attempts);
            let mut record = X::sub(ratio, X::load_f64(NativeF64Bits::HALF));
            if !succeeded {
                record = X::mul(record, X::load_f64(rules.track_record_coefficient));
            }
            let product = X::mul(attempts, record);

            let keep = match X::compare(product, zero) {
                MaskedX87Ordering::Equal => true,
                MaskedX87Ordering::Greater => succeeded,
                MaskedX87Ordering::Less | MaskedX87Ordering::Unordered => !succeeded,
            };
            if keep {
                adjustment = product;
            }
        }
        let delta = if succeeded {
            rules.success_weight_delta
        } else {
            rules.failure_weight_delta
        };
        let weight = X::add(
            X::add(X::load_f64(delta), X::load_f64(self.weight)),
            adjustment,
        );
        self.weight = X::store_f64_masked_chop(weight);
        let [minimum, maximum] = bounds;
        if matches!(
            X::compare(weight, X::load_f64(minimum)),
            MaskedX87Ordering::Less | MaskedX87Ordering::Unordered
        ) {
            self.weight = minimum;
        }
        if X::compare(X::load_f64(self.weight), X::load_f64(maximum)) == MaskedX87Ordering::Greater
        {
            self.weight = maximum;
        }
        if succeeded {
            self.successes = self.successes.wrapping_add(1);
        }
        self.attempts = self.attempts.wrapping_add(1);
    }
}

#[derive(Debug, Clone, Copy)]
struct AiTriggerFeedbackRules {
    success_weight_delta: NativeF64Bits,

    failure_weight_delta: NativeF64Bits,

    track_record_coefficient: NativeF64Bits,
}

impl AiTriggerFeedbackRules {
    fn new(general: &GeneralRules) -> Self {
        Self {
            success_weight_delta: general.ai_trigger_success_weight_delta,
            failure_weight_delta: general.ai_trigger_failure_weight_delta,
            track_record_coefficient: general.ai_trigger_track_record_coefficient,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TeamAiInstallDiagnostic {
    UnknownTaskForceMember {
        task_force_id: String,
        member_type: String,
        source: TeamAiDefinitionSource,
    },
    MissingTeamTypeScript {
        team_type_id: String,
        script_id: String,
        source: TeamAiDefinitionSource,
    },
    MissingTeamTypeTaskForce {
        team_type_id: String,
        task_force_id: String,
        source: TeamAiDefinitionSource,
    },
    MissingAiTriggerTeamType {
        trigger_id: String,
        team_type_id: String,
        source: TeamAiDefinitionSource,
    },
    UnknownAiTriggerOwner {
        trigger_id: String,
        owner: String,
        source: TeamAiDefinitionSource,
    },
    UnknownAiTriggerObject {
        trigger_id: String,
        object_type: String,
        source: TeamAiDefinitionSource,
    },
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamScriptMember {
    pub entity_id: u64,
    pub member_type: TeamMemberTypeIdentity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TeamScriptRefusal {
    UnsupportedAction { action_id: i32 },

    InvalidArgument { action_id: i32, argument: i32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TeamMember {
    id: u64,

    initiated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TeamTarget {
    Cell { x: i16, y: i16 },
    Object(u64),
}

impl TeamTarget {
    pub(crate) const fn target_kind(self) -> crate::sim::combat::TargetKind {
        match self {
            Self::Cell { x, y } => crate::sim::combat::TargetKind::Cell(x as u16, y as u16),
            Self::Object(id) => crate::sim::combat::TargetKind::Entity(id),
        }
    }
}

impl From<crate::sim::combat::TargetKind> for TeamTarget {
    fn from(target: crate::sim::combat::TargetKind) -> Self {
        match target {
            crate::sim::combat::TargetKind::Cell(x, y) => Self::Cell {
                x: x as i16,
                y: y as i16,
            },
            crate::sim::combat::TargetKind::Entity(id) => Self::Object(id),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamScriptState {
    id: u64,
    owner: InternedId,

    #[serde(default)]
    scout_house: Option<InternedId>,
    team_type_id: Option<InternedId>,
    task_force_id: Option<InternedId>,
    script_id: InternedId,

    cursor: i32,

    advance_pending: bool,

    has_been_full: bool,

    altered: bool,

    just_altered: bool,

    suspended: bool,
    suspend_timer: CdTimer,

    members: Vec<TeamMember>,

    slot_counts: [i32; TASK_FORCE_SLOTS],

    succeeded: bool,
    refusal: Option<TeamScriptRefusal>,

    created_frame: i32,

    formed: bool,

    #[serde(default)]
    forced_active: bool,

    full_strength: bool,

    under_strength: bool,

    reforming: bool,

    leaving_map: bool,

    zone: Option<TeamTarget>,

    closest_member: Option<u64>,

    mission_target: Option<TeamTarget>,

    focus: Option<TeamTarget>,

    guard_timer: CdTimer,

    #[serde(default)]
    retarget: bool,
}

impl TeamScriptState {
    pub fn id(&self) -> u64 {
        self.id
    }

    fn dissolves(&self, current_frame: i32, unfilled_team_timeout: Option<i32>) -> bool {
        self.members.is_empty()
            && (self.has_been_full
                || unfilled_team_timeout.is_some_and(|timeout| {
                    current_frame.wrapping_sub(self.created_frame) > timeout
                }))
    }

    pub fn owner(&self) -> InternedId {
        self.owner
    }

    pub fn team_type_id(&self) -> Option<InternedId> {
        self.team_type_id
    }

    #[cfg(feature = "telemetry")]
    pub(crate) fn task_force_id(&self) -> Option<InternedId> {
        self.task_force_id
    }

    #[cfg(feature = "telemetry")]
    pub(crate) fn under_strength(&self) -> bool {
        self.under_strength
    }

    #[cfg(feature = "telemetry")]
    pub(crate) fn is_suspended(&self) -> bool {
        self.suspended
    }

    pub fn script_id(&self) -> InternedId {
        self.script_id
    }

    pub fn cursor(&self) -> i32 {
        self.cursor
    }

    #[cfg(test)]
    pub fn advance_pending(&self) -> bool {
        self.advance_pending
    }

    pub fn members(&self) -> impl Iterator<Item = u64> + '_ {
        self.members.iter().map(|member| member.id)
    }

    pub(super) fn next_member_after(&self, current: u64) -> Option<u64> {
        self.members
            .windows(2)
            .find(|pair| pair[0].id == current)
            .map(|pair| pair[1].id)
    }

    #[cfg(test)]
    pub fn member_count(&self) -> usize {
        self.members.len()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn taskforce_counts_for_test(&self) -> [i32; 6] {
        self.slot_counts
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn response_suspension_state(&self) -> (bool, bool, bool, i32, i32) {
        (
            self.altered,
            self.just_altered,
            self.suspended,
            self.suspend_timer.start_frame(),
            self.suspend_timer.duration(),
        )
    }

    #[cfg(test)]
    pub fn succeeded(&self) -> bool {
        self.succeeded
    }

    #[cfg(test)]
    pub fn refusal(&self) -> Option<TeamScriptRefusal> {
        self.refusal
    }

    #[cfg(any(test, feature = "telemetry"))]
    pub fn formed(&self) -> bool {
        self.formed
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn mission_target_for_test(&self) -> Option<TeamTarget> {
        self.mission_target
    }

    pub(crate) const fn created_frame(&self) -> i32 {
        self.created_frame
    }

    pub(crate) const fn wants_members(&self, reinforce: bool) -> bool {
        (reinforce && !self.full_strength) || (!self.forced_active && !self.has_been_full)
    }

    pub(crate) const fn is_forming(&self) -> bool {
        !self.formed || self.reforming
    }
}

#[derive(Debug, Clone, Default)]
struct MemberTeams {
    teams: LookupMap<u64, u64>,

    listed: Vec<u64>,
}

impl MemberTeams {
    const LISTED_IDS: u64 = 1 << 24;

    fn get(&self, id: &u64) -> Option<&u64> {
        if *id < Self::LISTED_IDS
            && self
                .listed
                .get((*id / 64) as usize)
                .is_none_or(|word| word & (1 << (*id % 64)) == 0)
        {
            debug_assert!(
                !crate::sim::touch_log::live_read_check_enabled() || !self.teams.contains_key(id),
                "member {id} is in a team its bit does not list"
            );
            return None;
        }
        self.teams.get(id)
    }

    #[cfg(test)]
    fn contains_key(&self, id: &u64) -> bool {
        self.get(id).is_some()
    }

    fn insert(&mut self, id: u64, team: u64) -> Option<u64> {
        self.list(id);
        self.teams.insert(id, team)
    }

    fn remove(&mut self, id: &u64) -> Option<u64> {
        self.teams.remove(id)
    }

    fn list(&mut self, id: u64) {
        if id < Self::LISTED_IDS {
            let word = (id / 64) as usize;
            if self.listed.len() <= word {
                self.listed.resize(word + 1, 0);
            }
            self.listed[word] |= 1 << (id % 64);
        }
    }
}

impl Serialize for MemberTeams {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.teams
            .iter()
            .collect::<BTreeMap<_, _>>()
            .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for MemberTeams {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let teams = LookupMap::<u64, u64>::deserialize(deserializer)?;
        let mut members = Self {
            teams,
            listed: Vec::new(),
        };
        let ids: Vec<u64> = members.teams.keys().copied().collect();
        for id in ids {
            members.list(id);
        }
        Ok(members)
    }
}

pub(crate) const TASK_FORCE_SLOTS: usize = 6;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TeamScriptVm {
    scripts: BTreeMap<InternedId, TeamScriptDefinition>,
    #[serde(default)]
    script_order: Vec<InternedId>,
    task_forces: BTreeMap<InternedId, TeamTaskForceDefinition>,
    #[serde(default)]
    task_force_order: Vec<InternedId>,
    team_types: BTreeMap<InternedId, TeamTypeDefinition>,
    #[serde(default)]
    team_type_ini: BTreeMap<InternedId, TeamTypeIniMetadata>,
    #[serde(default)]
    ai_triggers: BTreeMap<InternedId, TeamAiTriggerDefinition>,
    #[serde(default)]
    ai_trigger_order: Vec<InternedId>,

    teams: TeamArray,
    next_team_id: u64,

    #[serde(default)]
    ai_trigger_records: BTreeMap<InternedId, AiTriggerTrackRecord>,

    #[serde(default)]
    member_team: MemberTeams,

    #[serde(default)]
    rejoin_team: BTreeMap<u64, u64>,

    #[serde(skip)]
    member_ids: Vec<u64>,
}

impl TeamScriptVm {
    pub(crate) fn copy_members(&mut self, team_id: u64) -> Vec<u64> {
        let mut ids = std::mem::take(&mut self.member_ids);
        if let Some(team) = self.teams.get(&team_id) {
            ids.extend(team.members());
        }
        ids
    }

    pub(crate) fn restore_member_ids(&mut self, mut ids: Vec<u64>) {
        ids.clear();
        self.member_ids = ids;
    }

    pub fn register_script(&mut self, definition: TeamScriptDefinition) {
        use std::collections::btree_map::Entry;
        match self.scripts.entry(definition.id) {
            Entry::Vacant(slot) => {
                self.script_order.push(definition.id);
                slot.insert(definition);
            }
            Entry::Occupied(mut slot) => {
                slot.insert(definition);
            }
        }
    }

    pub fn register_task_force(&mut self, definition: TeamTaskForceDefinition) {
        use std::collections::btree_map::Entry;
        match self.task_forces.entry(definition.id) {
            Entry::Vacant(slot) => {
                self.task_force_order.push(definition.id);
                slot.insert(definition);
            }
            Entry::Occupied(mut slot) => {
                slot.insert(definition);
            }
        }
    }

    pub fn register_team_type(&mut self, definition: TeamTypeDefinition) {
        self.team_type_ini.entry(definition.id).or_default();
        self.team_types.insert(definition.id, definition);
    }

    pub fn register_ai_trigger(&mut self, definition: TeamAiTriggerDefinition) {
        use std::collections::btree_map::Entry;
        self.ai_trigger_records
            .entry(definition.id)
            .and_modify(|record| record.weight = definition.weights[0])
            .or_insert_with(|| AiTriggerTrackRecord::new(definition.weights[0]));
        match self.ai_triggers.entry(definition.id) {
            Entry::Vacant(slot) => {
                self.ai_trigger_order.push(definition.id);
                slot.insert(definition);
            }
            Entry::Occupied(mut slot) => {
                slot.insert(definition);
            }
        }
    }

    pub(crate) fn construct_team(
        &mut self,
        team_type_id: InternedId,
        owner: InternedId,
        limit_scope: TeamLimitScope,
        current_frame: i32,
        placement_scope_active: bool,
        initial_zone: Option<TeamTarget>,
    ) -> Option<u64> {
        if !placement_scope_active && self.at_max_teams(team_type_id, owner, limit_scope) {
            return None;
        }
        self.construct_team_instance(team_type_id, owner, current_frame, initial_zone)
    }

    fn construct_team_instance(
        &mut self,
        team_type_id: InternedId,
        owner: InternedId,
        current_frame: i32,
        initial_zone: Option<TeamTarget>,
    ) -> Option<u64> {
        let team_type = *self.team_types.get(&team_type_id)?;
        let id = self.next_team_id;
        self.next_team_id = self.next_team_id.wrapping_add(1);
        let mut team = TeamScriptState::new(
            id,
            owner,
            Some(team_type_id),
            Some(team_type.task_force_id),
            team_type.script_id,
            current_frame,
        );
        team.zone = initial_zone;
        self.teams.insert(id, team);
        Some(id)
    }

    fn record_trigger_outcome(&mut self, team_id: u64, rules: &AiTriggerFeedbackRules) {
        let Some(team) = self.teams.get(&team_id) else {
            return;
        };
        let (Some(team_type_id), succeeded) = (team.team_type_id, team.succeeded) else {
            return;
        };
        for trigger_id in &self.ai_trigger_order {
            let Some(trigger) = self.ai_triggers.get(trigger_id) else {
                continue;
            };
            if trigger.primary_team_type != Some(team_type_id) {
                continue;
            }
            let bounds = [trigger.weights[1], trigger.weights[2]];
            if let Some(record) = self.ai_trigger_records.get_mut(trigger_id) {
                record.record(succeeded, bounds, rules);
            }
        }
    }

    pub fn teams_in_order(&self) -> impl Iterator<Item = &TeamScriptState> {
        self.teams.values()
    }

    pub(crate) fn first_team_of_type(&self, id: InternedId) -> Option<&TeamScriptState> {
        self.teams_in_order()
            .find(|team| team.team_type_id() == Some(id))
    }

    pub(crate) fn team_type_definition(&self, id: InternedId) -> Option<&TeamTypeDefinition> {
        self.team_types.get(&id)
    }

    pub(crate) fn at_max_teams(
        &self,
        team_type_id: InternedId,
        owner: InternedId,
        limit_scope: TeamLimitScope,
    ) -> bool {
        let max_teams = self
            .team_type_ini
            .get(&team_type_id)
            .map_or(-1, |metadata| metadata.max_teams);
        let every_house = limit_scope == TeamLimitScope::AllHouses;
        max_teams >= 0
            && self
                .teams
                .values()
                .filter(|team| {
                    team.team_type_id == Some(team_type_id) && (every_house || team.owner == owner)
                })
                .count() as i32
                >= max_teams
    }

    pub(crate) fn mind_control_decision(&self, team_id: u64) -> Option<i32> {
        let team_type_id = self.teams.get(&team_id)?.team_type_id?;
        Some(self.team_type_ini.get(&team_type_id)?.mind_control_decision)
    }

    pub(crate) fn reinforce(&self, team_type_id: InternedId) -> bool {
        self.team_type_ini
            .get(&team_type_id)
            .is_some_and(|metadata| metadata.reinforce)
    }

    pub(crate) fn mark_autocreate(&mut self, team_type_id: InternedId) {
        if let Some(metadata) = self.team_type_ini.get_mut(&team_type_id) {
            metadata.autocreate = true;
        }
    }

    pub(crate) fn needed_types(
        &self,
        team: &TeamScriptState,
        mut member_type: impl FnMut(u64) -> Option<TeamMemberTypeIdentity>,
    ) -> Vec<TeamMemberTypeIdentity> {
        let Some(task_force) = team
            .task_force_id
            .and_then(|task_force_id| self.task_forces.get(&task_force_id))
        else {
            return Vec::new();
        };
        let mut remaining: Vec<(TeamMemberTypeIdentity, i32)> = task_force
            .entries
            .iter()
            .map(|entry| (entry.member_type, entry.count))
            .collect();
        for member in &team.members {
            let Some(found) = member_type(member.id) else {
                continue;
            };
            if let Some(slot) = remaining
                .iter_mut()
                .find(|slot| slot.0 == found && slot.1 > 0)
            {
                slot.1 -= 1;
            }
        }
        let slots = remaining.iter().fold(0usize, |total, &(_, count)| {
            total.saturating_add(usize::try_from(count).unwrap_or(0))
        });
        let mut needed = Vec::with_capacity(slots);
        for (member_type, count) in remaining {
            needed.extend(std::iter::repeat_n(
                member_type,
                usize::try_from(count).unwrap_or(0),
            ));
        }
        needed
    }

    pub(crate) fn task_force_entries_of(&self, id: InternedId) -> &[TeamTaskForceEntry] {
        self.task_forces
            .get(&id)
            .map_or(&[], |task_force| &task_force.entries)
    }

    pub(crate) fn task_force_entry(
        &self,
        id: InternedId,
        index: usize,
    ) -> Option<TeamTaskForceEntry> {
        self.task_force_entries_of(id).get(index).copied()
    }

    pub fn task_force_of(&self, team_type_id: InternedId) -> Option<&TeamTaskForceDefinition> {
        let team_type = self.team_types.get(&team_type_id)?;
        self.task_forces.get(&team_type.task_force_id)
    }

    pub(crate) fn ai_triggers_in_order(
        &self,
    ) -> impl Iterator<Item = (&TeamAiTriggerDefinition, AiTriggerTrackRecord)> {
        self.ai_trigger_order.iter().filter_map(|id| {
            let definition = self.ai_triggers.get(id)?;
            let record = self
                .ai_trigger_records
                .get(id)
                .copied()
                .unwrap_or_else(|| AiTriggerTrackRecord::new(definition.weights[0]));
            Some((definition, record))
        })
    }

    pub fn team(&self, id: u64) -> Option<&TeamScriptState> {
        self.teams.get(&id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn seek_line_for_test(&mut self, id: u64, line: i32) {
        if let Some(team) = self.teams.get_mut(&id) {
            team.cursor = line.wrapping_sub(1);
            team.advance_pending = true;
        }
    }

    pub(crate) fn team_of(&self, entity_id: u64) -> Option<u64> {
        self.member_team.get(&entity_id).copied()
    }

    pub(crate) fn team_for_member(&self, entity_id: u64) -> Option<(u64, bool)> {
        let team_id = self.team_of(entity_id)?;
        let is_base_defense = self
            .teams
            .get(&team_id)
            .and_then(|team| team.team_type_id)
            .and_then(|id| self.team_types.get(&id))
            .is_some_and(|definition| definition.is_base_defense);
        Some((team_id, is_base_defense))
    }

    fn team_step_waypoint(&self, team_id: u64) -> Option<i32> {
        let team = self.teams.get(&team_id)?;
        if !team.formed {
            return None;
        }
        script_action_at(self.scripts.get(&team.script_id), team.cursor)
            .filter(|action| action.action_id == 3)
            .map(|action| action.argument)
    }

    pub(crate) fn remember_team_to_rejoin(&mut self, entity_id: u64) {
        if let Some(&team_id) = self.member_team.get(&entity_id) {
            self.rejoin_team.insert(entity_id, team_id);
        }
    }

    pub(crate) fn team_to_rejoin(&self, entity_id: u64) -> Option<u64> {
        self.rejoin_team.get(&entity_id).copied()
    }

    fn forget_team_to_rejoin(&mut self, team_id: u64) {
        self.rejoin_team.retain(|_, team| *team != team_id);
    }

    pub(crate) fn mark_member_team_leaving_map(&mut self, entity_id: u64) {
        let Some(team_id) = self.member_team.get(&entity_id) else {
            return;
        };
        if self
            .teams
            .get(team_id)
            .is_some_and(|team| !team.leaving_map)
            && let Some(team) = self.teams.get_mut(team_id)
        {
            team.leaving_map = true;
        }
    }

    pub(crate) fn member_team_leaving_map(&self, entity_id: u64) -> Option<bool> {
        let team_id = self.member_team.get(&entity_id)?;
        Some(self.teams.get(team_id)?.leaving_map)
    }

    pub(crate) fn has_empty_leaving_team(&self, team_type: Option<InternedId>) -> bool {
        self.teams_in_order().any(|team| {
            team.team_type_id == team_type && team.members.is_empty() && team.leaving_map
        })
    }

    pub(crate) fn object_deleted(&mut self, entity_id: u64) {
        self.rejoin_team.remove(&entity_id);
    }

    pub(crate) fn member_team_type(&self, entity_id: u64) -> Option<&TeamTypeDefinition> {
        let team_id = *self.member_team.get(&entity_id)?;
        self.team_types
            .get(&self.teams.get(&team_id)?.team_type_id?)
    }

    pub(crate) fn member_avoids_threats(&self, entity_id: u64) -> bool {
        self.member_team
            .get(&entity_id)
            .and_then(|id| self.teams.get(id))
            .and_then(|team| team.team_type_id)
            .and_then(|id| self.team_type_ini.get(&id))
            .is_some_and(|metadata| metadata.avoid_threats)
    }

    pub(crate) fn member_team_loadable(&self, entity_id: u64) -> Option<bool> {
        self.member_team
            .get(&entity_id)
            .and_then(|id| self.teams.get(id))
            .and_then(|team| team.team_type_id)
            .and_then(|id| self.team_type_ini.get(&id))
            .map(|metadata| metadata.loadable)
    }

    fn transports_return_on_unload(&self, team: &TeamScriptState) -> bool {
        team.team_type_id
            .and_then(|id| self.team_type_ini.get(&id))
            .is_some_and(|metadata| metadata.transports_return_on_unload)
    }

    pub(crate) fn validate_restored_task_forces(&self) -> Result<(), &'static str> {
        if self
            .task_forces
            .values()
            .any(|task_force| task_force.entries.len() > TASK_FORCE_SLOTS)
        {
            return Err("a TaskForce has more entries than a team has slots");
        }
        Ok(())
    }

    fn task_force_entries(&self, team: &TeamScriptState) -> &[TeamTaskForceEntry] {
        team.task_force_id
            .and_then(|id| self.task_forces.get(&id))
            .map_or(&[], |task_force| task_force.entries.as_slice())
    }

    fn priority(&self, team: &TeamScriptState) -> i32 {
        team.team_type_id
            .and_then(|id| self.team_types.get(&id))
            .map_or(0, |definition| definition.priority)
    }

    fn team_group(&self, team: &TeamScriptState) -> i32 {
        let group = team
            .team_type_id
            .and_then(|id| self.team_type_ini.get(&id))
            .map_or(-1, |metadata| metadata.group);
        if group != -1 {
            return group;
        }
        team.task_force_id
            .and_then(|id| self.task_forces.get(&id))
            .map_or(-1, |task_force| task_force.group)
    }

    fn link_member(&mut self, team_id: u64, member: TeamMember) {
        let Some(team) = self.teams.get_mut(&team_id) else {
            return;
        };
        team.members.insert(0, member);
        self.member_team.insert(member.id, team_id);
    }

    pub(crate) fn finish_member_removal(&mut self, team_id: u64, other_initiated: bool) {
        if let Some(team) = self.teams.get_mut(&team_id) {
            if !other_initiated && let Some(head) = team.members.first_mut() {
                head.initiated = true;
                team.zone = None;
            }
            team.just_altered = true;
            team.altered = true;
        }
    }

    fn unlink_member(&mut self, team_id: u64, entity_id: u64) -> Option<TeamMember> {
        let team = self.teams.get_mut(&team_id)?;
        let position = team
            .members
            .iter()
            .position(|member| member.id == entity_id)?;
        let member = team.members.remove(position);
        if self.member_team.get(&entity_id) == Some(&team_id) {
            self.member_team.remove(&entity_id);
        }
        Some(member)
    }

    pub(crate) fn detach_target(
        &mut self,
        target: TeamTarget,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    ) {
        let matches = |held: TeamTarget| {
            crate::sim::components::NavTargetRef::from(held.target_kind())
                .same_pointer(target.target_kind().into(), terrain)
        };
        for team in self.teams.values_mut().rev() {
            if team.mission_target.is_some_and(matches) {
                team.mission_target = None;
            }
            if team.focus.is_some_and(matches) {
                team.focus = None;
            }
        }
    }

    pub(crate) fn pointer_expired(&mut self, expired: u64, all: bool) -> bool {
        let mut named = false;
        for team_id in self.teams.naming(expired, all) {
            let Some(team) = self.teams.get_mut(&team_id) else {
                continue;
            };
            let (team_named, left_list) = team.forget(expired, all);
            let id = team.id;
            named |= team_named;
            if left_list && self.member_team.get(&expired) == Some(&id) {
                self.member_team.remove(&expired);
            }
        }
        named
    }

    pub fn team_type_waypoint(&self, team_type: InternedId) -> i32 {
        self.team_type_ini
            .get(&team_type)
            .map_or(-1, |metadata| metadata.waypoint)
    }
}

impl TeamScriptState {
    fn new(
        id: u64,
        owner: InternedId,
        team_type_id: Option<InternedId>,
        task_force_id: Option<InternedId>,
        script_id: InternedId,
        current_frame: i32,
    ) -> Self {
        Self {
            id,
            owner,
            scout_house: None,
            team_type_id,
            task_force_id,
            script_id,
            cursor: -1,
            advance_pending: true,
            has_been_full: false,
            altered: true,
            just_altered: false,
            suspended: false,
            suspend_timer: CdTimer::started(current_frame, 0),
            members: Vec::new(),
            slot_counts: [0; 6],
            succeeded: false,
            refusal: None,
            created_frame: current_frame,
            formed: false,
            forced_active: false,
            full_strength: false,
            under_strength: true,
            reforming: false,
            leaving_map: false,
            zone: None,
            closest_member: None,
            mission_target: None,
            focus: None,
            guard_timer: CdTimer::started(current_frame, 0),
            retarget: false,
        }
    }

    fn forget(&mut self, expired: u64, all: bool) -> (bool, bool) {
        let object = Some(TeamTarget::Object(expired));
        let left_list = all
            && self
                .members
                .first()
                .is_some_and(|member| member.id == expired);
        let mut named = left_list;
        if left_list {
            self.members.remove(0);
        }
        if self.focus == object {
            named = true;
            self.focus = None;
        }
        if self.mission_target == object {
            named = true;
            self.mission_target = None;
        }
        if self.zone == object {
            named = true;
            self.zone = None;
        }
        if self.closest_member == Some(expired) {
            named = true;
            self.closest_member = None;
        }
        (named, left_list)
    }

    fn member_initiated(&self, position: usize, id: u64) -> bool {
        let met = self.members.get(position).filter(|record| record.id == id);
        debug_assert!(
            !crate::sim::touch_log::live_read_check_enabled()
                || met.is_none()
                || self.members.iter().position(|record| record.id == id) == Some(position),
            "member {id} is listed before position {position} too"
        );
        met.or_else(|| self.members.iter().find(|record| record.id == id))
            .is_some_and(|record| record.initiated)
    }

    fn recruitment_state_moved(&self, current_frame: i32) -> bool {
        !self.members.is_empty()
            || self.slot_counts != [0; 6]
            || self.full_strength
            || !self.under_strength
            || self.reforming
            || self.leaving_map
            || self.zone.is_some()
            || self.closest_member.is_some()
            || self.mission_target.is_some()
            || self.focus.is_some()
            || self.guard_timer.remaining(current_frame) != 0
    }
}

impl TeamScriptVm {
    pub(crate) fn retains_dummy_cell(
        &self,
        terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
    ) -> bool {
        self.teams.values().any(|team| {
            [team.zone, team.mission_target, team.focus]
                .into_iter()
                .flatten()
                .any(|target| {
                    target.target_kind().cell_identity(terrain)
                        == Some(crate::map::cell_index::NativeCellIdentity::Dummy)
                })
        })
    }

    pub(crate) fn hash_state(&self, current_frame: i32, hasher: &mut impl Hasher) {
        self.teams.len().hash(hasher);
        for (id, team) in self.teams.iter() {
            id.hash(hasher);
            team.team_type_id.hash(hasher);

            if let Some(metadata) = team.team_type_id.and_then(|id| self.team_type_ini.get(&id)) {
                if metadata.avoid_threats {
                    b"team-avoid-threats-v1".hash(hasher);
                }
                if metadata.on_trans_only {
                    b"team-on-trans-only-v1".hash(hasher);
                }
                if metadata.use_transport_origin || metadata.transport_waypoint != -1 {
                    b"team-transport-origin-v1".hash(hasher);
                    metadata.use_transport_origin.hash(hasher);
                    metadata.transport_waypoint.hash(hasher);
                }
            }
            team.task_force_id.hash(hasher);
            team.script_id.hash(hasher);
            team.owner.hash(hasher);
            if let Some(house) = team.scout_house {
                b"team-scout-house-v1".hash(hasher);
                house.hash(hasher);
            }
            team.cursor.hash(hasher);
            team.advance_pending.hash(hasher);

            0u32.hash(hasher);

            team.suspend_timer.remaining(current_frame).hash(hasher);
            team.has_been_full.hash(hasher);
            team.altered.hash(hasher);
            team.just_altered.hash(hasher);
            team.suspended.hash(hasher);
            hash_member_ids(team.members.len(), team.members(), hasher);

            None::<u64>.hash(hasher);
            Vec::<(TeamMemberTypeIdentity, u32)>::new().hash(hasher);
            team.created_frame.hash(hasher);
            team.formed.hash(hasher);
            if team.forced_active {
                b"team-forced-active-v1".hash(hasher);
            }
            if team.recruitment_state_moved(current_frame) {
                b"team-recruitment-v1".hash(hasher);
                team.members.hash(hasher);
                team.slot_counts.hash(hasher);
                team.full_strength.hash(hasher);
                team.under_strength.hash(hasher);
                team.reforming.hash(hasher);
                team.leaving_map.hash(hasher);
                team.zone.hash(hasher);
                team.closest_member.hash(hasher);
                team.mission_target.hash(hasher);
                team.focus.hash(hasher);
                team.guard_timer.remaining(current_frame).hash(hasher);
            }
        }
        if self.teams.values().any(|team| team.retarget) {
            b"team-retarget-v1".hash(hasher);
            for (id, team) in self.teams.iter() {
                if team.retarget {
                    id.hash(hasher);
                }
            }
        }
        if !self.rejoin_team.is_empty() {
            b"team-rejoin-v1".hash(hasher);
            self.rejoin_team.hash(hasher);
        }
        let changed: Vec<_> = self
            .ai_trigger_order
            .iter()
            .filter_map(|id| {
                let record = self.ai_trigger_records.get(id)?;
                let initial = self.ai_triggers.get(id)?.weights[0];
                (*record != AiTriggerTrackRecord::new(initial)).then_some((id, record))
            })
            .collect();
        if !changed.is_empty() {
            b"ai-trigger-records-v1".hash(hasher);
            changed.hash(hasher);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn create_team(
        &mut self,
        owner: InternedId,
        script_id: InternedId,
        members: Vec<u64>,
        current_frame: i32,
    ) -> u64 {
        let id = self.next_team_id;
        self.next_team_id = self.next_team_id.wrapping_add(1);
        let mut team = TeamScriptState::new(id, owner, None, None, script_id, current_frame);
        team.cursor = 0;
        team.advance_pending = false;
        team.altered = false;
        team.formed = true;
        team.has_been_full = true;
        team.full_strength = true;
        team.under_strength = false;
        for &member in &members {
            self.member_team.insert(member, id);
        }
        team.members = members
            .into_iter()
            .map(|id| TeamMember {
                id,
                initiated: true,
            })
            .collect();
        self.teams.insert(id, team);
        id
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn create_team_from_type(
        &mut self,
        owner: InternedId,
        team_type_id: InternedId,
        candidates: &[TeamScriptMember],
        current_frame: i32,
    ) -> u64 {
        let team_type = *self
            .team_types
            .get(&team_type_id)
            .expect("the seam's TeamType is registered");
        let task_force = self
            .task_forces
            .get(&team_type.task_force_id)
            .expect("the seam's TaskForce is registered");
        let mut used = vec![false; candidates.len()];
        let mut members = Vec::new();
        let mut slot_counts = [0; 6];
        for (slot, entry) in task_force.entries.iter().enumerate() {
            for _ in 0..entry.count.max(0) {
                let Some((index, candidate)) =
                    candidates.iter().enumerate().find(|(index, candidate)| {
                        !used[*index] && candidate.member_type == entry.member_type
                    })
                else {
                    break;
                };
                used[index] = true;
                members.push(TeamMember {
                    id: candidate.entity_id,
                    initiated: true,
                });
                slot_counts[slot] += 1;
            }
        }
        let full = members.len() as i32
            == task_force
                .entries
                .iter()
                .fold(0i32, |total, entry| total.wrapping_add(entry.count));
        let id = self.next_team_id;
        self.next_team_id = self.next_team_id.wrapping_add(1);
        let mut team = TeamScriptState::new(
            id,
            owner,
            Some(team_type_id),
            Some(team_type.task_force_id),
            team_type.script_id,
            current_frame,
        );
        team.cursor = 0;
        team.advance_pending = false;
        team.altered = false;
        team.formed = true;
        team.full_strength = full;
        team.has_been_full = full;
        team.under_strength = false;
        team.slot_counts = slot_counts;
        for member in &members {
            self.member_team.insert(member.id, id);
        }
        team.members = members;
        self.teams.insert(id, team);
        id
    }
}

pub(crate) fn member_type_identity(
    entity: &crate::sim::game_entity::GameEntity,
) -> TeamMemberTypeIdentity {
    use crate::map::entities::EntityCategory;
    let category = match entity.category() {
        EntityCategory::Infantry => ObjectCategory::Infantry,
        EntityCategory::Unit => ObjectCategory::Vehicle,
        EntityCategory::Aircraft => ObjectCategory::Aircraft,
        EntityCategory::Structure => ObjectCategory::Building,
    };
    TeamMemberTypeIdentity {
        category,
        id: entity.type_ref(),
    }
}

fn script_action_at(
    script: Option<&TeamScriptDefinition>,
    cursor: i32,
) -> Option<TeamScriptAction> {
    let index = usize::try_from(cursor).ok()?;
    script?.actions.get(index).copied()
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn join_team_for_test(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &mut crate::sim::intern::StringInterner,
    team_script_vm: &mut crate::sim::team_script_vm::TeamScriptVm,
    members: &[u64],
    suicide: bool,
    aggressive: bool,
) -> u64 {
    let first = entities.get(members[0]).unwrap();
    let owner = first.owner();
    let member_type = member_type_identity(first);
    let script_id = interner.intern("TEST_SCRIPT");
    let task_force_id = interner.intern("TEST_TASK_FORCE");
    let team_type_id = interner.intern("TEST_TEAM");
    let teams = &mut *team_script_vm;
    teams.register_script(TeamScriptDefinition {
        id: script_id,
        source: TeamAiDefinitionSource::FixedAimd,
        actions: Vec::new(),
    });
    teams.register_task_force(TeamTaskForceDefinition {
        id: task_force_id,
        source: TeamAiDefinitionSource::FixedAimd,
        group: -1,
        entries: vec![TeamTaskForceEntry {
            member_type,
            count: i32::try_from(members.len()).unwrap(),
        }],
    });
    teams.register_team_type(TeamTypeDefinition {
        id: team_type_id,
        script_id,
        task_force_id,
        priority: 0,
        is_base_defense: false,
        suicide,
        aggressive,
        combined_movement_zone: MovementZone::Normal,
        base_zone_relation_enforced: true,
        transport_crossing_required: false,
    });
    let candidates: Vec<TeamScriptMember> = members
        .iter()
        .map(|&entity_id| TeamScriptMember {
            entity_id,
            member_type,
        })
        .collect();
    teams.create_team_from_type(owner, team_type_id, &candidates, 0)
}

#[cfg(all(test, tests_sim_t_z))]
mod firesale_retail_tests;
#[cfg(all(test, tests_sim_t_z))]
mod group_recruitment_tests;
#[cfg(all(test, tests_sim_t_z))]
mod jim_only_distance_tests;
#[cfg(all(test, tests_sim_t_z))]
mod oracle_tests;
#[cfg(all(test, tests_sim_t_z))]
mod packed_cell_tests;
#[cfg(all(test, tests_sim_t_z))]
mod path_threat_input_tests;
#[cfg(all(test, tests_sim_t_z))]
mod recruit_candidates_tests;
#[cfg(all(test, tests_sim_t_z))]
mod recruit_oracle_tests;
#[cfg(all(test, any(tests_sim_t_z, tests_sim_trigger)))]
pub(crate) mod reinforcements_tests;
#[cfg(all(test, tests_sim_t_z))]
mod type_conversion_tests;

fn hash_member_ids(count: usize, ids: impl Iterator<Item = u64>, hasher: &mut impl Hasher) {
    count.hash(hasher);
    if count <= INLINE_MEMBER_IDS {
        let mut bytes = [0u8; INLINE_MEMBER_IDS * 8];
        for (slot, id) in bytes.as_chunks_mut::<8>().0.iter_mut().zip(ids) {
            *slot = id.to_ne_bytes();
        }
        hasher.write(&bytes[..count * 8]);
    } else {
        let bytes: Vec<u8> = ids.flat_map(u64::to_ne_bytes).collect();
        hasher.write(&bytes);
    }
}

const INLINE_MEMBER_IDS: usize = 64;

#[cfg(all(test, tests_sim_t_z))]
mod tests {

    #[test]
    fn member_ids_hash_as_their_vec() {
        use std::hash::{Hash, Hasher};
        for count in [0, 3, super::INLINE_MEMBER_IDS, super::INLINE_MEMBER_IDS + 1] {
            let ids: Vec<u64> = (0..count as u64).map(|i| i * 0x0101_0101 + 7).collect();
            let mut folded = crate::util::state_hasher::StateHasher::new();
            super::hash_member_ids(count, ids.iter().copied(), &mut folded);
            let mut copied = crate::util::state_hasher::StateHasher::new();
            ids.hash(&mut copied);
            assert_eq!(folded.finish(), copied.finish(), "{count} members");
        }
    }

    #[test]
    fn member_teams_answer_as_their_map_does() {
        let mut members = super::MemberTeams::default();
        let far = super::MemberTeams::LISTED_IDS + 5;
        assert_eq!(members.get(&7), None);
        members.insert(7, 100);
        members.insert(700, 101);
        members.insert(far, 102);
        for id in [5000, 3, 2_000_000, 64] {
            members.insert(id, id + 1);
        }
        assert_eq!(members.get(&7), Some(&100));
        assert_eq!(members.get(&8), None);
        assert_eq!(members.get(&far), Some(&102));
        assert_eq!(members.remove(&7), Some(100));
        assert_eq!(members.get(&7), None);
        let saved = serde_json::to_string(&members).unwrap();
        assert_eq!(
            saved,
            r#"{"3":4,"64":65,"700":101,"5000":5001,"2000000":2000001,"16777221":102}"#
        );
        let loaded: super::MemberTeams = serde_json::from_str(&saved).unwrap();
        assert_eq!(loaded.get(&700), Some(&101));
        assert_eq!(loaded.get(&far), Some(&102));
        assert_eq!(loaded.get(&7), None);
    }

    use super::*;
    use std::collections::hash_map::DefaultHasher;

    use crate::rules::rule_policy::RulePolicy;
    use crate::rules::ruleset::RuleSet;
    use crate::rules::team_ai_ini::TeamAiIniRegistry;
    use crate::sim::intern::StringInterner;

    fn action(action_id: i32, argument: i32) -> TeamScriptAction {
        TeamScriptAction {
            action_id,
            argument,
        }
    }

    #[test]
    fn team_step_waypoint_follows_the_original_exits() {
        let mut vm = TeamScriptVm::default();
        let script = InternedId::from_index(7);
        vm.register_script(TeamScriptDefinition {
            id: script,
            source: TeamAiDefinitionSource::FixedAimd,
            actions: vec![action(3, 0), action(2, 0)],
        });
        let owner = InternedId::from_index(1);
        let team = vm.create_team(owner, script, vec![50], 0);
        assert_eq!(vm.team_step_waypoint(team), Some(0));
        assert_eq!(vm.team_step_waypoint(team + 1), None, "not a team");
        vm.teams.get_mut(&team).unwrap().formed = false;
        assert_eq!(vm.team_step_waypoint(team), None, "a forming team exits");
        vm.teams.get_mut(&team).unwrap().formed = true;
        vm.teams.get_mut(&team).unwrap().cursor = 1;
        assert_eq!(vm.team_step_waypoint(team), None, "action 2 exits");
        vm.teams.get_mut(&team).unwrap().cursor = -1;
        assert_eq!(
            vm.team_step_waypoint(team),
            None,
            "a negative cursor is a huge unsigned index"
        );
    }

    fn state_hash_at(vm: &TeamScriptVm, current_frame: i32) -> u64 {
        let mut hasher = DefaultHasher::new();
        vm.hash_state(current_frame, &mut hasher);
        hasher.finish()
    }

    fn register_team_type(
        vm: &mut TeamScriptVm,
        team_type: InternedId,
        entries: Vec<TeamTaskForceEntry>,
    ) {
        let script = InternedId::from_index(2);
        let task_force = InternedId::from_index(3);
        vm.register_script(TeamScriptDefinition {
            id: script,
            source: TeamAiDefinitionSource::FixedAimd,
            actions: vec![action(2, 0)],
        });
        vm.register_task_force(TeamTaskForceDefinition {
            id: task_force,
            source: TeamAiDefinitionSource::FixedAimd,
            group: -1,
            entries,
        });
        vm.register_team_type(TeamTypeDefinition {
            id: team_type,
            script_id: script,
            task_force_id: task_force,
            priority: 0,
            is_base_defense: false,
            suicide: false,
            aggressive: false,
            combined_movement_zone: MovementZone::Fly,
            base_zone_relation_enforced: true,
            transport_crossing_required: false,
        });
    }

    #[test]
    fn task_force_admission_uses_entry_then_candidate_order() {
        let owner = InternedId::from_index(1);
        let team_type = InternedId::from_index(4);
        let tank_identity = TeamMemberTypeIdentity {
            category: ObjectCategory::Vehicle,
            id: InternedId::from_index(5),
        };
        let infantry_identity = TeamMemberTypeIdentity {
            category: ObjectCategory::Infantry,
            id: InternedId::from_index(6),
        };
        let mut vm = TeamScriptVm::default();
        register_team_type(
            &mut vm,
            team_type,
            vec![
                TeamTaskForceEntry {
                    member_type: infantry_identity,
                    count: 2,
                },
                TeamTaskForceEntry {
                    member_type: tank_identity,
                    count: 1,
                },
            ],
        );
        let candidates = [
            (10, tank_identity),
            (20, infantry_identity),
            (30, infantry_identity),
        ]
        .map(|(entity_id, member_type)| TeamScriptMember {
            entity_id,
            member_type,
        });
        let team = vm.create_team_from_type(owner, team_type, &candidates, 0);

        let state = vm.team(team).expect("team");
        assert_eq!(state.members().collect::<Vec<_>>(), [20, 30, 10]);
        assert_eq!(state.slot_counts[..2], [2, 1]);
        assert!(state.full_strength);
    }

    #[test]
    fn gsi_04_05_task_force_admission_distinguishes_duplicate_native_families() {
        let owner = InternedId::from_index(1);
        let team_type = InternedId::from_index(4);
        let duplicate_id = InternedId::from_index(5);
        let infantry_identity = TeamMemberTypeIdentity {
            category: ObjectCategory::Infantry,
            id: duplicate_id,
        };
        let vehicle_identity = TeamMemberTypeIdentity {
            category: ObjectCategory::Vehicle,
            id: duplicate_id,
        };
        let mut vm = TeamScriptVm::default();
        register_team_type(
            &mut vm,
            team_type,
            vec![TeamTaskForceEntry {
                member_type: infantry_identity,
                count: 1,
            }],
        );
        let candidates =
            [(10, vehicle_identity), (20, infantry_identity)].map(|(entity_id, member_type)| {
                TeamScriptMember {
                    entity_id,
                    member_type,
                }
            });
        let team = vm.create_team_from_type(owner, team_type, &candidates, 0);

        assert_eq!(
            vm.team(team).unwrap().members().collect::<Vec<_>>(),
            [20],
            "same-name Unit candidate must not satisfy an Infantry pointer requirement"
        );
    }

    #[test]
    fn gsi_04_05_team_constructor_uses_native_response_latch_defaults() {
        let owner = InternedId::from_index(1);
        let team_type = InternedId::from_index(4);
        let mut vm = TeamScriptVm::default();
        register_team_type(&mut vm, team_type, Vec::new());

        let team = vm
            .construct_team(team_type, owner, TeamLimitScope::PerHouse, -19, false, None)
            .unwrap();
        let state = vm.team(team).unwrap();
        assert!(!state.has_been_full);
        assert!(state.under_strength && state.advance_pending && !state.formed);
        assert_eq!(state.cursor, -1);
        assert_eq!(
            state.response_suspension_state(),
            (true, false, false, -19, 0)
        );
    }

    #[test]
    fn gsi_04_05_team_hash_normalizes_response_timer_to_remaining_frames() {
        let owner = InternedId::from_index(1);
        let script = InternedId::from_index(2);
        let mut first = TeamScriptVm::default();
        first.register_script(TeamScriptDefinition {
            id: script,
            source: TeamAiDefinitionSource::FixedAimd,
            actions: vec![action(2, 0)],
        });
        let team = first.create_team(owner, script, vec![], 0);
        let mut second = first.clone();
        for (vm, timer) in [
            (&mut first, CdTimer::started(90, 20)),
            (&mut second, CdTimer::started(95, 15)),
        ] {
            let state = vm.teams.get_mut(&team).unwrap();
            state.altered = true;
            state.just_altered = true;
            state.suspended = true;
            state.suspend_timer = timer;
        }

        assert_eq!(state_hash_at(&first, 100), state_hash_at(&second, 100));
        second.teams.get_mut(&team).unwrap().suspend_timer = CdTimer::started(95, 16);
        assert_ne!(state_hash_at(&first, 100), state_hash_at(&second, 100));
    }

    #[test]
    fn recruitment_state_folds_once_it_leaves_the_constructor_values() {
        let owner = InternedId::from_index(1);
        let team_type = InternedId::from_index(4);
        let mut vm = TeamScriptVm::default();
        register_team_type(&mut vm, team_type, Vec::new());
        let team = vm
            .construct_team(team_type, owner, TeamLimitScope::PerHouse, 0, false, None)
            .unwrap();
        let constructed = state_hash_at(&vm, 0);

        vm.teams.get_mut(&team).unwrap().zone = Some(TeamTarget::Cell { x: 3, y: 4 });
        assert_ne!(state_hash_at(&vm, 0), constructed);
    }

    #[test]
    fn member_index_follows_the_member_lists_through_a_save() {
        let owner = InternedId::from_index(1);
        let script = InternedId::from_index(2);
        let mut vm = TeamScriptVm::default();
        let first = vm.create_team(owner, script, vec![7, 9], 0);
        let second = vm.create_team(owner, script, vec![11], 0);
        assert_eq!(vm.team_for_member(9), Some((first, false)));

        vm.pointer_expired(7, true);
        assert_eq!(vm.team_for_member(7), None);
        assert_eq!(vm.team(first).unwrap().members().collect::<Vec<_>>(), [9]);
        vm.pointer_expired(9, false);
        assert_eq!(vm.team_for_member(9), Some((first, false)));

        let restored: TeamScriptVm =
            serde_json::from_str(&serde_json::to_string(&vm).unwrap()).unwrap();
        assert_eq!(restored.team_for_member(9), Some((first, false)));
        assert_eq!(restored.team_for_member(11), Some((second, false)));
    }

    #[test]
    fn pointer_expired_reaches_the_teams_that_name_the_object() {
        let owner = InternedId::from_index(1);
        let script = InternedId::from_index(2);
        let mut vm = TeamScriptVm::default();
        let first = vm.create_team(owner, script, vec![7, 9], 0);
        let second = vm.create_team(owner, script, vec![11], 0);
        let third = vm.create_team(owner, script, vec![], 0);
        let object = Some(TeamTarget::Object(50));
        vm.teams.get_mut(&first).unwrap().focus = object;
        vm.teams.get_mut(&third).unwrap().zone = object;
        vm.teams.get_mut(&third).unwrap().closest_member = Some(50);
        assert!(!vm.pointer_expired(51, true), "no team names 51");
        assert!(vm.pointer_expired(50, false));
        assert_eq!(vm.team(first).unwrap().focus, None);
        let state = vm.team(third).unwrap();
        assert_eq!((state.zone, state.closest_member), (None, None));
        assert!(!vm.pointer_expired(50, false), "already forgotten");

        vm.teams.get_mut(&second).unwrap().mission_target = object;
        assert!(vm.pointer_expired(50, true));
        assert_eq!(vm.team(second).unwrap().mission_target, None);

        assert!(!vm.pointer_expired(9, true), "9 does not head its list");
        assert!(!vm.pointer_expired(7, false), "a head stays without `all`");
        assert!(vm.pointer_expired(7, true));
        assert!(vm.pointer_expired(9, true));
        assert_eq!(vm.team(first).unwrap().member_count(), 0);

        let crowd: Vec<u64> = (0..5)
            .map(|_| vm.create_team(owner, script, vec![], 0))
            .collect();
        let shared = Some(TeamTarget::Object(60));
        for team in crowd.iter().chain([&second]) {
            vm.teams.get_mut(team).unwrap().focus = shared;
        }
        assert!(!vm.pointer_expired(61, false));
        vm.teams.get_mut(&crowd[0]).unwrap().focus = None;
        vm.teams.remove(&crowd[4]);
        assert!(vm.pointer_expired(60, false));
        for team in crowd[..4].iter().chain([&second]) {
            assert_eq!(vm.team(*team).unwrap().focus, None);
        }

        vm.teams.get_mut(&third).unwrap().focus = object;
        vm.teams.remove(&third);
        assert!(!vm.pointer_expired(50, false));
        vm.teams.get_mut(&second).unwrap().focus = object;
        let mut restored: TeamScriptVm =
            serde_json::from_str(&serde_json::to_string(&vm).unwrap()).unwrap();
        assert!(restored.pointer_expired(50, false));
        assert_eq!(restored.team(second).unwrap().focus, None);
        assert!(restored.pointer_expired(11, true));
        assert_eq!(restored.team_for_member(11), None);
    }

    #[test]
    fn gsi_04_05_aimd_install_preserves_registry_order_and_creates_no_teams() {
        use crate::rules::ini_parser::IniFile;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[Countries]\n0=British\n[InfantryTypes]\n0=E1\n[E1]\nStrength=100\nTechLevel=1\n",
        ))
        .expect("minimal rules");
        let comparison = "0100000003000000000000000000000000000000000000000000000000000000";
        let fixed = IniFile::from_str(&format!(
            "[TeamTypes]\n0=TT1\n1=TT2\n\
             [TT1]\nScript=S1\nTaskForce=TF1\nPriority=5\nAutocreate=yes\nIsBaseDefense=yes\n\
             [TT2]\nScript=S1\nTaskForce=TF1\nPriority=7\n\
             [ScriptTypes]\n0=S1\n[S1]\n0=-1,9\n\
             [TaskForces]\n0=TF1\n[TF1]\n0=-2,E1\nGroup=3\n\
             [AITriggerTypes]\nAT=Trigger,TT1,British,2,4,E1,{comparison},40,10,40,1,0,1,0,TT2,1,0,1\n"
        ));
        let map = IniFile::from_str("[TaskForces]\n0=TF1\n[TF1]\n0=-2,E1\nGroup=9\n");
        let registry =
            TeamAiIniRegistry::from_sources(&fixed, &map, RulePolicy::stock_multiplayer());
        let mut interner = StringInterner::new();
        let (vm, diagnostics) = TeamScriptVm::from_ini_registry(&registry, &mut interner, &rules);

        assert!(diagnostics.is_empty());
        assert_eq!(vm.registry_counts(), (1, 1, 2, 1));
        assert_eq!(
            crate::sim::trigger_runtime::RuntimeDefinitions::read_teams(&registry)
                .team_type_ids()
                .collect::<Vec<_>>(),
            ["TT1", "TT2"]
        );
        assert_eq!(
            vm.script_order()
                .iter()
                .map(|id| interner.resolve(*id))
                .collect::<Vec<_>>(),
            ["S1"]
        );
        assert_eq!(
            vm.task_force_order()
                .iter()
                .map(|id| interner.resolve(*id))
                .collect::<Vec<_>>(),
            ["TF1"]
        );
        assert_eq!(
            vm.ai_trigger_order()
                .iter()
                .map(|id| interner.resolve(*id))
                .collect::<Vec<_>>(),
            ["AT"]
        );
        assert!(
            vm.teams.is_empty(),
            "definition ingress must not create Teams"
        );

        let tt1 = interner.get("TT1").unwrap();
        let metadata = vm.team_type_ini(tt1).expect("TeamType metadata");
        assert_eq!(metadata.max_teams, -1);
        assert!(metadata.autocreate);
        assert!(metadata.are_team_members_recruitable);
        assert_eq!(
            vm.task_forces[&interner.get("TF1").unwrap()].entries[0].count,
            -2
        );
        assert_eq!(
            vm.task_forces[&interner.get("TF1").unwrap()].group,
            9,
            "map TaskForce re-read must preserve its signed Group in the resolved registry"
        );
        assert_eq!(
            vm.scripts[&interner.get("S1").unwrap()].actions[0].action_id,
            -1
        );
        assert_eq!(
            vm.scripts[&interner.get("S1").unwrap()].source,
            TeamAiDefinitionSource::FixedAimd
        );
        assert_eq!(
            vm.task_forces[&interner.get("TF1").unwrap()].source,
            TeamAiDefinitionSource::Scenario
        );
        let trigger = vm
            .ai_trigger(interner.get("AT").unwrap())
            .expect("typed AITrigger");
        assert_eq!(trigger.display_name, "Trigger");
        assert_eq!(trigger.primary_team_type, Some(tt1));
        assert_eq!(
            trigger.owner,
            Some(TeamAiTriggerOwner::Country(CountryIdx(0)))
        );
        assert_eq!(trigger.tokens[3], "2");
        assert_eq!(trigger.threshold, 1);
        assert_eq!(trigger.condition, 4);
        assert_eq!(
            trigger.object_type,
            Some(TeamMemberTypeIdentity {
                category: ObjectCategory::Infantry,
                id: interner.get("E1").unwrap(),
            })
        );
        assert_eq!(&trigger.comparison_mask[..5], &[1, 0, 0, 0, 3]);
        assert_eq!(
            trigger.weights,
            [
                NativeF64Bits::from_bits(40.0_f64.to_bits()),
                NativeF64Bits::from_bits(10.0_f64.to_bits()),
                NativeF64Bits::from_bits(40.0_f64.to_bits()),
            ]
        );
        assert!(trigger.multiplayer);
        assert_eq!(trigger.side, 1);
        assert!(!trigger.storage_flag_d1);
        assert_eq!(trigger.secondary_team_type, interner.get("TT2"));
        assert_eq!(trigger.difficulty_enabled, [true, false, true]);

        let encoded = serde_json::to_string(&vm).unwrap();
        let restored: TeamScriptVm = serde_json::from_str(&encoded).unwrap();
        assert_eq!(restored.registry_counts(), vm.registry_counts());
        assert_eq!(restored.ai_trigger_order(), vm.ai_trigger_order());
        assert_eq!(
            restored.ai_trigger(interner.get("AT").unwrap()),
            vm.ai_trigger(interner.get("AT").unwrap())
        );
        assert_eq!(
            restored
                .task_force(interner.get("TF1").unwrap())
                .unwrap()
                .group,
            9
        );
        assert_eq!(
            restored.scripts[&interner.get("S1").unwrap()].source,
            TeamAiDefinitionSource::FixedAimd
        );
        assert_eq!(
            restored
                .task_force(interner.get("TF1").unwrap())
                .unwrap()
                .source,
            TeamAiDefinitionSource::Scenario
        );
    }

    #[test]
    fn gsi_04_05_ai_trigger_threshold_folds_member_tech_levels_in_slot_order() {
        use crate::rules::ini_parser::IniFile;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n0=E1\n1=GGI\n2=HIGH\n3=HIDDEN\n4=MISSING\n\
             [E1]\nStrength=100\nTechLevel=1\n\
             [GGI]\nStrength=100\nTechLevel=5\n\
             [HIGH]\nStrength=100\nTechLevel=12\n\
             [HIDDEN]\nStrength=100\nTechLevel=-1\n\
             [MISSING]\nStrength=100\n",
        ))
        .expect("minimal rules");
        let comparison = "00".repeat(32);
        let fixed = IniFile::from_str(&format!(
            "[TeamTypes]\n0=PRIMARY\n1=DOWN\n2=UP\n3=DEFAULTED\n\
             [PRIMARY]\nScript=S\nTaskForce=PRIMARY_TF\n\
             [DOWN]\nScript=S\nTaskForce=DOWN_TF\n\
             [UP]\nScript=S\nTaskForce=UP_TF\n\
             [DEFAULTED]\nScript=S\nTaskForce=DEFAULTED_TF\n\
             [ScriptTypes]\n0=S\n[S]\n0=2,0\n\
             [TaskForces]\n0=PRIMARY_TF\n1=DOWN_TF\n2=UP_TF\n3=DEFAULTED_TF\n\
             [PRIMARY_TF]\n0=99,E1\n1=77,GGI\n\
             [DOWN_TF]\n0=1,HIGH\n1=1,HIDDEN\n\
             [UP_TF]\n0=1,HIDDEN\n1=1,HIGH\n\
             [DEFAULTED_TF]\n0=1,MISSING\n\
             [AITriggerTypes]\n\
             AT=Threshold down,PRIMARY,<all>,99,0,<none>,{comparison},1,1,1,1,0,1,0,DOWN,1,1,1\n\
             AT2=Threshold up,UP,<all>,99,0,<none>,{comparison},1,1,1,1,0,1,0,<none>,1,1,1\n\
             AT3=Missing default,DEFAULTED,<all>,99,0,<none>,{comparison},1,1,1,1,0,1,0,<none>,1,1,1\n"
        ));
        let registry = TeamAiIniRegistry::from_sources(
            &fixed,
            &IniFile::from_str(""),
            RulePolicy::stock_multiplayer(),
        );
        let mut interner = StringInterner::new();
        let (vm, diagnostics) = TeamScriptVm::from_ini_registry(&registry, &mut interner, &rules);

        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        let trigger = vm.ai_trigger(interner.get("AT").unwrap()).unwrap();
        assert_eq!(trigger.tokens[3], "99");
        assert_eq!(
            trigger.threshold, 11,
            "a later -1 TechLevel replaces even a prior 12 with 11 in nonzero game modes"
        );
        assert_eq!(
            vm.ai_trigger(interner.get("AT2").unwrap())
                .unwrap()
                .threshold,
            12,
            "slot order remains load-bearing because a later 12 raises the -1 sentinel's 11"
        );
        assert_eq!(
            vm.ai_trigger(interner.get("AT3").unwrap())
                .unwrap()
                .threshold,
            255,
            "an omitted TechLevel keeps the native constructor value in nonzero modes"
        );

        let registry = TeamAiIniRegistry::from_sources(
            &fixed,
            &IniFile::from_str(""),
            RulePolicy::stock_campaign(),
        );
        let mut interner = StringInterner::new();
        let (vm, diagnostics) = TeamScriptVm::from_ini_registry(&registry, &mut interner, &rules);
        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert_eq!(
            vm.ai_trigger(interner.get("AT").unwrap())
                .unwrap()
                .threshold,
            12,
            "TechLevel=-1 is ignored when g_GameMode is zero"
        );
        assert_eq!(
            vm.ai_trigger(interner.get("AT3").unwrap())
                .unwrap()
                .threshold,
            255,
            "the missing-key constructor value is mode-independent"
        );
    }

    #[test]
    fn gsi_04_05_team_type_zone_fields_derive_from_final_resolved_task_force() {
        use crate::rules::ini_parser::IniFile;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n0=E1\n1=DUP\n\
             [VehicleTypes]\n0=TANK\n1=BOAT\n2=ODDTRANSPORT\n3=DUP\n\
             [BuildingTypes]\n0=BLD\n1=DUP\n\
             [E1]\nStrength=100\nMovementZone=Infantry\n\
             [DUP]\nStrength=100\nTechLevel=6\nMovementZone=Infantry\n\
             [TANK]\nStrength=100\nMovementZone=Normal\n\
             [BOAT]\nStrength=100\nMovementZone=Water\nNaval=yes\nPassengers=0\n\
             [ODDTRANSPORT]\nStrength=100\nMovementZone=Amphibious\nNaval=yes\nPassengers=-3\n\
             [BLD]\nStrength=100\nMovementZone=Normal\n",
        ))
        .expect("zone derivation rules");
        let fixed = IniFile::from_str(
            "[TeamTypes]\n0=EMPTY\n1=COUNTS\n2=PURE_NAVAL\n3=TRANSPORT\n4=BASE\n5=INVALID\n6=BUILDING\n7=DUPLICATE\n\
             [EMPTY]\nScript=S\nTaskForce=EMPTY_TF\n\
             [COUNTS]\nScript=S\nTaskForce=COUNTS_TF\n\
             [PURE_NAVAL]\nScript=S\nTaskForce=NAV_TF\n\
             [TRANSPORT]\nScript=S\nTaskForce=TRANSPORT_TF\n\
             [BASE]\nScript=S\nTaskForce=TRANSPORT_TF\nIsBaseDefense=yes\n\
             [INVALID]\nScript=S\nTaskForce=INVALID_TF\n\
             [BUILDING]\nScript=S\nTaskForce=BUILDING_TF\n\
             [DUPLICATE]\nScript=S\nTaskForce=DUP_TF\n\
             [ScriptTypes]\n0=S\n[S]\n0=2,0\n\
             [TaskForces]\n0=EMPTY_TF\n1=COUNTS_TF\n2=NAV_TF\n3=TRANSPORT_TF\n4=INVALID_TF\n5=BUILDING_TF\n6=DUP_TF\n\
             [EMPTY_TF]\nGroup=-1\n\
             [COUNTS_TF]\n0=0,E1\n1=-7,TANK\n\
             [NAV_TF]\n0=1,BOAT\n\
             [TRANSPORT_TF]\n0=1,ODDTRANSPORT\n\
             [INVALID_TF]\n0=1,TANK\n1=1,BOAT\n2=1,E1\n\
             [BUILDING_TF]\n0=1,BLD\n\
             [DUP_TF]\n0=1,DUP\n",
        );
        let registry = TeamAiIniRegistry::from_sources(
            &fixed,
            &IniFile::from_str(""),
            RulePolicy::stock_multiplayer(),
        );
        let mut interner = StringInterner::new();
        let (vm, diagnostics) = TeamScriptVm::from_ini_registry(&registry, &mut interner, &rules);

        assert_eq!(
            diagnostics,
            vec![TeamAiInstallDiagnostic::UnknownTaskForceMember {
                task_force_id: "BUILDING_TF".to_string(),
                member_type: "BLD".to_string(),
                source: TeamAiDefinitionSource::FixedAimd,
            }],
            "native TaskForce lookup never searches BuildingTypeClass"
        );
        let definition = |name: &str| vm.team_type(interner.get(name).unwrap()).copied().unwrap();
        let empty = definition("EMPTY");
        assert_eq!(empty.combined_movement_zone, MovementZone::Fly);
        assert!(empty.base_zone_relation_enforced);
        assert!(!empty.transport_crossing_required);

        let counts = definition("COUNTS");
        assert_eq!(counts.combined_movement_zone, MovementZone::Normal);
        assert!(counts.base_zone_relation_enforced);
        assert_eq!(
            vm.task_force(interner.get("COUNTS_TF").unwrap())
                .unwrap()
                .entries
                .iter()
                .map(|entry| entry.count)
                .collect::<Vec<_>>(),
            [0, -7],
            "signed authored counts are retained but do not gate the native fold"
        );

        let pure_naval = definition("PURE_NAVAL");
        assert_eq!(pure_naval.combined_movement_zone, MovementZone::Water);
        assert!(!pure_naval.base_zone_relation_enforced);
        assert!(!pure_naval.transport_crossing_required);

        let transport = definition("TRANSPORT");
        assert_eq!(transport.combined_movement_zone, MovementZone::Amphibious);
        assert!(transport.base_zone_relation_enforced);
        assert!(transport.transport_crossing_required);

        let base = definition("BASE");
        assert_eq!(base.combined_movement_zone, MovementZone::Amphibious);
        assert!(!base.base_zone_relation_enforced);
        assert!(
            base.transport_crossing_required,
            "IsBaseDefense overrides only +0xF0 after the member fold"
        );

        let invalid = definition("INVALID");
        assert_eq!(invalid.combined_movement_zone, MovementZone::Invalid);
        assert!(
            !invalid.base_zone_relation_enforced,
            "the pure-naval member still disables enforcement before the fold becomes invalid"
        );
        assert!(!invalid.transport_crossing_required);

        let building = definition("BUILDING");
        assert_eq!(building.combined_movement_zone, MovementZone::Fly);
        assert!(
            vm.task_force(interner.get("BUILDING_TF").unwrap())
                .unwrap()
                .entries
                .is_empty()
        );

        assert_eq!(
            rules.object("DUP").unwrap().category,
            crate::rules::object_type::ObjectCategory::Building,
            "the broad lookup preserves its later-registry winner"
        );
        assert_eq!(
            rules.task_force_member_object("DUP").unwrap().category,
            crate::rules::object_type::ObjectCategory::Infantry,
            "TaskForce resolution stops on the first native family"
        );
        let duplicate = definition("DUPLICATE");
        assert_eq!(duplicate.combined_movement_zone, MovementZone::Infantry);
        let duplicate_task_force = vm.task_force(interner.get("DUP_TF").unwrap()).unwrap();
        assert_eq!(duplicate_task_force.entries.len(), 1);
        let duplicate_identity = TeamMemberTypeIdentity {
            category: ObjectCategory::Infantry,
            id: interner.get("DUP").unwrap(),
        };
        assert_eq!(
            duplicate_task_force.entries[0].member_type, duplicate_identity,
            "the first searched native family is retained instead of an ambiguous name"
        );

        let encoded = serde_json::to_string(&vm).unwrap();
        let restored: TeamScriptVm = serde_json::from_str(&encoded).unwrap();
        assert_eq!(
            restored
                .task_force(interner.get("DUP_TF").unwrap())
                .unwrap()
                .entries[0]
                .member_type,
            duplicate_identity,
            "category-distinct TaskForce identity survives registry serialization"
        );
    }

    #[test]
    fn gsi_04_05_ai_trigger_object_retains_first_native_family_across_roundtrip() {
        use crate::rules::ini_parser::IniFile;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n0=DUP\n\
             [VehicleTypes]\n0=DUP\n\
             [AircraftTypes]\n0=DUP\n\
             [BuildingTypes]\n0=DUP\n\
             [DUP]\nStrength=100\nTechLevel=1\n",
        ))
        .expect("duplicate-family rules");
        let comparison = "00".repeat(32);
        let fixed = IniFile::from_str(&format!(
            "[AITriggerTypes]\n\
             AT=Duplicate,<none>,<all>,0,0,DUP,{comparison},1,1,1,1,0,1,0,<none>,1,1,1\n"
        ));
        let registry = TeamAiIniRegistry::from_sources(
            &fixed,
            &IniFile::from_str(""),
            RulePolicy::stock_multiplayer(),
        );
        let mut interner = StringInterner::new();
        let (vm, diagnostics) = TeamScriptVm::from_ini_registry(&registry, &mut interner, &rules);

        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert_eq!(
            rules.object("DUP").unwrap().category,
            ObjectCategory::Building,
            "the broad RuleSet lookup keeps its later-registry overlay winner"
        );
        assert_eq!(
            rules.ai_trigger_object("DUP").unwrap().category,
            ObjectCategory::Infantry,
            "native AITrigger lookup stops on the first matching family"
        );
        let expected = TeamMemberTypeIdentity {
            category: ObjectCategory::Infantry,
            id: interner.get("DUP").unwrap(),
        };
        let trigger_id = interner.get("AT").unwrap();
        assert_eq!(
            vm.ai_trigger(trigger_id).unwrap().object_type,
            Some(expected)
        );

        let restored: TeamScriptVm =
            serde_json::from_str(&serde_json::to_string(&vm).unwrap()).unwrap();
        assert_eq!(
            restored.ai_trigger(trigger_id).unwrap().object_type,
            Some(expected),
            "category-distinct AITrigger identity survives registry serialization"
        );
    }

    #[test]
    fn gsi_04_05_aimd_install_retains_unfilled_reference_placeholders_without_diagnostics() {
        use crate::rules::ini_parser::IniFile;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\n",
        ))
        .expect("minimal rules");
        let fixed = IniFile::from_str(
            "[TeamTypes]\n0=TT\n[TT]\nScript=MISSING_SCRIPT\nTaskForce=MISSING_TF\n\
             [ScriptTypes]\n0=FIRST_SCRIPT\n[FIRST_SCRIPT]\n0=2,0\n\
             [TaskForces]\n0=FIRST_TF\n[FIRST_TF]\n0=1,E1\n",
        );
        let registry = TeamAiIniRegistry::from_sources(
            &fixed,
            &IniFile::from_str(""),
            RulePolicy::stock_multiplayer(),
        );
        let mut interner = StringInterner::new();
        let (vm, diagnostics) = TeamScriptVm::from_ini_registry(&registry, &mut interner, &rules);

        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        let team_type = &vm.team_types[&interner.get("TT").unwrap()];
        assert_eq!(team_type.script_id, interner.get("MISSING_SCRIPT").unwrap());
        assert_eq!(team_type.task_force_id, interner.get("MISSING_TF").unwrap());
        assert!(
            vm.scripts[&team_type.script_id].actions.is_empty(),
            "a valid unlisted Script remains the native empty placeholder"
        );
        assert!(
            vm.task_forces[&team_type.task_force_id].entries.is_empty(),
            "a valid unlisted TaskForce remains the native empty placeholder"
        );
        assert_eq!(
            vm.script_order()
                .iter()
                .map(|id| interner.resolve(*id))
                .collect::<Vec<_>>(),
            ["MISSING_SCRIPT", "FIRST_SCRIPT"]
        );
        assert_eq!(
            vm.task_force_order()
                .iter()
                .map(|id| interner.resolve(*id))
                .collect::<Vec<_>>(),
            ["MISSING_TF", "FIRST_TF"]
        );
        assert!(vm.teams.is_empty());
    }

    #[test]
    fn gsi_04_05_task_force_admission_omits_unknown_members() {
        use crate::rules::ini_parser::IniFile;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\n",
        ))
        .expect("minimal rules");
        let fixed =
            IniFile::from_str("[TaskForces]\n0=PARTIAL_TF\n[PARTIAL_TF]\n0=1,E1\n1=2,GHOST\n");
        let registry = TeamAiIniRegistry::from_sources(
            &fixed,
            &IniFile::from_str(""),
            RulePolicy::stock_multiplayer(),
        );
        let mut interner = StringInterner::new();
        let (vm, diagnostics) = TeamScriptVm::from_ini_registry(&registry, &mut interner, &rules);

        assert_eq!(
            diagnostics,
            [TeamAiInstallDiagnostic::UnknownTaskForceMember {
                task_force_id: "PARTIAL_TF".to_string(),
                member_type: "GHOST".to_string(),
                source: TeamAiDefinitionSource::FixedAimd,
            }]
        );
        assert_eq!(
            vm.task_forces[&interner.get("PARTIAL_TF").unwrap()]
                .entries
                .len(),
            1,
            "unresolved TechnoTypes do not increment the native TaskForce entry count"
        );
    }

    #[test]
    fn gsi_04_05_aimd_install_fills_placeholders_without_reordering_first_references() {
        use crate::rules::ini_parser::IniFile;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\n",
        ))
        .expect("minimal rules");
        let fixed = IniFile::from_str(
            "[TeamTypes]\n0=BASE\n[BASE]\nScript=BASE_SCRIPT\nTaskForce=BASE_TF\n\
             [ScriptTypes]\n0=BASE_SCRIPT\n[BASE_SCRIPT]\n0=2,0\n\
             [TaskForces]\n0=BASE_TF\n[BASE_TF]\n0=1,E1\n",
        );
        let map = IniFile::from_str(
            "[TeamTypes]\n0=MAP_EARLIER\n1=BASE\n\
             [MAP_EARLIER]\nScript=EARLIER_SCRIPT\nTaskForce=EARLIER_TF\n\
             [BASE]\nScript=LATER_SCRIPT\nTaskForce=LATER_TF\n\
             [ScriptTypes]\n0=LATER_SCRIPT\n1=EARLIER_SCRIPT\n\
             [EARLIER_SCRIPT]\n0=11,1\n[LATER_SCRIPT]\n0=22,2\n\
             [TaskForces]\n0=LATER_TF\n1=EARLIER_TF\n\
             [EARLIER_TF]\n0=1,E1\n[LATER_TF]\n0=2,E1\n",
        );
        let registry =
            TeamAiIniRegistry::from_sources(&fixed, &map, RulePolicy::stock_multiplayer());
        let mut interner = StringInterner::new();
        let (vm, diagnostics) = TeamScriptVm::from_ini_registry(&registry, &mut interner, &rules);

        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert_eq!(
            vm.script_order()
                .iter()
                .map(|id| interner.resolve(*id))
                .collect::<Vec<_>>(),
            ["BASE_SCRIPT", "EARLIER_SCRIPT", "LATER_SCRIPT"],
            "fixed then map TeamType source order owns placeholders even when final identity and ScriptTypes orders differ"
        );
        assert_eq!(
            vm.task_force_order()
                .iter()
                .map(|id| interner.resolve(*id))
                .collect::<Vec<_>>(),
            ["BASE_TF", "EARLIER_TF", "LATER_TF"],
            "fixed then map TeamType source order owns placeholders even when final identity and TaskForces orders differ"
        );

        let later = vm.team_types[&interner.get("BASE").unwrap()];
        assert_eq!(later.script_id, interner.get("LATER_SCRIPT").unwrap());
        assert_eq!(later.task_force_id, interner.get("LATER_TF").unwrap());
        assert_eq!(vm.scripts[&later.script_id].actions[0].action_id, 22);
        assert_eq!(vm.task_forces[&later.task_force_id].entries[0].count, 2);
        assert_eq!(vm.registry_counts(), (3, 3, 2, 0));
    }

    #[test]
    fn gsi_04_05_team_type_none_attachments_use_case_insensitive_first_fallback() {
        use crate::rules::ini_parser::IniFile;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\n",
        ))
        .expect("minimal rules");
        let fixed = IniFile::from_str(
            "[TeamTypes]\n0=FIRST\n1=FALLBACK\n\
             [FIRST]\nScript=FIRST_SCRIPT\nTaskForce=FIRST_TF\n\
             [FALLBACK]\nScript=<NONE>\nTaskForce=NONE\n\
             [ScriptTypes]\n0=FIRST_SCRIPT\n[FIRST_SCRIPT]\n0=2,0\n\
             [TaskForces]\n0=FIRST_TF\n[FIRST_TF]\n0=1,E1\n",
        );
        let registry = TeamAiIniRegistry::from_sources(
            &fixed,
            &IniFile::from_str(""),
            RulePolicy::stock_multiplayer(),
        );
        let mut interner = StringInterner::new();
        let (vm, diagnostics) = TeamScriptVm::from_ini_registry(&registry, &mut interner, &rules);

        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        let first = vm.team_types[&interner.get("FIRST").unwrap()];
        let fallback = vm.team_types[&interner.get("FALLBACK").unwrap()];
        assert_eq!(fallback.script_id, first.script_id);
        assert_eq!(fallback.task_force_id, first.task_force_id);
        assert_eq!(
            vm.script_order()
                .iter()
                .map(|id| interner.resolve(*id))
                .collect::<Vec<_>>(),
            ["FIRST_SCRIPT"]
        );
        assert_eq!(
            vm.task_force_order()
                .iter()
                .map(|id| interner.resolve(*id))
                .collect::<Vec<_>>(),
            ["FIRST_TF"]
        );
        assert!(interner.get("<NONE>").is_none());
        assert!(interner.get("NONE").is_none());
    }

    #[test]
    fn gsi_04_05_team_type_none_attachments_refuse_only_when_registry_is_empty() {
        use crate::rules::ini_parser::IniFile;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\n",
        ))
        .expect("minimal rules");
        let fixed =
            IniFile::from_str("[TeamTypes]\n0=ONLY\n[ONLY]\nScript=NONE\nTaskForce=<NONE>\n");
        let registry = TeamAiIniRegistry::from_sources(
            &fixed,
            &IniFile::from_str(""),
            RulePolicy::stock_multiplayer(),
        );
        let mut interner = StringInterner::new();
        let (vm, diagnostics) = TeamScriptVm::from_ini_registry(&registry, &mut interner, &rules);

        assert_eq!(
            diagnostics,
            [
                TeamAiInstallDiagnostic::MissingTeamTypeScript {
                    team_type_id: "ONLY".to_string(),
                    script_id: "NONE".to_string(),
                    source: TeamAiDefinitionSource::FixedAimd,
                },
                TeamAiInstallDiagnostic::MissingTeamTypeTaskForce {
                    team_type_id: "ONLY".to_string(),
                    task_force_id: "<NONE>".to_string(),
                    source: TeamAiDefinitionSource::FixedAimd,
                },
            ]
        );
        assert!(vm.script_order().is_empty());
        assert!(vm.task_force_order().is_empty());
    }

    #[test]
    #[ignore = "requires JIMAO_RETAIL_AIMD and JIMAO_RETAIL_RULESMD naming extracted retail INIs"]
    fn gsi_04_05_retail_aimd_installs_all_resolved_definitions_without_teams() {
        use crate::rules::ini_parser::IniFile;

        let aimd_path = std::env::var_os("JIMAO_RETAIL_AIMD")
            .expect("set JIMAO_RETAIL_AIMD to extracted retail aimd.ini");
        let rules_path = std::env::var_os("JIMAO_RETAIL_RULESMD")
            .expect("set JIMAO_RETAIL_RULESMD to extracted retail rulesmd.ini");
        let aimd_bytes = std::fs::read(aimd_path).expect("read aimd.ini");
        let rules_bytes = std::fs::read(rules_path).expect("read rulesmd.ini");
        assert_eq!(
            crate::util::sha256::sha256_hex(&aimd_bytes),
            "5df41eaec00a78d0760ef5eecdf27d65ae1cd537309c7eac973318266986f89d"
        );
        assert_eq!(
            crate::util::sha256::sha256_hex(&rules_bytes),
            "3d341ef8a13a4b5ab24af2eef48ac94931ac2bb87d950fe3330a07e2d25672ef"
        );
        let aimd = IniFile::from_bytes(&aimd_bytes).expect("parse aimd.ini");
        let rules_ini = IniFile::from_bytes(&rules_bytes).expect("parse rulesmd.ini");
        let rules = RuleSet::from_ini(&rules_ini).expect("load retail rules");
        let registry = TeamAiIniRegistry::from_sources(
            &aimd,
            &IniFile::from_str(""),
            RulePolicy::stock_multiplayer(),
        );
        let mut interner = StringInterner::new();
        let (vm, diagnostics) = TeamScriptVm::from_ini_registry(&registry, &mut interner, &rules);

        assert!(diagnostics.is_empty(), "{diagnostics:?}");
        assert_eq!(vm.registry_counts(), (132, 88, 163, 165));
        assert_eq!(
            vm.team_type_ini
                .values()
                .filter(|metadata| metadata.autocreate)
                .count(),
            163
        );
        assert_eq!(
            vm.team_types
                .values()
                .filter(|team_type| team_type.is_base_defense)
                .count(),
            12
        );
        let zone_rows = vm
            .team_types
            .keys()
            .map(|id| {
                let team_type = vm.team_type(*id).expect("ordered TeamType");
                format!(
                    "{}\t{}\t{}\t{}\n",
                    interner.resolve(*id),
                    team_type.combined_movement_zone as i8,
                    u8::from(team_type.base_zone_relation_enforced),
                    u8::from(team_type.transport_crossing_required),
                )
            })
            .collect::<String>();
        assert_eq!(zone_rows.lines().count(), 163);
        assert_eq!(
            vm.team_types
                .values()
                .filter(|team_type| !team_type.base_zone_relation_enforced)
                .count(),
            19
        );
        assert_eq!(
            vm.team_types
                .values()
                .filter(|team_type| team_type.transport_crossing_required)
                .count(),
            0
        );
        assert_eq!(
            crate::util::sha256::sha256_hex(zone_rows.as_bytes()),
            "1274426ac3e9ce7adc7d4babab8bd9a04b61519cca02a720b0d0a38cd22da2e1",
            "all stock TeamType post-load zone fields must match the native oracle"
        );
        assert_eq!(
            vm.ai_triggers
                .values()
                .filter(|trigger| { matches!(trigger.owner, Some(TeamAiTriggerOwner::Country(_))) })
                .count(),
            10
        );
        assert_eq!(
            vm.ai_triggers
                .values()
                .filter(|trigger| trigger.object_type.is_some())
                .count(),
            109
        );
        assert_eq!(
            vm.ai_triggers
                .values()
                .filter(|trigger| trigger.secondary_team_type.is_some())
                .count(),
            49
        );
        let anti_nuke = vm
            .ai_trigger(interner.get("0CAD0DCC-G").expect("stock trigger identity"))
            .expect("resolved stock Allied Anti-Nuke trigger");

        assert_eq!(anti_nuke.display_name, "Allied Anti-Nuke 1 ");
        assert_eq!(anti_nuke.owner, Some(TeamAiTriggerOwner::All));
        assert_eq!(anti_nuke.tokens[3], "9");
        assert_eq!(anti_nuke.threshold, 9);
        assert_eq!(anti_nuke.condition, 0);
        assert_eq!(
            anti_nuke.object_type,
            Some(TeamMemberTypeIdentity {
                category: ObjectCategory::Building,
                id: interner.get("NAMISL").unwrap(),
            })
        );
        assert_eq!(&anti_nuke.comparison_mask[..5], &[1, 0, 0, 0, 3]);
        assert_eq!(
            anti_nuke.weights,
            [
                NativeF64Bits::from_bits(70.0_f64.to_bits()),
                NativeF64Bits::from_bits(10.0_f64.to_bits()),
                NativeF64Bits::from_bits(70.0_f64.to_bits()),
            ]
        );
        assert!(anti_nuke.multiplayer);
        assert_eq!(anti_nuke.side, 1);
        assert!(!anti_nuke.storage_flag_d1);
        assert_eq!(anti_nuke.difficulty_enabled, [false, true, true]);
        assert!(vm.teams.is_empty());

        let threshold_rows = vm
            .ai_trigger_order()
            .iter()
            .map(|id| {
                let trigger = vm.ai_trigger(*id).expect("ordered AITrigger");
                format!("{}\t{}\n", interner.resolve(*id), trigger.threshold)
            })
            .collect::<String>();
        assert_eq!(threshold_rows.lines().count(), 165);
        assert_eq!(
            crate::util::sha256::sha256_hex(threshold_rows.as_bytes()),
            "76096bc2d9592ff4c1054c23a38660e74c3860afbc2882db5c6dcc2074da8aad",
            "every game-mode-nonzero retail AITrigger threshold must match the native oracle"
        );

        let zero_mode_registry = TeamAiIniRegistry::from_sources(
            &aimd,
            &IniFile::from_str(""),
            RulePolicy::stock_campaign(),
        );
        let mut zero_mode_interner = StringInterner::new();
        let (zero_mode_vm, zero_mode_diagnostics) =
            TeamScriptVm::from_ini_registry(&zero_mode_registry, &mut zero_mode_interner, &rules);
        assert!(
            zero_mode_diagnostics.is_empty(),
            "{zero_mode_diagnostics:?}"
        );
        let zero_mode_rows = zero_mode_vm
            .ai_trigger_order()
            .iter()
            .map(|id| {
                let trigger = zero_mode_vm.ai_trigger(*id).expect("ordered AITrigger");
                format!(
                    "{}\t{}\n",
                    zero_mode_interner.resolve(*id),
                    trigger.threshold
                )
            })
            .collect::<String>();
        assert_eq!(zero_mode_rows.lines().count(), 165);
        assert_eq!(
            crate::util::sha256::sha256_hex(zero_mode_rows.as_bytes()),
            "3253b17c65d2006bf542c38a811ec68ef2847e588dc1f21165e7070af5d5e1f7",
            "every game-mode-zero retail AITrigger threshold must match the native oracle"
        );
        let mode_sensitive = "0C8C51BC-G";
        assert_eq!(
            zero_mode_vm
                .ai_trigger(zero_mode_interner.get(mode_sensitive).unwrap())
                .unwrap()
                .threshold,
            5
        );
        assert_eq!(
            vm.ai_trigger(interner.get(mode_sensitive).unwrap())
                .unwrap()
                .threshold,
            11
        );
    }
}
