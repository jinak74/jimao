#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum PrerequisiteGroup {
    Power,
    Factory,
    Barracks,
    Radar,
    Tech,
    Proc,
}

impl PrerequisiteGroup {

    pub const ALL: [Self; 6] = [
        Self::Power,
        Self::Factory,
        Self::Barracks,
        Self::Radar,
        Self::Tech,
        Self::Proc,
    ];

    pub const fn token(self) -> &'static str {
        match self {
            Self::Power => "POWER",
            Self::Factory => "FACTORY",
            Self::Barracks => "BARRACKS",
            Self::Radar => "RADAR",
            Self::Tech => "TECH",
            Self::Proc => "PROC",
        }
    }

    pub const fn general_key(self) -> &'static str {
        match self {
            Self::Power => "PrerequisitePower",
            Self::Factory => "PrerequisiteFactory",
            Self::Barracks => "PrerequisiteBarracks",
            Self::Radar => "PrerequisiteRadar",
            Self::Tech => "PrerequisiteTech",
            Self::Proc => "PrerequisiteProc",
        }
    }

    pub const fn index(self) -> usize {
        self as usize
    }

    fn from_token(token: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|group| group.token().eq_ignore_ascii_case(token))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum Prerequisite {
    Group(PrerequisiteGroup),

    Building(i32),

    GenericGroup(u32),
}

impl Prerequisite {

    pub(crate) fn group_index(self) -> Option<usize> {
        match self {
            Self::Group(group) => Some(group.index()),
            Self::GenericGroup(index) => Some(index as usize),
            Self::Building(_) => None,
        }
    }
}

pub(crate) fn parse_prerequisites(
    tokens: Option<Vec<&str>>,
    prior: &[Prerequisite],
    building_index: impl Fn(&str) -> Option<i32>,
    ares: Option<&crate::rules::ares_prerequisites::GenericPrerequisites>,
) -> Vec<Prerequisite> {
    let Some(tokens) = tokens else {
        return prior.to_vec();
    };
    tokens
        .into_iter()
        .filter_map(|token| {

            if let Some(groups) = ares {
                return building_index(token)
                    .map(Prerequisite::Building)
                    .or_else(|| groups.group_entry(token));
            }
            match PrerequisiteGroup::from_token(token) {
                Some(group) => Some(Prerequisite::Group(group)),
                None => building_index(token).map(Prerequisite::Building),
            }
        })
        .collect()
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use serde_json::Value;

    #[test]
    fn stock_way_ignores_generic_definitions_and_keeps_group_precedence() {
        let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
            "[BuildingTypes]\n0=POWER\n1=A\n\
             [VehicleTypes]\n0=UNIT\n\
             [GenericPrerequisites]\ncustom=A\n\
             [UNIT]\nPrerequisite=custom,POWER\n",
        ))
        .unwrap();
        assert_eq!(
            rules.object("UNIT").unwrap().prerequisite,
            [Prerequisite::Group(PrerequisiteGroup::Power)]
        );
    }

    fn code(entry: Prerequisite) -> i64 {
        match entry {
            Prerequisite::Group(group) => -(group.index() as i64) - 1,
            Prerequisite::Building(index) => i64::from(index),
            Prerequisite::GenericGroup(index) => -1 - i64::from(index),
        }
    }

    fn from_code(code: i64) -> Prerequisite {
        if code < 0 {
            Prerequisite::Group(PrerequisiteGroup::ALL[(-code - 1) as usize])
        } else {
            Prerequisite::Building(i32::try_from(code).unwrap())
        }
    }

    #[test]
    fn rules_parse_each_list_against_the_building_registry() {
        use crate::rules::ruleset::RuleSet;
        use Prerequisite::{Building, Group};
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[BuildingTypes]\n0=GAPOWR\n1=GAWEAP\n2=NAMED\n\
             [VehicleTypes]\n0=MTNK\n\
             [General]\nPrerequisitePower=gapowr,POWER,NOPE\nPrerequisiteFactory=GAWEAP\n\
             [GAPOWR]\nStrength=750\n[GAWEAP]\nStrength=1000\n\
             [MTNK]\nPrerequisite=gaweap,Proc,NOPE,NAMED\nPrerequisiteOverride=GAPOWR\n",
        ))
        .unwrap();
        let mtnk = rules.object("MTNK").unwrap();
        assert_eq!(
            mtnk.prerequisite,
            [Building(1), Group(PrerequisiteGroup::Proc), Building(2)]
        );
        assert_eq!(mtnk.prerequisite_override, [Building(0)]);
        assert_eq!(
            rules.prerequisite_list(PrerequisiteGroup::Power),
            [Building(0), Group(PrerequisiteGroup::Power)]
        );
        assert_eq!(
            rules.prerequisite_list(PrerequisiteGroup::Factory),
            [Building(1)]
        );
        assert!(rules.prerequisite_list(PrerequisiteGroup::Tech).is_empty());
    }

    #[test]
    fn each_rules_pass_parses_the_lists_again() {
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        use crate::rules::ruleset::RuleSet;
        use Prerequisite::Building;
        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[BuildingTypes]\n0=GAPOWR\n1=GAWEAP\n\
             [VehicleTypes]\n0=MTNK\n1=AMCV\n\
             [General]\nPrerequisitePower=GAPOWR\nPrerequisiteFactory=GAWEAP\n\
             PrerequisiteTech=GAPOWR\n\
             [GAPOWR]\nStrength=750\n[GAWEAP]\nStrength=1000\n\
             [MTNK]\nPrerequisite=GAWEAP\n[AMCV]\nStrength=1000\n",
        ));
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str(
                "[General]\nPrerequisitePower=,,,\nPrerequisiteFactory=NOPE\n\
                 [GAWEAP]\nPrerequisite=NEWB,GAPOWR\n\
                 [MTNK]\nStrength=400\n[AMCV]\nDeploysInto=NEWB\n",
            ),
        );
        let rules = RuleSet::from_rules_layers(&layers).unwrap();
        assert!(rules.prerequisite_list(PrerequisiteGroup::Power).is_empty());
        assert!(
            rules
                .prerequisite_list(PrerequisiteGroup::Factory)
                .is_empty()
        );
        assert_eq!(
            rules.prerequisite_list(PrerequisiteGroup::Tech),
            [Building(0)]
        );
        assert_eq!(rules.object("MTNK").unwrap().prerequisite, [Building(1)]);
        assert_eq!(rules.building_type_index("NEWB"), Some(2));
        assert_eq!(rules.object("GAWEAP").unwrap().prerequisite, [Building(0)]);
    }

}
