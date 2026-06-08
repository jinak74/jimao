use crate::rules::ini_parser::IniSection;
use crate::rules::ini_value::strtrim_ascii;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Extra {

    OreVariant,

    TownVariant,

    Mood,

    Ruins,

    Countryside,

    Landmark,

    Fences,

    CentreGems,

    FairTech,

    Roads,

    BaseRoom,

    SeaAccess,
}

pub const MOODS: [(&str, i32, [i32; 3]); 5] = [
    ("GoldenHour", 90, [125, 98, 55]),
    ("RedDusk", 62, [135, 70, 55]),
    ("Moonlight", 52, [55, 85, 130]),
    ("Overcast", 68, [88, 92, 98]),
    ("ToxicHaze", 70, [80, 120, 60]),
];

const FARMS: [&str; 7] = [
    "CAFARM01", "CAFRMA", "CABARN02", "CATS01", "CAFARM02", "CAFRMB", "CAWT01",
];

const LANDMARKS: [&str; 8] = [
    "CAWSH12", "CAPARS11", "CAEURO05", "CASTL04", "CAWASH19", "CAWASH14", "CAWASH15", "CAMEX01",
];

pub fn derelict_types_from_lists(
    build_const: &[String],
    build_barracks: &[String],
    build_tech: &[String],
    build_weapons: &[String],
) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for list in [build_const, build_barracks, build_tech, build_weapons] {
        for name in list {
            if !names.iter().any(|seen| seen.eq_ignore_ascii_case(name)) {
                names.push(name.clone());
            }
        }
    }
    names
}

const VALUE_CAPACITY: usize = 0x800;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtrasSettings {

    pub farms: Vec<String>,

    pub landmarks: Vec<String>,

    pub fair_tech: String,

    pub derelicts: Vec<String>,

    pub farm_fence: String,
    pub town_fence: String,

    pub moods: [(i32, [i32; 3]); MOODS.len()],
}

impl Default for ExtrasSettings {
    fn default() -> Self {
        Self {
            farms: FARMS.map(String::from).to_vec(),
            landmarks: LANDMARKS.map(String::from).to_vec(),
            fair_tech: "CAOILD".into(),
            derelicts: Vec::new(),
            farm_fence: "CAFNCW".into(),
            town_fence: "CAFNCB".into(),
            moods: MOODS.map(|(_, ambient, rgb)| (ambient, rgb)),
        }
    }
}

impl ExtrasSettings {

    pub(super) fn apply(&mut self, section: &IniSection) {
        let names = |key: &str, current: &mut Vec<String>| {
            if let Some(list) = section.read_list(key, VALUE_CAPACITY) {
                *current = list
                    .into_iter()
                    .map(strtrim_ascii)
                    .filter(|name| !name.is_empty())
                    .map(String::from)
                    .collect();
            }
        };
        names("Farms", &mut self.farms);
        names("Landmarks", &mut self.landmarks);
        names("Derelicts", &mut self.derelicts);
        for (key, name) in [
            ("FairTech", &mut self.fair_tech),
            ("FarmFence", &mut self.farm_fence),
            ("TownFence", &mut self.town_fence),
        ] {
            *name = section.read_string(key, name, VALUE_CAPACITY);
        }
        for ((key, ..), mood) in MOODS.iter().zip(&mut self.moods) {
            if let Some([ambient, red, green, blue]) =
                section.read_int_fields_complete::<4>(key, VALUE_CAPACITY)
            {
                *mood = (ambient, [red, green, blue]);
            }
        }
    }
}

impl Extra {

    pub const ALL: [Self; 12] = [
        Self::OreVariant,
        Self::TownVariant,
        Self::Mood,
        Self::Ruins,
        Self::Countryside,
        Self::Landmark,
        Self::Fences,
        Self::CentreGems,
        Self::FairTech,
        Self::Roads,
        Self::BaseRoom,
        Self::SeaAccess,
    ];

    const fn index(self) -> usize {
        self as usize
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::OreVariant => "JimOreVariant",
            Self::TownVariant => "JimTownVariant",
            Self::Mood => "JimMood",
            Self::Ruins => "JimRuins",
            Self::Countryside => "JimCountryside",
            Self::Landmark => "JimLandmark",
            Self::Fences => "JimFences",
            Self::CentreGems => "JimCentreGems",
            Self::FairTech => "JimFairTech",
            Self::Roads => "JimRoads",
            Self::BaseRoom => "JimBaseRoom",
            Self::SeaAccess => "JimSeaAccess",
        }
    }

    pub const fn choices(self) -> u8 {
        match self {
            Self::OreVariant | Self::TownVariant => 10,
            Self::Mood => MOODS.len() as u8 + 1,
            Self::Ruins | Self::Countryside | Self::CentreGems => 3,
            Self::Landmark
            | Self::Fences
            | Self::FairTech
            | Self::Roads
            | Self::BaseRoom
            | Self::SeaAccess => 2,
        }
    }

    pub const fn needs_catalog(self) -> bool {
        matches!(self, Self::Countryside | Self::Landmark)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RmgExtras {
    values: [u8; Extra::ALL.len()],
}

impl RmgExtras {
    pub fn get(&self, extra: Extra) -> u8 {
        self.values[extra.index()]
    }

    pub fn set(&mut self, extra: Extra, value: u8) {
        self.values[extra.index()] = value.min(extra.choices() - 1);
    }

    pub fn cycle(&mut self, extra: Extra) {
        self.set(extra, (self.get(extra) + 1) % extra.choices());
    }

    pub fn is_default(&self) -> bool {
        self.values.iter().all(|&value| value == 0)
    }
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    #[test]
    fn values_hold_to_their_choices_and_cycle_round() {
        let mut extras = RmgExtras::default();
        assert!(extras.is_default());
        extras.set(Extra::OreVariant, 200);
        assert_eq!(extras.get(Extra::OreVariant), 9);
        extras.cycle(Extra::OreVariant);
        assert_eq!(extras.get(Extra::OreVariant), 0);
        extras.cycle(Extra::TownVariant);
        assert_eq!(extras.get(Extra::TownVariant), 1);
        assert!(!extras.is_default());
    }

    fn list(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn derelicts_follow_the_rules_build_lists_not_a_fixed_table() {
        let got = derelict_types_from_lists(
            &list(&["GACNST", "NACNST", "YACNST"]),
            &list(&["NAHAND", "GAPILE", "YABRCK"]),
            &list(&["NATECH", "GATECH", "YATECH"]),
            &list(&["GAWEAP", "NAWEAP", "YAWEAP"]),
        );
        assert_eq!(
            got,
            list(&[
                "GACNST", "NACNST", "YACNST", "NAHAND", "GAPILE", "YABRCK", "NATECH", "GATECH",
                "YATECH", "GAWEAP", "NAWEAP", "YAWEAP",
            ])
        );
        for unwanted in ["NAPSIS", "NARADR", "GAPOWR", "YAREFN", "YAYARD", "YAGRND"] {
            assert!(
                !got.iter().any(|name| name.eq_ignore_ascii_case(unwanted)),
                "{unwanted} must not be a derelict"
            );
        }
    }

    #[test]
    fn derelicts_deduplicate_types_bound_in_several_lists() {
        let got = derelict_types_from_lists(
            &list(&["GACNST", "gacnst"]),
            &list(&["GACNST"]),
            &list(&["YATECH"]),
            &list(&[]),
        );
        assert_eq!(got, list(&["GACNST", "YATECH"]));
    }
}
