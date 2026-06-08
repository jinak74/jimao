use crate::rules::ini_parser::IniSection;

const SURVIVOR_PILOTS_LIMIT: i32 = 256;

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct CrewTypeRules {
    pilots: i32,
    pilot_chances: [i32; 3],
    passenger_chances: [i32; 3],
    side_pilots: Vec<Option<String>>,
    technician_chance: Option<i32>,
    engineer_chance: Option<i32>,
}

impl Default for CrewTypeRules {
    fn default() -> Self {
        Self {
            pilots: -1,
            pilot_chances: [-1; 3],
            passenger_chances: [-1; 3],
            side_pilots: Vec::new(),
            technician_chance: None,
            engineer_chance: None,
        }
    }
}

impl CrewTypeRules {

    pub(crate) fn read_pass(
        &mut self,
        section: &IniSection,
        side_pilots: &[Option<Option<String>>],
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.pilots = section
            .read_ares_int("Survivor.Pilots", self.pilots)
            .min(SURVIVOR_PILOTS_LIMIT);
        read_ranked_chances(section, "Pilot", &mut self.pilot_chances);
        read_ranked_chances(section, "Passenger", &mut self.passenger_chances);
        self.side_pilots.resize(side_pilots.len(), None);
        for (pilot, update) in self.side_pilots.iter_mut().zip(side_pilots) {
            if let Some(update) = update {
                *pilot = update.clone();
            }
        }
        self.technician_chance =
            section.read_ares_nullable_int("Crew.TechnicianChance", self.technician_chance);
        self.engineer_chance =
            section.read_ares_nullable_int("Crew.EngineerChance", self.engineer_chance);
    }

    pub(crate) fn pilot_count(&self, native_default: i32) -> i32 {
        if self.pilots >= 0 {
            self.pilots
        } else {
            native_default
        }
    }

    pub(crate) fn pilot_chances(&self) -> [i32; 3] {
        self.pilot_chances
    }
    pub(crate) fn passenger_chances(&self) -> [i32; 3] {
        self.passenger_chances
    }
    pub(crate) fn pilot_for_side(&self, side: i32) -> Option<&str> {
        self.side_pilots
            .get(usize::try_from(side).ok()?)?
            .as_deref()
    }
    pub(crate) fn technician_chance(&self) -> Option<i32> {
        self.technician_chance
    }
    pub(crate) fn engineer_chance(&self) -> Option<i32> {
        self.engineer_chance
    }
}

fn read_ranked_chances(section: &IniSection, kind: &str, chances: &mut [i32; 3]) {
    let _ares = crate::rules::ares_switch::ares_reads();
    if let Some(base) = section.read_ares_nullable_int(&format!("Survivor.{kind}Chance"), None) {
        *chances = [base; 3];
    }
    for (rank, chance) in ["Rookie", "Veteran", "Elite"].into_iter().zip(chances) {
        *chance = section.read_ares_int(&format!("Survivor.{rank}{kind}Chance"), *chance);
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;

    #[test]
    fn a_huge_pilot_count_stops_at_the_pilot_bound() {
        let ini =
            crate::rules::ini_parser::IniFile::from_str("[UNIT]\nSurvivor.Pilots=2147483647\n");
        let mut crew = CrewTypeRules::default();
        crew.read_pass(ini.section_or_empty("UNIT"), &[]);
        assert_eq!(crew.pilot_count(1), SURVIVOR_PILOTS_LIMIT);
    }
}
