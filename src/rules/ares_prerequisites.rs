use crate::rules::ini_parser::IniFile;
use crate::rules::ini_value::truncate_native_bytes;
use crate::rules::object_type::ObjectCategory;
use crate::rules::prerequisite::parse_prerequisites;
use crate::rules::prerequisite::{Prerequisite, PrerequisiteGroup};

const READ_CAPACITY: usize = 0x800;
const NAME_PAYLOAD_BYTES: usize = 0x1F;

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct PrerequisiteAlternate {
    category: ObjectCategory,
    id: String,
}

impl PrerequisiteAlternate {
    pub(crate) fn category(&self) -> ObjectCategory {
        self.category
    }

    pub(crate) fn id(&self) -> &str {
        &self.id
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct GenericPrerequisite {
    name: String,
    members: Vec<Prerequisite>,
    alternates: Vec<PrerequisiteAlternate>,
}

impl GenericPrerequisite {
    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn members(&self) -> &[Prerequisite] {
        &self.members
    }

    pub(crate) fn alternates(&self) -> &[PrerequisiteAlternate] {
        &self.alternates
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct GenericPrerequisites {
    groups: Vec<GenericPrerequisite>,
}

impl Default for GenericPrerequisites {
    fn default() -> Self {
        Self {
            groups: PrerequisiteGroup::ALL
                .into_iter()
                .map(|group| GenericPrerequisite {
                    name: group.token().to_owned(),
                    members: Vec::new(),
                    alternates: Vec::new(),
                })
                .collect(),
        }
    }
}

impl GenericPrerequisites {
    pub(crate) fn groups(&self) -> &[GenericPrerequisite] {
        &self.groups
    }

    pub(crate) fn group(&self, index: usize) -> Option<&GenericPrerequisite> {
        self.groups.get(index)
    }

    pub(crate) fn group_entry(&self, token: &str) -> Option<Prerequisite> {
        let index = self
            .groups
            .iter()
            .position(|group| group.name.eq_ignore_ascii_case(token))?;
        Some(match PrerequisiteGroup::ALL.get(index) {
            Some(&group) => Prerequisite::Group(group),
            None => Prerequisite::GenericGroup(u32::try_from(index).ok()?),
        })
    }

    pub(crate) fn apply_pass(
        &mut self,
        pass: &IniFile,
        building_index: impl Fn(&str) -> Option<i32>,
        techno: impl Fn(&str) -> Option<(ObjectCategory, String)>,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();
        let custom = pass.section_or_empty("GenericPrerequisites");
        for name in custom.keys() {

            if self.group_entry(name).is_none() {
                self.groups.push(GenericPrerequisite {
                    name: truncate_native_bytes(name, NAME_PAYLOAD_BYTES).to_owned(),
                    members: Vec::new(),
                    alternates: Vec::new(),
                });
            }
        }

        let general = pass.section_or_empty("General");
        for index in 0..self.groups.len() {
            let name = self.groups[index].name.clone();
            let mut general_name = name.to_ascii_lowercase();

            if let Some(first) = general_name.chars().next() {
                let first_upper = first.to_ascii_uppercase();
                general_name.replace_range(..first.len_utf8(), &first_upper.to_string());
            }
            let general_key = format!("Prerequisite{general_name}");
            let alternate_key = format!("{general_key}Alternate");

            let members = parse_prerequisites(
                general.read_list(&general_key, READ_CAPACITY),
                &self.groups[index].members,
                &building_index,
                Some(self),
            );
            let members = parse_prerequisites(
                custom.read_list(&name, READ_CAPACITY),
                &members,
                &building_index,
                Some(self),
            );
            self.groups[index].members = members;

            if let Some(tokens) = general.read_list(&alternate_key, READ_CAPACITY) {
                self.groups[index].alternates = tokens
                    .into_iter()
                    .filter_map(&techno)
                    .map(|(category, id)| PrerequisiteAlternate { category, id })
                    .collect();
            }
        }
    }
}

#[cfg(all(test, tests_rules_a_n))]
#[path = "ares_prerequisites_tests.rs"]
mod tests;
