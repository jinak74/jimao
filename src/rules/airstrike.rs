use crate::rules::ini_parser::IniSection;

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct AirstrikeSettings {
    pub normal_count: i32,
    pub elite_count: i32,
    pub normal_type: Option<String>,
    pub elite_type: Option<String>,

    pub normal_recharge: i32,
    pub elite_recharge: i32,
}

impl AirstrikeSettings {

    pub(crate) fn apply_pass(
        &mut self,
        section: &IniSection,
        mut aircraft: impl FnMut(&str) -> Option<String>,
    ) {
        self.normal_count = section.read_int("AirstrikeTeam", self.normal_count);
        self.elite_count = section.read_int("EliteAirstrikeTeam", self.normal_count);
        let normal = section.read_string("AirstrikeTeamType", "", 0x80);
        if !normal.is_empty() {
            self.normal_type = aircraft(&normal);
        }
        let elite = section.read_string("EliteAirstrikeTeamType", "", 0x80);
        self.elite_type = if elite.is_empty() {
            self.normal_type.clone()
        } else {
            aircraft(&elite)
        };
        self.normal_recharge = section.read_int("AirstrikeRechargeTime", self.normal_recharge);
        self.elite_recharge = section.read_int("EliteAirstrikeRechargeTime", self.normal_recharge);
    }
}

#[cfg(all(test, tests_rules_a_n))]
#[path = "airstrike_tests.rs"]
mod tests;
