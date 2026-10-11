use std::collections::BTreeMap;

use crate::assets::asset_manager::AssetManager;
use crate::rules::ini_parser::{IniFile, IniSection, is_native_none_type_name};
use crate::rules::ini_value::{
    crt_atoi, parse_leading_f64, scan_decimal_i32, strtrim_ascii, truncate_native_bytes,
};
use crate::rules::rule_policy::RulePolicy;
use crate::util::native_x87::NativeF64Bits;

const SCRIPT_ACTION_CAPACITY: usize = 50;
const TASK_FORCE_CAPACITY: usize = 6;
const NUMBERED_KEYS: [&str; SCRIPT_ACTION_CAPACITY] = [
    "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
    "17", "18", "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29", "30", "31",
    "32", "33", "34", "35", "36", "37", "38", "39", "40", "41", "42", "43", "44", "45", "46",
    "47", "48", "49",
];
const AI_TRIGGER_TOKEN_COUNT: usize = 18;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum TeamAiDefinitionSource {
    FixedAimd,
    Scenario,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScriptActionIni {
    pub action_id: i32,
    pub argument: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptTypeIni {
    pub id: String,
    pub actions: Vec<ScriptActionIni>,
    pub source: TeamAiDefinitionSource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskForceEntryIni {
    pub count: i32,
    pub member_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskForceIni {
    pub id: String,
    pub group: i32,
    pub entries: Vec<TaskForceEntryIni>,
    pub source: TeamAiDefinitionSource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamTypeIni {
    pub id: String,
    fields: IniSection,

    physical_read_fields: IniSection,
    pub source: TeamAiDefinitionSource,
}

impl TeamTypeIni {

    pub fn section(&self) -> &IniSection {
        &self.fields
    }

    pub(crate) fn physical_read_section(&self) -> &IniSection {
        &self.physical_read_fields
    }

    fn overlay(&mut self, section: &IniSection, source: TeamAiDefinitionSource) {

        self.fields.overlay_rules_pass(section);
        self.physical_read_fields = section.clone();
        self.source = source;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiTriggerOwnerIni {
    All,
    Country(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiTriggerTypeIni {
    pub id: String,
    pub tokens: [String; AI_TRIGGER_TOKEN_COUNT],
    pub display_name: String,
    pub primary_team_type: Option<String>,
    pub owner: AiTriggerOwnerIni,
    pub condition: i32,
    pub object_type: Option<String>,
    pub comparison_mask: [u8; 32],

    pub weights: [NativeF64Bits; 3],

    pub multiplayer: bool,

    pub side: i32,
    pub storage_flag_d1: bool,
    pub secondary_team_type: Option<String>,

    pub difficulty_enabled: [bool; 3],
    pub enabled: bool,
    pub source: TeamAiDefinitionSource,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TeamAiIniDiagnostic {
    MissingDefinitionSection {
        registry: &'static str,
        id: String,
        source: TeamAiDefinitionSource,
    },
    MalformedScriptAction {
        script_id: String,
        key: usize,
        value: String,
        source: TeamAiDefinitionSource,
    },
    MalformedTaskForceEntry {
        task_force_id: String,
        key: usize,
        value: String,
        source: TeamAiDefinitionSource,
    },
    MalformedAiTrigger {
        trigger_id: String,
        token_count: usize,
        source: TeamAiDefinitionSource,
    },
    MalformedAiTriggerComparison {
        trigger_id: String,
        value: String,
        source: TeamAiDefinitionSource,
    },
    UnknownAiTriggerEnable {
        trigger_id: String,
    },
}

impl TeamAiIniDiagnostic {
    fn source(&self) -> TeamAiDefinitionSource {
        match self {
            Self::MissingDefinitionSection { source, .. }
            | Self::MalformedScriptAction { source, .. }
            | Self::MalformedTaskForceEntry { source, .. }
            | Self::MalformedAiTrigger { source, .. }
            | Self::MalformedAiTriggerComparison { source, .. } => *source,
            Self::UnknownAiTriggerEnable { .. } => TeamAiDefinitionSource::Scenario,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TeamAiRegistryCounts {
    pub team_types: usize,
    pub scripts: usize,
    pub task_forces: usize,
    pub ai_triggers: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct FixedTeamAiDefinitions {
    team_types: Vec<TeamTypeIni>,
    scripts: Vec<ScriptTypeIni>,
    task_forces: Vec<TaskForceIni>,
    ai_triggers: Vec<AiTriggerTypeIni>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TeamTypeReadTransaction {
    id: String,
    definition: Option<TeamTypeIni>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TeamAiIniRegistry {
    pub team_types: Vec<TeamTypeIni>,
    pub scripts: Vec<ScriptTypeIni>,
    pub task_forces: Vec<TaskForceIni>,
    pub ai_triggers: Vec<AiTriggerTypeIni>,
    pub diagnostics: Vec<TeamAiIniDiagnostic>,
    pub fixed_counts: TeamAiRegistryCounts,
    fixed_definitions: FixedTeamAiDefinitions,
    team_type_read_transactions: Vec<TeamTypeReadTransaction>,
    fixed_team_type_read_count: usize,
    uses_house_team_rules: bool,
    fixed_source_digest: [u8; 32],
}

impl TeamAiIniRegistry {

    pub fn load_retail(
        assets: &AssetManager,
        scenario: &IniFile,
        rule_policy: RulePolicy,
    ) -> Result<Self, String> {
        Self::load_for_match(
            assets,
            scenario,
            rule_policy,
            crate::rules::retail_sources::AiFile::GameFolder,
        )
    }

    pub fn load_for_match(
        assets: &AssetManager,
        scenario: &IniFile,
        rule_policy: RulePolicy,
        file: crate::rules::retail_sources::AiFile,
    ) -> Result<Self, String> {
        let name = assets.ini_roots().ai();
        let mut fixed = crate::rules::retail_sources::select_ai_ini(assets, file)?;

        fixed.remove_digest_for_checked_load();
        let registry = Self::from_sources(&fixed, scenario, rule_policy);

        if !registry.fixed_source_has_every_registry() {
            return Err(format!(
                "selected AI root {name} failed structural validation: fixed_counts={:?}, diagnostics={:?}",
                registry.fixed_counts, registry.diagnostics
            ));
        }
        for diagnostic in &registry.diagnostics {
            log::warn!("Team AI INI diagnostic: {diagnostic:?}");
        }
        Ok(registry)
    }

    pub fn from_sources(fixed_aimd: &IniFile, scenario: &IniFile, rule_policy: RulePolicy) -> Self {
        let mut registry = Self {
            uses_house_team_rules: rule_policy.uses_house_team_rules(),
            fixed_source_digest: fixed_aimd.source_order_digest(),
            ..Self::default()
        };

        registry.read_team_types(fixed_aimd, TeamAiDefinitionSource::FixedAimd);
        registry.fixed_counts.team_types = registry.team_types.len();
        registry.fixed_definitions.team_types = registry.team_types.clone();
        registry.fixed_team_type_read_count = registry.team_type_read_transactions.len();
        registry.read_team_types(scenario, TeamAiDefinitionSource::Scenario);

        registry.read_scripts(fixed_aimd, TeamAiDefinitionSource::FixedAimd);
        registry.fixed_counts.scripts = registry.scripts.len();
        registry.fixed_definitions.scripts = registry.scripts.clone();
        registry.read_scripts(scenario, TeamAiDefinitionSource::Scenario);

        registry.read_task_forces(fixed_aimd, TeamAiDefinitionSource::FixedAimd);
        registry.fixed_counts.task_forces = registry.task_forces.len();
        registry.fixed_definitions.task_forces = registry.task_forces.clone();
        registry.read_task_forces(scenario, TeamAiDefinitionSource::Scenario);

        registry.read_ai_triggers(fixed_aimd, TeamAiDefinitionSource::FixedAimd);
        registry.fixed_counts.ai_triggers = registry.ai_triggers.len();
        registry.fixed_definitions.ai_triggers = registry.ai_triggers.clone();
        registry.read_ai_triggers(scenario, TeamAiDefinitionSource::Scenario);
        registry.read_ai_trigger_enables(scenario, registry.uses_house_team_rules);

        registry
    }

    pub(crate) fn fixed_source_digest(&self) -> [u8; 32] {
        self.fixed_source_digest
    }

    pub fn fixed_source_has_every_registry(&self) -> bool {
        self.fixed_counts.team_types > 0
            && self.fixed_counts.scripts > 0
            && self.fixed_counts.task_forces > 0
            && self.fixed_counts.ai_triggers > 0
    }

    pub fn fixed_source_is_complete(&self) -> bool {
        self.fixed_source_has_every_registry()
            && !self
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.source() == TeamAiDefinitionSource::FixedAimd)
    }

    pub fn script_anim_class_roots(&self, rules: &crate::rules::ruleset::RuleSet) -> Vec<String> {
        self.scripts
            .iter()
            .flat_map(|script| &script.actions)
            .filter(|action| action.action_id == 51)
            .filter_map(|action| rules.anim_type_runtime_key_by_index(action.argument & 0xffff))
            .map(std::borrow::Cow::into_owned)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    }

    pub(crate) fn fixed_resolution_view(&self) -> Self {
        Self {
            team_types: self.fixed_definitions.team_types.clone(),
            scripts: self.fixed_definitions.scripts.clone(),
            task_forces: self.fixed_definitions.task_forces.clone(),
            ai_triggers: self.fixed_definitions.ai_triggers.clone(),
            diagnostics: Vec::new(),
            fixed_counts: self.fixed_counts,
            fixed_definitions: self.fixed_definitions.clone(),
            team_type_read_transactions: self.team_type_read_transactions
                [..self.fixed_team_type_read_count]
                .to_vec(),
            fixed_team_type_read_count: self.fixed_team_type_read_count,
            uses_house_team_rules: self.uses_house_team_rules,
            fixed_source_digest: self.fixed_source_digest,
        }
    }

    pub(crate) const fn uses_house_team_rules(&self) -> bool {
        self.uses_house_team_rules
    }

    pub(crate) fn team_type_read_sequence(&self) -> impl Iterator<Item = &TeamTypeIni> {
        self.team_type_read_transactions
            .iter()
            .filter_map(|read| read.definition.as_ref())
    }

    pub(crate) fn team_type_registration_sequence(
        &self,
    ) -> impl Iterator<Item = (&str, Option<&TeamTypeIni>)> {
        self.team_type_read_transactions
            .iter()
            .map(|read| (read.id.as_str(), read.definition.as_ref()))
    }

    pub(crate) fn team_type_name(&self, stored_id: &str) -> String {
        self.team_types
            .iter()
            .find(|team| team.id.eq_ignore_ascii_case(stored_id))
            .map_or_else(
                || stored_id.to_owned(),
                |team| team.section().read_string("Name", stored_id, 49),
            )
    }

    fn read_team_types(&mut self, ini: &IniFile, source: TeamAiDefinitionSource) {
        let Some(list) = ini.section("TeamTypes") else {
            return;
        };
        let mut index = identity_index(self.team_types.iter().map(|entry| entry.id.as_str()));

        for key in list.keys() {
            let Some(id) = list
                .read_name(key, 0x20)
                .filter(|id| !is_native_none_type_name(id))
            else {
                continue;
            };

            let stored_id = self
                .team_type_read_transactions
                .iter()
                .map(|read| truncate_native_bytes(&read.id, 24))
                .find(|stored| stored.eq_ignore_ascii_case(id))
                .unwrap_or_else(|| truncate_native_bytes(id, 24))
                .to_owned();
            let Some(section) = ini.section(&stored_id) else {
                self.team_type_read_transactions
                    .push(TeamTypeReadTransaction {
                        id: id.to_string(),
                        definition: None,
                    });
                self.diagnostics
                    .push(TeamAiIniDiagnostic::MissingDefinitionSection {
                        registry: "TeamTypes",
                        id: id.to_string(),
                        source,
                    });
                continue;
            };
            let identity = canonical_identity(&stored_id);
            let position = if let Some(position) = index.get(&identity).copied() {
                self.team_types[position].overlay(section, source);
                position
            } else {
                let mut definition = TeamTypeIni {
                    id: stored_id.clone(),
                    fields: IniSection::new(stored_id.clone()),
                    physical_read_fields: IniSection::new(stored_id),
                    source,
                };
                definition.overlay(section, source);
                let position = self.team_types.len();
                index.insert(identity, position);
                self.team_types.push(definition);
                position
            };
            self.team_type_read_transactions
                .push(TeamTypeReadTransaction {
                    id: id.to_string(),
                    definition: Some(self.team_types[position].clone()),
                });
        }
    }

    fn read_scripts(&mut self, ini: &IniFile, source: TeamAiDefinitionSource) {
        let Some(list) = ini.section("ScriptTypes") else {
            return;
        };
        let mut index = identity_index(self.scripts.iter().map(|entry| entry.id.as_str()));

        for key in list.keys() {
            let Some(id) = list
                .read_name(key, 0x18)
                .filter(|id| !is_native_none_type_name(id))
            else {
                continue;
            };
            let Some(section) = ini.section(id) else {
                self.diagnostics
                    .push(TeamAiIniDiagnostic::MissingDefinitionSection {
                        registry: "ScriptTypes",
                        id: id.to_string(),
                        source,
                    });
                continue;
            };

            let mut actions = Vec::with_capacity(SCRIPT_ACTION_CAPACITY);
            for key in 0..SCRIPT_ACTION_CAPACITY {
                let name = NUMBERED_KEYS[key];
                let Some(value) = section.read_name(name, 0x80) else {
                    continue;
                };
                let Some([action_id, argument]) = section.read_int_fields_complete(&name, 0x80)
                else {
                    self.diagnostics
                        .push(TeamAiIniDiagnostic::MalformedScriptAction {
                            script_id: id.to_string(),
                            key,
                            value: value.to_string(),
                            source,
                        });
                    continue;
                };
                actions.push(ScriptActionIni {
                    action_id,
                    argument,
                });
            }
            let definition = ScriptTypeIni {
                id: id.to_string(),
                actions,
                source,
            };
            upsert_ordered(&mut self.scripts, &mut index, definition, |entry| &entry.id);
        }
    }

    fn read_task_forces(&mut self, ini: &IniFile, source: TeamAiDefinitionSource) {
        let Some(list) = ini.section("TaskForces") else {
            return;
        };
        let mut index = identity_index(self.task_forces.iter().map(|entry| entry.id.as_str()));

        for key in list.keys() {
            let Some(id) = list
                .read_name(key, 0x18)
                .filter(|id| !is_native_none_type_name(id))
            else {
                continue;
            };
            let Some(section) = ini.section(id) else {
                self.diagnostics
                    .push(TeamAiIniDiagnostic::MissingDefinitionSection {
                        registry: "TaskForces",
                        id: id.to_string(),
                        source,
                    });
                continue;
            };

            let mut entries = Vec::with_capacity(TASK_FORCE_CAPACITY);
            for key in 0..TASK_FORCE_CAPACITY {
                let Some(value) = section.read_name(NUMBERED_KEYS[key], 0x80) else {
                    continue;
                };
                let Some((count, member_type)) = scan_count_and_word(value) else {
                    self.diagnostics
                        .push(TeamAiIniDiagnostic::MalformedTaskForceEntry {
                            task_force_id: id.to_string(),
                            key,
                            value: value.to_string(),
                            source,
                        });
                    continue;
                };
                if !valid_identity(member_type) {
                    self.diagnostics
                        .push(TeamAiIniDiagnostic::MalformedTaskForceEntry {
                            task_force_id: id.to_string(),
                            key,
                            value: value.to_string(),
                            source,
                        });
                    continue;
                }
                entries.push(TaskForceEntryIni {
                    count,
                    member_type: member_type.to_string(),
                });
            }

            let group_default = index
                .get(&canonical_identity(id))
                .map_or(-1, |&position| self.task_forces[position].group);
            let definition = TaskForceIni {
                id: id.to_string(),
                group: section.read_int("Group", group_default),
                entries,
                source,
            };
            upsert_ordered(&mut self.task_forces, &mut index, definition, |entry| {
                &entry.id
            });
        }
    }

    fn read_ai_triggers(&mut self, ini: &IniFile, source: TeamAiDefinitionSource) {
        let Some(section) = ini.section("AITriggerTypes") else {
            return;
        };
        let mut index = identity_index(self.ai_triggers.iter().map(|entry| entry.id.as_str()));

        for id in section.keys().filter(|id| valid_identity(id)) {
            let Some(tokens) = section.read_list(id, 0x200) else {
                continue;
            };
            let token_count = tokens.len();
            let Ok(tokens) = <[&str; AI_TRIGGER_TOKEN_COUNT]>::try_from(tokens) else {
                self.diagnostics
                    .push(TeamAiIniDiagnostic::MalformedAiTrigger {
                        trigger_id: id.to_string(),
                        token_count,
                        source,
                    });
                continue;
            };
            let tokens = tokens.map(str::to_string);
            let Some(comparison_mask) = parse_ai_trigger_comparison(&tokens[6]) else {
                self.diagnostics
                    .push(TeamAiIniDiagnostic::MalformedAiTriggerComparison {
                        trigger_id: id.to_string(),
                        value: tokens[6].clone(),
                        source,
                    });
                continue;
            };
            let identity = canonical_identity(id);
            let enabled = index
                .get(&identity)
                .map_or(source == TeamAiDefinitionSource::FixedAimd, |position| {
                    self.ai_triggers[*position].enabled
                });
            let definition = AiTriggerTypeIni {
                id: id.to_string(),
                display_name: tokens[0].clone(),
                primary_team_type: ai_trigger_team_reference(&tokens[1]),
                owner: if tokens[2].eq_ignore_ascii_case("<all>") {
                    AiTriggerOwnerIni::All
                } else {
                    AiTriggerOwnerIni::Country(tokens[2].clone())
                },
                condition: crt_atoi(&tokens[4]),
                object_type: optional_reference(&tokens[5]),
                comparison_mask,
                weights: [
                    ai_trigger_weight(&tokens[7]),
                    ai_trigger_weight(&tokens[8]),
                    ai_trigger_weight(&tokens[9]),
                ],

                multiplayer: crt_atoi(&tokens[10]) != 0,
                side: crt_atoi(&tokens[12]),
                storage_flag_d1: crt_atoi(&tokens[13]) != 0,
                secondary_team_type: ai_trigger_team_reference(&tokens[14]),
                difficulty_enabled: [
                    crt_atoi(&tokens[15]) != 0,
                    crt_atoi(&tokens[16]) != 0,
                    crt_atoi(&tokens[17]) != 0,
                ],
                tokens,
                enabled,
                source,
            };
            if let Some(position) = index.get(&identity).copied() {
                self.ai_triggers[position] = definition;
            } else {
                index.insert(identity, self.ai_triggers.len());
                self.ai_triggers.push(definition);
            }
        }
    }

    fn read_ai_trigger_enables(&mut self, scenario: &IniFile, force_enabled: bool) {
        let Some(section) = scenario.section("AITriggerTypesEnable") else {
            return;
        };
        let index = identity_index(self.ai_triggers.iter().map(|entry| entry.id.as_str()));
        for id in section.keys() {
            let Some(position) = index.get(&canonical_identity(id)).copied() else {
                self.diagnostics
                    .push(TeamAiIniDiagnostic::UnknownAiTriggerEnable {
                        trigger_id: id.to_string(),
                    });
                continue;
            };

            self.ai_triggers[position].enabled = section.read_bool(id, false) || force_enabled;
        }
    }
}

fn valid_identity(id: &str) -> bool {
    let id = id.trim();
    !id.is_empty() && !id.starts_with('<')
}

fn optional_reference(raw: &str) -> Option<String> {
    valid_identity(raw).then(|| raw.trim().to_string())
}

fn ai_trigger_team_reference(raw: &str) -> Option<String> {
    let name = strtrim_ascii(truncate_native_bytes(raw, 23));
    (!name.eq_ignore_ascii_case("<none>")).then(|| name.to_string())
}

fn parse_ai_trigger_comparison(raw: &str) -> Option<[u8; 32]> {
    let bytes = raw.trim().as_bytes();
    if bytes.len() != 64 {
        return None;
    }

    let mut decoded = [0_u8; 32];
    for (index, slot) in decoded.iter_mut().enumerate() {
        let high = hex_nibble(bytes[index * 2])?;
        let low = hex_nibble(bytes[index * 2 + 1])?;
        *slot = (high << 4) | low;
    }
    Some(decoded)
}

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn canonical_identity(id: &str) -> String {
    id.trim().to_ascii_uppercase()
}

fn identity_index<'a>(ids: impl Iterator<Item = &'a str>) -> BTreeMap<String, usize> {
    ids.enumerate()
        .map(|(position, id)| (canonical_identity(id), position))
        .collect()
}

fn upsert_ordered<T>(
    entries: &mut Vec<T>,
    index: &mut BTreeMap<String, usize>,
    definition: T,
    id: impl Fn(&T) -> &str,
) {
    let identity = canonical_identity(id(&definition));
    if let Some(position) = index.get(&identity).copied() {
        entries[position] = definition;
    } else {
        index.insert(identity, entries.len());
        entries.push(definition);
    }
}

fn ai_trigger_weight(token: &str) -> NativeF64Bits {
    use crate::util::native_x87::X87Chop53;
    let parsed = NativeF64Bits::from_bits(parse_leading_f64(token).to_bits());
    let whole = X87Chop53::load_f64(parsed).map_or(0, X87Chop53::ftol_i32_low_masked) as u32;
    NativeF64Bits::from_bits(f64::from(whole).to_bits())
}

fn scan_count_and_word(value: &str) -> Option<(i32, &str)> {
    let mut bytes = value.as_bytes();
    let count = scan_decimal_i32(&mut bytes)?;
    let rest = bytes.strip_prefix(b",")?;
    let rest = &value[value.len() - rest.len()..];
    let is_space = |c: char| matches!(c, '\t'..='\r' | ' ');
    let word = rest
        .trim_start_matches(is_space)
        .split(is_space)
        .next()
        .filter(|word| !word.is_empty())?;
    Some((count, word))
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;

    fn eighteen_tokens(name: &str, primary: &str) -> String {
        let comparison = "00".repeat(32);
        [
            name,
            primary,
            "<all>",
            "2",
            "4",
            "<none>",
            comparison.as_str(),
            "40.0",
            "10.0",
            "40.0",
            "1",
            "0",
            "1",
            "0",
            "<none>",
            "1",
            "1",
            "1",
        ]
        .join(",")
    }

    fn complete_fixed_aimd() -> IniFile {
        IniFile::from_str(&format!(
            "[TeamTypes]\n0=TEAM\n[TEAM]\nScript=SCRIPT\nTaskForce=FORCE\n\
             [ScriptTypes]\n0=SCRIPT\n[SCRIPT]\n0=2,0\n\
             [TaskForces]\n0=FORCE\n[FORCE]\n0=1,E1\nGroup=-1\n\
             [AITriggerTypes]\nTRIGGER={}\n",
            eighteen_tokens("Trigger", "TEAM")
        ))
    }

    #[test]
    fn ai_team_buffers_cut_before_native_strtrim() {
        let row = eighteen_tokens("Team buffers", "  ABCDEFGHIJKLMNOPQRSTUsuffix")
            .replace(",<none>,1,1,1", ",  x  ,1,1,1");
        let fixed = IniFile::from_str(&format!("[AITriggerTypes]\nA={row}\n"));
        let loaded = TeamAiIniRegistry::from_sources(
            &fixed,
            &IniFile::from_str(""),
            RulePolicy::stock_multiplayer(),
        );
        let trigger = &loaded.ai_triggers[0];

        assert_eq!(
            trigger.primary_team_type.as_deref(),
            Some("ABCDEFGHIJKLMNOPQRSTU"),
            "the 23-byte buffer includes leading spaces before strtrim"
        );
        assert_eq!(
            trigger.secondary_team_type.as_deref(),
            Some("x "),
            "native strtrim retains this trailing space after shifting"
        );
        assert_eq!(trigger.tokens[1], "  ABCDEFGHIJKLMNOPQRSTUsuffix");
        assert_eq!(trigger.tokens[14], "  x  ");
    }

    #[test]
    fn ai_team_buffers_preserve_non_ascii_spaces_and_other_angle_names() {
        let row = eighteen_tokens("Team names", "<team>")
            .replace(",<none>,1,1,1", ",\u{a0}TEAM\u{a0},1,1,1");
        let fixed = IniFile::from_str(&format!("[AITriggerTypes]\nA={row}\n"));
        let loaded = TeamAiIniRegistry::from_sources(
            &fixed,
            &IniFile::from_str(""),
            RulePolicy::stock_multiplayer(),
        );
        let trigger = &loaded.ai_triggers[0];

        assert_eq!(trigger.primary_team_type.as_deref(), Some("<team>"));
        assert_eq!(
            trigger.secondary_team_type.as_deref(),
            Some("\u{a0}TEAM\u{a0}")
        );
    }

    #[test]
    fn complete_fixed_source_requires_all_four_nonempty_clean_registries() {
        let loaded = TeamAiIniRegistry::from_sources(
            &complete_fixed_aimd(),
            &IniFile::from_str(""),
            RulePolicy::stock_campaign(),
        );

        assert_eq!(
            loaded.fixed_counts,
            TeamAiRegistryCounts {
                team_types: 1,
                scripts: 1,
                task_forces: 1,
                ai_triggers: 1,
            }
        );
        assert!(loaded.fixed_source_is_complete());
        assert!(loaded.diagnostics.is_empty());
    }

    #[test]
    fn scenario_cannot_repair_refused_fixed_definitions() {
        let fixed = IniFile::from_str(&format!(
            "[TeamTypes]\n0=GOOD_TEAM\n1=MISSING_TEAM\n\
             [GOOD_TEAM]\nScript=GOOD_SCRIPT\nTaskForce=GOOD_FORCE\n\
             [ScriptTypes]\n0=GOOD_SCRIPT\n1=BAD_SCRIPT\n\
             [GOOD_SCRIPT]\n0=2,0\n[BAD_SCRIPT]\n0=missing-comma\n\
             [TaskForces]\n0=GOOD_FORCE\n1=BAD_FORCE\n\
             [GOOD_FORCE]\n0=1,E1\n[BAD_FORCE]\n0=missing-comma\n\
             [AITriggerTypes]\nGOOD={}\nBAD=a,b,c\n",
            eighteen_tokens("Good", "GOOD_TEAM")
        ));
        let scenario = IniFile::from_str(&format!(
            "[TeamTypes]\n0=MISSING_TEAM\n\
             [MISSING_TEAM]\nScript=BAD_SCRIPT\nTaskForce=BAD_FORCE\n\
             [ScriptTypes]\n0=BAD_SCRIPT\n[BAD_SCRIPT]\n0=2,0\n\
             [TaskForces]\n0=BAD_FORCE\n[BAD_FORCE]\n0=1,E2\n\
             [AITriggerTypes]\nBAD={}\n",
            eighteen_tokens("Repaired", "MISSING_TEAM")
        ));

        let loaded =
            TeamAiIniRegistry::from_sources(&fixed, &scenario, RulePolicy::stock_campaign());

        assert_eq!(loaded.team_types.len(), 2);
        assert_eq!(loaded.scripts.len(), 2);
        assert_eq!(loaded.task_forces.len(), 2);
        assert_eq!(loaded.ai_triggers.len(), 2);
        assert!(!loaded.fixed_source_is_complete());
        assert!(
            loaded.fixed_source_has_every_registry(),
            "a diagnosed fixed definition does not refuse the AI root"
        );
        assert_eq!(
            loaded
                .diagnostics
                .iter()
                .filter(|diagnostic| { diagnostic.source() == TeamAiDefinitionSource::FixedAimd })
                .count(),
            4
        );
    }

    #[test]
    fn refused_scenario_definition_does_not_invalidate_clean_fixed_source() {
        let scenario = IniFile::from_str("[ScriptTypes]\n0=MISSING_MAP_SCRIPT\n");
        let loaded = TeamAiIniRegistry::from_sources(
            &complete_fixed_aimd(),
            &scenario,
            RulePolicy::stock_campaign(),
        );

        assert!(loaded.fixed_source_is_complete());
        assert_eq!(
            loaded.diagnostics,
            vec![TeamAiIniDiagnostic::MissingDefinitionSection {
                registry: "ScriptTypes",
                id: "MISSING_MAP_SCRIPT".to_string(),
                source: TeamAiDefinitionSource::Scenario,
            }]
        );
    }

    #[test]
    fn fixed_then_map_reuses_identity_in_place_and_appends_new_ids() {
        let fixed = IniFile::from_str(&format!(
            "[TeamTypes]\n0=FIRST\n1=SECOND\n\
             [FIRST]\nPriority=5\nAutocreate=yes\nScript=S1\nTaskForce=T1\n\
             [SECOND]\nPriority=7\nScript=S1\nTaskForce=T1\n\
             [ScriptTypes]\n0=S1\n[S1]\n0=2,0\n2=6,3\n\
             [TaskForces]\n0=T1\n[T1]\n0=1,E1\nGroup=3\n\
             [AITriggerTypes]\nA={}\n",
            eighteen_tokens("Fixed", "FIRST")
        ));
        let map = IniFile::from_str(&format!(
            "[TeamTypes]\n0=THIRD\n1=first\n\
             [THIRD]\nPriority=9\nScript=S1\nTaskForce=T1\n\
             [FIRST]\nPriority=20\n\
             [ScriptTypes]\n0=S1\n1=S2\n[S1]\n4=49,0\n[S2]\n0=2,0\n\
             [TaskForces]\n0=T1\n1=T2\n[T1]\n0=2,E1\n6=9,IGNORED\n[T2]\n0=1,E2\n\
             [AITriggerTypes]\nA={}\nB={}\n[AITriggerTypesEnable]\nA=no\nB=yes\n",
            eighteen_tokens("Map override", "FIRST"),
            eighteen_tokens("Map append", "THIRD")
        ));

        let loaded = TeamAiIniRegistry::from_sources(&fixed, &map, RulePolicy::stock_campaign());

        assert_eq!(
            loaded
                .team_types
                .iter()
                .map(|entry| entry.id.to_ascii_uppercase())
                .collect::<Vec<_>>(),
            ["FIRST", "SECOND", "THIRD"]
        );
        assert_eq!(
            loaded
                .team_type_read_sequence()
                .map(|entry| entry.id.to_ascii_uppercase())
                .collect::<Vec<_>>(),
            ["FIRST", "SECOND", "THIRD", "FIRST"],
            "the map read pass keeps source order even when merged identity order differs"
        );
        assert_eq!(
            loaded
                .team_type_read_sequence()
                .map(|entry| entry.section().read_int("Priority", 7))
                .collect::<Vec<_>>(),
            [5, 7, 9, 20],
            "each replay transaction retains the current-field state at that read"
        );
        assert_eq!(loaded.team_types[0].section().read_int("Priority", 7), 20);
        assert!(
            loaded.team_types[0]
                .section()
                .read_bool("Autocreate", false)
        );
        assert_eq!(
            loaded.scripts[0].actions,
            vec![ScriptActionIni {
                action_id: 49,
                argument: 0
            }]
        );
        assert_eq!(loaded.task_forces[0].entries.len(), 1);
        assert_eq!(loaded.task_forces[0].entries[0].count, 2);
        assert_eq!(
            loaded.task_forces[0].group, 3,
            "omitted map Group retains the fixed value"
        );
        assert_eq!(
            loaded.task_forces[1].group, -1,
            "a new TaskForce starts ungrouped"
        );
        assert_eq!(loaded.ai_triggers.len(), 2);
        assert!(!loaded.ai_triggers[0].enabled);
        assert!(loaded.ai_triggers[1].enabled);
        let trigger = &loaded.ai_triggers[0];
        assert_eq!(trigger.display_name, "Map override");
        assert_eq!(trigger.primary_team_type.as_deref(), Some("FIRST"));
        assert_eq!(trigger.owner, AiTriggerOwnerIni::All);
        assert_eq!(trigger.tokens[3], "2");
        assert_eq!(trigger.condition, 4);
        assert_eq!(trigger.object_type, None);
        assert_eq!(trigger.comparison_mask, [0; 32]);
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
        assert_eq!(trigger.secondary_team_type, None);
        assert_eq!(trigger.difficulty_enabled, [true, true, true]);
        assert!(loaded.diagnostics.is_empty());

        let skirmish =
            TeamAiIniRegistry::from_sources(&fixed, &map, RulePolicy::stock_multiplayer());
        assert!(
            skirmish.ai_triggers.iter().all(|trigger| trigger.enabled),
            "listed map enable keys force enabled when g_GameMode is nonzero"
        );

        let policy = RulePolicy::stock_multiplayer().with_uses_house_team_rules(false);
        let skirmish_respecting_authored_enables =
            TeamAiIniRegistry::from_sources(&fixed, &map, policy);
        assert!(!skirmish_respecting_authored_enables.ai_triggers[0].enabled);
        assert!(skirmish_respecting_authored_enables.ai_triggers[1].enabled);
    }

    #[test]
    fn stage_b_05_06_source_override_and_enable_section_defaults_are_exact() {
        let fixed = IniFile::from_str(&format!(
            "[AITriggerTypes]\nFIXED={}\nOVERRIDE={}\n",
            eighteen_tokens("fixed unlisted", "<none>"),
            eighteen_tokens("fixed before override", "<none>")
        ));
        let scenario = IniFile::from_str(&format!(
            "[AITriggerTypes]\nOVERRIDE={}\nMAPNEW={}\nLISTED={}\n\
             [AITriggerTypesEnable]\nLISTED=no\n",
            eighteen_tokens("map override", "<none>"),
            eighteen_tokens("map-new unlisted", "<none>"),
            eighteen_tokens("ordinary listed false", "<none>")
        ));

        let campaign =
            TeamAiIniRegistry::from_sources(&fixed, &scenario, RulePolicy::stock_campaign());
        let by_id = |id: &str| {
            campaign
                .ai_triggers
                .iter()
                .find(|trigger| trigger.id.eq_ignore_ascii_case(id))
                .expect("named AITrigger")
        };
        assert!(by_id("FIXED").enabled, "fixed unlisted rows start enabled");
        assert!(
            by_id("OVERRIDE").enabled,
            "a map override retains the existing fixed identity's enabled byte"
        );
        assert_eq!(by_id("OVERRIDE").source, TeamAiDefinitionSource::Scenario);
        assert!(
            !by_id("MAPNEW").enabled,
            "map-new unlisted rows start disabled"
        );
        assert!(
            !by_id("LISTED").enabled,
            "mode zero honors a listed false value"
        );

        let skirmish =
            TeamAiIniRegistry::from_sources(&fixed, &scenario, RulePolicy::stock_multiplayer());
        assert!(
            skirmish
                .ai_triggers
                .iter()
                .find(|trigger| trigger.id.eq_ignore_ascii_case("LISTED"))
                .unwrap()
                .enabled,
            "ordinary nonzero game modes force every listed row enabled"
        );
        assert!(
            !skirmish
                .ai_triggers
                .iter()
                .find(|trigger| trigger.id.eq_ignore_ascii_case("MAPNEW"))
                .unwrap()
                .enabled,
            "an unlisted map-new row stays disabled in ordinary games"
        );
    }

    #[test]
    fn script_gaps_compact_and_task_forces_stop_after_six_keys() {
        let fixed = IniFile::from_str(
            "[ScriptTypes]\n0=S\n[S]\n0=2,0\n3=-1,9\n49=64,-7\n50=6,2\n\
             [TaskForces]\n0=T\n[T]\n0=-2,E0\n5=3,E5\n6=4,E6\nGroup=-1\n",
        );
        let loaded = TeamAiIniRegistry::from_sources(
            &fixed,
            &IniFile::from_str(""),
            RulePolicy::stock_campaign(),
        );

        assert_eq!(
            loaded.scripts[0].actions,
            vec![
                ScriptActionIni {
                    action_id: 2,
                    argument: 0
                },
                ScriptActionIni {
                    action_id: -1,
                    argument: 9
                },
                ScriptActionIni {
                    action_id: 64,
                    argument: -7
                },
            ]
        );
        assert_eq!(
            loaded.task_forces[0].entries,
            vec![
                TaskForceEntryIni {
                    count: -2,
                    member_type: "E0".to_string()
                },
                TaskForceEntryIni {
                    count: 3,
                    member_type: "E5".to_string()
                },
            ]
        );
    }

    #[test]
    fn malformed_ai_trigger_is_refused_without_padding() {
        let fixed = IniFile::from_str("[AITriggerTypes]\nBAD=a,b,c\n");
        let loaded = TeamAiIniRegistry::from_sources(
            &fixed,
            &IniFile::from_str(""),
            RulePolicy::stock_campaign(),
        );

        assert!(loaded.ai_triggers.is_empty());
        assert_eq!(
            loaded.diagnostics,
            vec![TeamAiIniDiagnostic::MalformedAiTrigger {
                trigger_id: "BAD".to_string(),
                token_count: 3,
                source: TeamAiDefinitionSource::FixedAimd,
            }]
        );
    }

    #[test]
    fn malformed_ai_trigger_comparison_is_a_source_tagged_refusal() {
        let fixed = IniFile::from_str(&format!(
            "[AITriggerTypes]\nBAD={}\n",
            [
                "Bad", "<none>", "<all>", "0", "0", "<none>", "0g", "1", "1", "1", "1", "0", "1",
                "0", "<none>", "1", "1", "1",
            ]
            .join(",")
        ));
        let loaded = TeamAiIniRegistry::from_sources(
            &fixed,
            &IniFile::from_str(""),
            RulePolicy::stock_campaign(),
        );

        assert!(loaded.ai_triggers.is_empty());
        assert_eq!(
            loaded.diagnostics,
            vec![TeamAiIniDiagnostic::MalformedAiTriggerComparison {
                trigger_id: "BAD".to_string(),
                value: "0g".to_string(),
                source: TeamAiDefinitionSource::FixedAimd,
            }]
        );
        assert!(!loaded.fixed_source_is_complete());
    }

    #[test]
    fn sentinel_task_force_member_is_a_source_tagged_refusal() {
        let fixed = IniFile::from_str("[TaskForces]\n0=BAD_FORCE\n[BAD_FORCE]\n0=1,<none>\n");
        let loaded = TeamAiIniRegistry::from_sources(
            &fixed,
            &IniFile::from_str(""),
            RulePolicy::stock_campaign(),
        );

        assert!(loaded.task_forces[0].entries.is_empty());
        assert_eq!(
            loaded.diagnostics,
            vec![TeamAiIniDiagnostic::MalformedTaskForceEntry {
                task_force_id: "BAD_FORCE".to_string(),
                key: 0,
                value: "1,<none>".to_string(),
                source: TeamAiDefinitionSource::FixedAimd,
            }]
        );
        assert!(!loaded.fixed_source_is_complete());
    }

    #[test]
    #[ignore = "requires JIMAO_RETAIL_AIMD pointing at extracted retail aimd.ini"]
    fn retail_aimd_registry_oracle() {
        let path = std::env::var_os("JIMAO_RETAIL_AIMD")
            .expect("set JIMAO_RETAIL_AIMD to extracted retail aimd.ini");
        let bytes = std::fs::read(path).expect("read retail aimd.ini");
        let fixed = IniFile::from_bytes(&bytes).expect("parse retail aimd.ini");
        let loaded = TeamAiIniRegistry::from_sources(
            &fixed,
            &IniFile::from_str(""),
            RulePolicy::stock_campaign(),
        );

        assert!(loaded.diagnostics.is_empty(), "{:?}", loaded.diagnostics);
        assert_eq!(loaded.task_forces.len(), 132);
        assert_eq!(loaded.scripts.len(), 88);
        assert_eq!(loaded.team_types.len(), 163);
        assert_eq!(loaded.ai_triggers.len(), 165);
        assert!(
            loaded
                .ai_triggers
                .iter()
                .all(|trigger| trigger.tokens.len() == 18)
        );
        assert_eq!(
            loaded
                .ai_triggers
                .iter()
                .filter(|trigger| matches!(trigger.owner, AiTriggerOwnerIni::Country(_)))
                .count(),
            10
        );
        assert_eq!(
            loaded
                .ai_triggers
                .iter()
                .filter(|trigger| trigger.object_type.is_some())
                .count(),
            109
        );
        assert_eq!(
            loaded
                .ai_triggers
                .iter()
                .filter(|trigger| trigger.secondary_team_type.is_some())
                .count(),
            49
        );
        let anti_nuke = loaded
            .ai_triggers
            .iter()
            .find(|trigger| trigger.id == "0CAD0DCC-G")
            .expect("stock Allied Anti-Nuke trigger");

        assert_eq!(anti_nuke.display_name, "Allied Anti-Nuke 1 ");
        assert_eq!(anti_nuke.primary_team_type.as_deref(), Some("08DA125C-G"));
        assert_eq!(anti_nuke.owner, AiTriggerOwnerIni::All);
        assert_eq!(anti_nuke.tokens[3], "9");
        assert_eq!(anti_nuke.condition, 0);
        assert_eq!(anti_nuke.object_type.as_deref(), Some("NAMISL"));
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
        assert_eq!(anti_nuke.secondary_team_type.as_deref(), Some("0CB246CC-G"));
        assert_eq!(anti_nuke.difficulty_enabled, [false, true, true]);
        assert_eq!(
            loaded
                .team_types
                .iter()
                .filter(|team| team.section().read_bool("Autocreate", false))
                .count(),
            163
        );
        assert_eq!(
            loaded
                .team_types
                .iter()
                .filter(|team| team.section().read_bool("IsBaseDefense", false))
                .count(),
            12
        );

        let mut priorities = BTreeMap::<i32, usize>::new();
        for team in &loaded.team_types {
            *priorities
                .entry(team.section().read_int("Priority", 7))
                .or_default() += 1;
        }
        assert_eq!(
            priorities,
            BTreeMap::from([
                (5, 89),
                (7, 46),
                (10, 4),
                (12, 1),
                (14, 2),
                (15, 1),
                (20, 2),
                (25, 6),
                (30, 4),
                (50, 8),
            ])
        );
    }
}
