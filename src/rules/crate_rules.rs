use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::sound_ini::SoundRegistry;
use crate::util::native_x87::NativeF64Bits;

pub const CRATE_COUNT_LIMIT: i32 = 512;

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct CrateRules {

    pub free_mcv: bool,

    pub wood_crate_img: Option<String>,

    pub crate_img: Option<String>,

    pub water_crate_img: Option<String>,

    #[serde(rename = "heal_crate_sound_binding")]
    pub heal_crate_sound: Option<String>,

    pub minimum: i32,

    pub maximum: i32,

    pub radius: i32,

    pub regen: NativeF64Bits,

    pub unit_crate_type: Option<String>,

    pub solo_crate_money: i32,

    pub silver_crate: usize,

    pub wood_crate: usize,

    pub water_crate: usize,
}

impl Default for CrateRules {
    fn default() -> Self {

        Self {
            free_mcv: false,
            wood_crate_img: None,
            crate_img: None,
            water_crate_img: None,
            heal_crate_sound: None,
            minimum: 1,
            maximum: 255,
            radius: 0x280,
            regen: NativeF64Bits::from_bits(10.0_f64.to_bits()),
            unit_crate_type: None,
            solo_crate_money: 2000,

            silver_crate: crate::rules::powerups::POWERUP_HEAL_BASE,
            wood_crate: crate::rules::powerups::POWERUP_MONEY,
            water_crate: crate::rules::powerups::POWERUP_MONEY,
        }
    }
}

impl CrateRules {

    pub(crate) fn apply_pass(
        &mut self,
        ini: &IniFile,
        sounds: &SoundRegistry,
        mut resolve: impl FnMut(&IniSection, &str) -> Option<Option<String>>,
    ) {
        let Some(section) = ini.section("CrateRules") else {
            return;
        };

        self.free_mcv = section.read_bool("FreeMCV", self.free_mcv);

        for (key, target) in [
            ("WoodCrateImg", &mut self.wood_crate_img),
            ("CrateImg", &mut self.crate_img),
            ("WaterCrateImg", &mut self.water_crate_img),
        ] {
            if let Some(overlay) = resolve(section, key) {
                *target = overlay;
            }
        }
        self.heal_crate_sound =
            sounds.read_rules_reference(section, "HealCrateSound", self.heal_crate_sound.take());
        if section.is_present("CrateMinimum") {
            self.minimum = section
                .read_int("CrateMinimum", self.minimum)
                .min(CRATE_COUNT_LIMIT);
        }
        if section.is_present("CrateMaximum") {
            self.maximum = section
                .read_int("CrateMaximum", self.maximum)
                .min(CRATE_COUNT_LIMIT);
        }

        self.radius = section.read_range("CrateRadius", self.radius);
        if section.is_present("CrateRegen") {
            self.regen = NativeF64Bits::from_bits(
                section
                    .read_double("CrateRegen", f64::from_bits(self.regen.bits()))
                    .to_bits(),
            );
        }

        if let Some(unit) = resolve(section, "UnitCrateType") {
            self.unit_crate_type = unit;
        }
        if section.is_present("SoloCrateMoney") {
            self.solo_crate_money = section.read_int("SoloCrateMoney", self.solo_crate_money);
        }
        for (key, target) in [
            ("SilverCrate", &mut self.silver_crate),
            ("WoodCrate", &mut self.wood_crate),
            ("WaterCrate", &mut self.water_crate),
        ] {
            if !section.is_present(key) {
                continue;
            }

            let value = section.read_string(key, "", 0x80);
            *target = crate::rules::powerups::powerup_from_name(&value);
        }
    }

    pub(crate) fn without_type_references(self) -> Self {
        Self {
            wood_crate_img: None,
            crate_img: None,
            water_crate_img: None,
            unit_crate_type: None,
            ..self
        }
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;
    use crate::rules::powerups::{POWERUP_HEAL_BASE, POWERUP_MONEY, POWERUP_VETERAN};

    fn parse_layers(layers: &[&str]) -> CrateRules {
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        let mut stack = RulesLayerStack::new(IniFile::from_str(layers[0]));
        for layer in &layers[1..] {
            stack.push(RulesLayerKind::Scenario, IniFile::from_str(layer));
        }
        stack
            .process_with_fixed_art_and_registry_state_recovering(
                &IniFile::empty(),
                Default::default(),
                crate::rules::native_processing::RulesProcessContext::Ordinary,
                &Default::default(),
                &SoundRegistry::from_ini(&IniFile::from_str("[SoundList]\n0=HealCrate\n")),
            )
            .unwrap()
            .crate_rules()
            .clone()
    }

    fn parse(section: &str) -> CrateRules {
        parse_layers(&[section])
    }

    #[test]
    fn stock_crate_rules_section_parses_every_native_field() {
        let rules = parse(
            "[CrateRules]\n\
             CrateMaximum=255\n\
             CrateMinimum=1\n\
             CrateRadius=3.0\n\
             CrateRegen=3\n\
             SilverCrate=HealBase\n\
             SoloCrateMoney=5000\n\
             UnitCrateType=none\n\
             WoodCrate=Money\n\
             WaterCrate=Money\n\
             HealCrateSound=HealCrate\n\
             WoodCrateImg=CRATE\n\
             CrateImg=CRATE\n\
             WaterCrateImg=WCRATE\n\
             FreeMCV=yes\n",
        );

        assert!(rules.free_mcv);
        assert_eq!(rules.minimum, 1);
        assert_eq!(rules.maximum, 255);
        assert_eq!(rules.radius, 768, "3.0 cells is 768 leptons");
        assert_eq!(f64::from_bits(rules.regen.bits()), 3.0);
        assert_eq!(rules.solo_crate_money, 5000);
        assert_eq!(rules.heal_crate_sound.as_deref(), Some("HealCrate"));
        assert_eq!(
            rules.unit_crate_type, None,
            "`none` is the native no-type sentinel"
        );
        assert_eq!(rules.silver_crate, POWERUP_HEAL_BASE);
        assert_eq!(rules.wood_crate, POWERUP_MONEY);
        assert_eq!(rules.water_crate, POWERUP_MONEY);

        assert_eq!(rules.wood_crate_img.as_deref(), Some("CRATE"));
        assert_eq!(rules.crate_img.as_deref(), Some("CRATE"));
        assert_eq!(rules.water_crate_img.as_deref(), Some("WCRATE"));
    }

    #[test]
    fn missing_section_retains_the_constructor_defaults() {
        let rules = parse("[General]\n");
        assert_eq!(rules, CrateRules::default());
        assert!(!rules.free_mcv, "the constructor stores BL with EBX zeroed");
        assert_eq!(rules.radius, 0x280, "2.5 cells");
        assert_eq!(rules.solo_crate_money, 2000);
        assert_eq!(rules.heal_crate_sound, None, "EBP is -1: no sound");
        assert_eq!(rules.silver_crate, POWERUP_HEAL_BASE);
        assert_eq!(rules.wood_crate, POWERUP_MONEY);
    }

    #[test]
    fn later_pass_without_a_key_retains_the_live_value() {
        let rules = parse_layers(&[
            "[CrateRules]\nFreeMCV=yes\nSoloCrateMoney=5000\nCrateRadius=3.0\nSilverCrate=Veteran\n",
            "[CrateRules]\nCrateMinimum=4\n",
        ]);

        assert!(rules.free_mcv);
        assert_eq!(rules.solo_crate_money, 5000);
        assert_eq!(rules.radius, 768);
        assert_eq!(rules.silver_crate, POWERUP_VETERAN);
        assert_eq!(rules.minimum, 4);
    }

    #[test]
    fn huge_crate_counts_stop_at_the_crate_bound() {
        let rules =
            parse_layers(&["[CrateRules]\nCrateMinimum=2147483647\nCrateMaximum=2147483647\n"]);
        assert_eq!(
            (rules.minimum, rules.maximum),
            (CRATE_COUNT_LIMIT, CRATE_COUNT_LIMIT)
        );
    }

    #[test]
    fn heal_crate_sound_sentinel_retains_the_live_value() {
        let rules = parse_layers(&[
            "[CrateRules]\nHealCrateSound=HealCrate\nCrateImg=CRATE\n",
            "[CrateRules]\nHealCrateSound=<none>\nCrateImg=<none>\n",
        ]);

        assert_eq!(
            rules.heal_crate_sound.as_deref(),
            Some("HealCrate"),
            "a sentinel keeps the previously resolved sound"
        );
        assert_eq!(
            rules.crate_img, None,
            "the image keys DO null on a sentinel — FindOrCreate has no retain branch"
        );
        let sounds = SoundRegistry::from_ini(&IniFile::from_str("[SoundList]\n0=none\n1=<none>\n"));
        let mut named = CrateRules::default();
        named.apply_pass(
            &IniFile::from_str("[CrateRules]\nHealCrateSound=none\n"),
            &sounds,
            |_, _| None,
        );
        assert_eq!(named.heal_crate_sound.as_deref(), Some("none"));
        named.apply_pass(
            &IniFile::from_str("[CrateRules]\nHealCrateSound=<none>\n"),
            &sounds,
            |_, _| None,
        );
        assert_eq!(named.heal_crate_sound.as_deref(), Some("<none>"));
    }

    #[test]
    fn crate_types_publish_the_allocated_type() {
        let rules = parse_layers(&[
            "[OverlayTypes]\n0=Crate\n[VehicleTypes]\n0=Tank\n\
             [CrateRules]\nCrateImg=CRATE\nUnitCrateType=TANK\n",
            "[CrateRules]\nWaterCrateImg=WCrate\n",
        ]);
        assert_eq!(rules.crate_img.as_deref(), Some("Crate"));
        assert_eq!(rules.unit_crate_type.as_deref(), Some("Tank"));
        assert_eq!(rules.water_crate_img.as_deref(), Some("WCrate"));
    }
}
