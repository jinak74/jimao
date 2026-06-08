use crate::rules::ini_parser::IniFile;
use crate::rules::ini_value::{crt_atoi, parse_leading_f64, scale_percent, strtok, strtrim_ascii};
use crate::util::native_x87::NativeF64Bits;

pub const POWERUP_COUNT: usize = 19;

pub const POWERUP_NAMES: [&str; POWERUP_COUNT] = [
    "Money",
    "Unit",
    "HealBase",
    "Cloak",
    "Explosion",
    "Napalm",
    "Squad",
    "Darkness",
    "Reveal",
    "Armor",
    "Speed",
    "Firepower",
    "ICBM",
    "Invulnerability",
    "Veteran",
    "IonStorm",
    "Gas",
    "Tiberium",
    "Pod",
];

pub const POWERUP_MONEY: usize = 0;
pub const POWERUP_UNIT: usize = 1;
pub const POWERUP_HEAL_BASE: usize = 2;
pub const POWERUP_SQUAD: usize = 6;
pub const POWERUP_REVEAL: usize = 8;
pub const POWERUP_ARMOR: usize = 9;
pub const POWERUP_SPEED: usize = 10;
pub const POWERUP_FIREPOWER: usize = 11;
pub const POWERUP_VETERAN: usize = 14;

const DEFAULT_WEIGHTS: [i32; POWERUP_COUNT] = [
    50, 20, 1, 3, 5, 5, 20, 1, 1, 10, 10, 10, 1, 3, 1, 1, 1, 1, 1,
];

const READ_STRING_CAPACITY: usize = 0x80;

const DEFAULT_ROW: &str = "0,NONE";

pub fn powerup_from_name(name: &str) -> usize {
    POWERUP_NAMES
        .iter()
        .position(|candidate| candidate.eq_ignore_ascii_case(name))
        .unwrap_or(POWERUP_MONEY)
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PowerupTable {

    pub weights: [i32; POWERUP_COUNT],

    anim_indices: [i32; POWERUP_COUNT],

    pub over_water: [bool; POWERUP_COUNT],

    pub magnitudes: [NativeF64Bits; POWERUP_COUNT],
}

impl Default for PowerupTable {
    fn default() -> Self {
        Self {
            weights: DEFAULT_WEIGHTS,

            anim_indices: [-1; POWERUP_COUNT],

            over_water: [false; POWERUP_COUNT],
            magnitudes: [NativeF64Bits::from_bits(0); POWERUP_COUNT],
        }
    }
}

impl PowerupTable {

    pub fn animation_index(&self, slot: usize) -> i32 {
        self.anim_indices.get(slot).copied().unwrap_or(-1)
    }

    pub(crate) fn animation_indices(&self) -> &[i32; POWERUP_COUNT] {
        &self.anim_indices
    }

    pub(crate) fn apply_pass(
        &mut self,
        ini: &IniFile,
        mut find_animation: impl FnMut(&str) -> Option<usize>,
    ) {

        let Some(section) = ini.section("Powerups") else {
            return;
        };
        for (slot, name) in POWERUP_NAMES.iter().enumerate() {

            let raw = section.read_string(name, DEFAULT_ROW, READ_STRING_CAPACITY);

            let mut tokens = strtok(&raw, &[',']);

            if let Some(token) = tokens.next() {
                self.weights[slot] = crt_atoi(strtrim_ascii(token));
            }
            if let Some(token) = tokens.next() {
                let token = strtrim_ascii(token);

                self.anim_indices[slot] = if token.eq_ignore_ascii_case("<none>") {
                    -1
                } else {
                    find_animation(token)
                        .and_then(|index| i32::try_from(index).ok())
                        .unwrap_or(-1)
                };
            }
            if let Some(token) = tokens.next() {

                let token = strtrim_ascii(token);
                if token.eq_ignore_ascii_case("yes") {
                    self.over_water[slot] = true;
                } else if token.eq_ignore_ascii_case("no") {
                    self.over_water[slot] = false;
                }
            }
            if let Some(token) = tokens.next() {

                let value = if token.contains('%') {
                    scale_percent(parse_leading_f64(token))
                } else {
                    parse_leading_f64(strtrim_ascii(token))
                };
                self.magnitudes[slot] = NativeF64Bits::from_bits(value.to_bits());
            }
        }
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;

    const ANIMATIONS: &[&str] = &[
        "MONEY", "ARMOR", "FIREPOWR", "HEALALL", "REVEAL", "SPEED", "VETERAN", "CLOAK", "SHROUDX",
        "CHEMISLE", "YES",
    ];

    fn find_animation(name: &str) -> Option<usize> {
        ANIMATIONS
            .iter()
            .position(|candidate| candidate.eq_ignore_ascii_case(name))
    }

    fn table(section: &str) -> PowerupTable {
        let mut table = PowerupTable::default();
        table.apply_pass(&IniFile::from_str(section), find_animation);
        table
    }

    #[test]
    fn powerup_from_name_is_case_insensitive_and_falls_back_to_money() {
        assert_eq!(powerup_from_name("HealBase"), POWERUP_HEAL_BASE);
        assert_eq!(powerup_from_name("healbase"), POWERUP_HEAL_BASE);
        assert_eq!(powerup_from_name("MONEY"), POWERUP_MONEY);
        assert_eq!(powerup_from_name("Veteran"), POWERUP_VETERAN);
        assert_eq!(powerup_from_name("NotAPowerup"), POWERUP_MONEY);
        assert_eq!(powerup_from_name(""), POWERUP_MONEY);
    }

    #[test]
    fn missing_section_retains_the_static_image_defaults() {
        let parsed = table("[General]\n");
        assert_eq!(parsed, PowerupTable::default());
        assert_eq!(parsed.weights[POWERUP_MONEY], 50);
        assert_eq!(parsed.weights[POWERUP_SQUAD], 20);
        assert_eq!(parsed.weights[18], 1);
        assert_eq!(parsed.animation_indices(), &[-1; POWERUP_COUNT]);
        assert_eq!(parsed.animation_index(POWERUP_COUNT), -1);
        assert_eq!(parsed.animation_index(usize::MAX), -1);
        assert!(parsed.over_water.iter().all(|flag| !flag));
    }

    #[test]
    fn absent_row_zeroes_weight_and_anim_but_keeps_flag_and_magnitude() {
        let mut parsed = table("[Powerups]\nMoney=20,MONEY,yes,2000\n");

        parsed.apply_pass(
            &IniFile::from_str("[Powerups]\nArmor=10,ARMOR,yes,1.5\n"),
            find_animation,
        );
        assert_eq!(
            parsed.weights[POWERUP_MONEY], 0,
            "the default's first token"
        );

        assert_eq!(
            parsed.animation_index(POWERUP_MONEY),
            -1,
            "no registered AnimType is called NONE, so the slot has no animation"
        );
        assert!(
            parsed.over_water[POWERUP_MONEY],
            "no third token, so the live flag survives"
        );
        assert_eq!(
            f64::from_bits(parsed.magnitudes[POWERUP_MONEY].bits()),
            2000.0,
            "no fourth token, so the live magnitude survives"
        );
    }

    #[test]
    fn stock_section_parses_the_verified_weight_vector() {
        let parsed = table(
            "[Powerups]\n\
             Armor=10,ARMOR,yes,1.5\n\
             Firepower=10,FIREPOWR,yes,2.0\n\
             HealBase=10,HEALALL,yes\n\
             Money=20,MONEY,yes,2000\n\
             Reveal=10,REVEAL,yes\n\
             Speed=10,SPEED,yes,1.2\n\
             Veteran=20,VETERAN,yes,1\n\
             Unit=20,<none>,no\n\
             Invulnerability=0,ARMOR,yes,1.0\n\
             IonStorm=0,<none>,yes\n\
             Gas=0,<none>,yes,100\n\
             Tiberium=0,<none>,no\n\
             Pod=0,<none>,no\n\
             Cloak=0,CLOAK,yes\n\
             Darkness=0,SHROUDX,yes\n\
             Explosion=0,<none>,yes,500\n\
             ICBM=0,CHEMISLE,yes\n\
             Napalm=0,<none>,no,600\n\
             Squad=0,<none>,no\n",
        );

        assert_eq!(
            parsed.weights,
            [
                20, 20, 10, 0, 0, 0, 0, 0, 10, 10, 10, 10, 0, 0, 20, 0, 0, 0, 0
            ]
        );
        assert_eq!(parsed.weights.iter().sum::<i32>(), 110);

        assert_eq!(parsed.animation_index(POWERUP_UNIT), -1);
        assert_eq!(parsed.animation_index(POWERUP_MONEY), 0);
        assert_eq!(parsed.animation_index(POWERUP_FIREPOWER), 2);

        assert!(!parsed.over_water[POWERUP_UNIT]);
        assert!(parsed.over_water[POWERUP_MONEY]);
        assert!(!parsed.over_water[17], "Tiberium");
        assert!(!parsed.over_water[POWERUP_SQUAD]);

        assert_eq!(
            f64::from_bits(parsed.magnitudes[POWERUP_MONEY].bits()),
            2000.0
        );
        assert_eq!(f64::from_bits(parsed.magnitudes[POWERUP_ARMOR].bits()), 1.5);
        assert_eq!(f64::from_bits(parsed.magnitudes[POWERUP_SPEED].bits()), 1.2);
        assert_eq!(
            f64::from_bits(parsed.magnitudes[POWERUP_VETERAN].bits()),
            1.0
        );

        assert_eq!(
            f64::from_bits(parsed.magnitudes[POWERUP_HEAL_BASE].bits()),
            0.0
        );
        assert_eq!(
            f64::from_bits(parsed.magnitudes[POWERUP_REVEAL].bits()),
            0.0
        );
    }

    #[test]
    fn percent_magnitude_is_scaled_and_plain_magnitude_is_trimmed() {
        let parsed = table("[Powerups]\nArmor=1, ARMOR , yes , 50%\nSpeed=1,SPEED,yes,  1.25  \n");
        assert_eq!(f64::from_bits(parsed.magnitudes[POWERUP_ARMOR].bits()), 0.5);
        assert_eq!(
            f64::from_bits(parsed.magnitudes[POWERUP_SPEED].bits()),
            1.25
        );
        assert_eq!(parsed.animation_index(POWERUP_ARMOR), 1);
        assert!(parsed.over_water[POWERUP_ARMOR]);
    }

    #[test]
    fn unrecognised_third_token_leaves_the_live_flag_untouched() {
        let mut parsed = table("[Powerups]\nArmor=1,ARMOR,yes,1\n");
        parsed.apply_pass(
            &IniFile::from_str("[Powerups]\nArmor=1,ARMOR,true,1\n"),
            find_animation,
        );
        assert!(
            parsed.over_water[POWERUP_ARMOR],
            "`true` is neither literal, so the `yes` from the earlier pass stands"
        );

        parsed.apply_pass(
            &IniFile::from_str("[Powerups]\nArmor=1,ARMOR,no,1\n"),
            find_animation,
        );
        assert!(!parsed.over_water[POWERUP_ARMOR]);
    }

    #[test]
    fn animation_lookup_retains_only_resolved_indices() {
        let mut parsed = table("[Powerups]\nMoney=20,money,yes,2000\n");
        assert_eq!(
            parsed.animation_index(POWERUP_MONEY),
            0,
            "resolution is case-insensitive, like Find_Index"
        );
        parsed.apply_pass(&IniFile::from_str("[Powerups]\nMoney=30\n"), find_animation);
        assert_eq!(parsed.animation_index(POWERUP_MONEY), 0);
        parsed.apply_pass(
            &IniFile::from_str("[Powerups]\nMoney=20,BOGUSANIM,yes,2000\n"),
            find_animation,
        );
        assert_eq!(parsed.animation_index(POWERUP_MONEY), -1);
        let mut lookups = 0;
        let mut later_catalog = |name: &str| {
            lookups += 1;
            name.eq_ignore_ascii_case("BOGUSANIM").then_some(11)
        };
        parsed.apply_pass(&IniFile::from_str("[General]\n"), &mut later_catalog);
        assert_eq!(parsed.animation_index(POWERUP_MONEY), -1);
        parsed.apply_pass(
            &IniFile::from_str("[Powerups]\nMoney=20,BOGUSANIM\n"),
            &mut later_catalog,
        );
        assert_eq!(parsed.animation_index(POWERUP_MONEY), 11);
        assert_eq!(
            lookups, POWERUP_COUNT,
            "only the last pass performs lookups"
        );
    }

    #[test]
    fn empty_fields_are_not_tokens() {
        let parsed = table("[Powerups]\nMoney=20,,yes,2000\n");
        assert_eq!(parsed.weights[POWERUP_MONEY], 20);
        assert_eq!(
            parsed.animation_index(POWERUP_MONEY),
            10,
            "the third field became the second token"
        );
        assert!(
            !parsed.over_water[POWERUP_MONEY],
            "`2000` is neither literal, so the flag keeps its default"
        );
        assert_eq!(
            f64::from_bits(parsed.magnitudes[POWERUP_MONEY].bits()),
            0.0,
            "there is no fourth token"
        );

        let parsed = table("[Powerups]\nMoney=,20,MONEY\n");
        assert_eq!(
            parsed.weights[POWERUP_MONEY], 20,
            "a leading delimiter is skipped, not treated as an empty first token"
        );
    }

    #[test]
    fn magnitude_accepts_exponent_notation() {
        let parsed = table("[Powerups]\nGas=1,<none>,yes,1e3\nArmor=1,ARMOR,yes,2.5E-2\n");
        assert_eq!(f64::from_bits(parsed.magnitudes[16].bits()), 1000.0);
        assert_eq!(
            f64::from_bits(parsed.magnitudes[POWERUP_ARMOR].bits()),
            0.025
        );

        let parsed = table("[Powerups]\nGas=1,<none>,yes,7e\n");
        assert_eq!(f64::from_bits(parsed.magnitudes[16].bits()), 7.0);
    }

    #[test]
    fn tokens_are_trimmed_with_the_native_ascii_rule() {
        let parsed = table("[Powerups]\nMoney=\u{1}20\u{1},\u{b}MONEY\u{b},yes,3\n");
        assert_eq!(parsed.weights[POWERUP_MONEY], 20);
        assert_eq!(parsed.animation_index(POWERUP_MONEY), 0);
        assert_eq!(f64::from_bits(parsed.magnitudes[POWERUP_MONEY].bits()), 3.0);
    }

    #[test]
    fn only_angle_bracket_none_is_the_anim_sentinel() {
        let parsed = table("[Powerups]\nMoney=1,<NONE>,yes\nArmor=1,none,yes\n");
        assert_eq!(parsed.animation_index(POWERUP_MONEY), -1);
        assert_eq!(parsed.animation_index(POWERUP_ARMOR), -1);
        let mut parsed = PowerupTable::default();
        parsed.apply_pass(
            &IniFile::from_str("[Powerups]\nMoney=1,<NONE>,yes\nArmor=1,none,yes\n"),
            |name| {
                assert!(!name.eq_ignore_ascii_case("<none>"));
                name.eq_ignore_ascii_case("none").then_some(5)
            },
        );
        assert_eq!(parsed.animation_index(POWERUP_MONEY), -1);
        assert_eq!(parsed.animation_index(POWERUP_ARMOR), 5);
        assert_eq!(
            parsed.animation_index(POWERUP_UNIT),
            5,
            "an absent row looks up its literal NONE default"
        );
    }
}
