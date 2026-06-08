use crate::rules::ini_parser::IniFile;
use crate::util::native_x87::NativeF64Bits;

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct FirestormGlobalRules {

    active_anim: Option<String>,

    idle_anim: Option<String>,

    ground_anim: Option<String>,

    air_anim: Option<String>,

    warhead: Option<Option<String>>,

    damage_coefficient: NativeF64Bits,
}

impl Default for FirestormGlobalRules {
    fn default() -> Self {
        Self {
            active_anim: None,
            idle_anim: None,
            ground_anim: None,
            air_anim: None,
            warhead: None,
            damage_coefficient: NativeF64Bits::POSITIVE_ZERO,
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct FirestormReferences {
    pub(crate) default_anims: Option<[Option<String>; 4]>,
    pub(crate) anims: [Option<Option<String>>; 4],
    pub(crate) warhead: Option<Option<String>>,
}

impl FirestormGlobalRules {

    pub(crate) fn read_after_type_data(&mut self, pass: &IniFile, references: FirestormReferences) {
        let _ares = crate::rules::ares_switch::ares_reads();
        if let Some([active, idle, ground, air]) = references.default_anims {
            self.active_anim = active;
            self.idle_anim = idle;
            self.ground_anim = ground;
            self.air_anim = air;
        }
        let [active, idle, ground, air] = references.anims;
        for (field, read) in [
            (&mut self.active_anim, active),
            (&mut self.idle_anim, idle),
            (&mut self.ground_anim, ground),
            (&mut self.air_anim, air),
        ] {
            if let Some(name) = read {
                *field = name;
            }
        }
        if let Some(warhead) = references.warhead {
            self.warhead = Some(warhead);
        }
        if let Some(section) = pass.section("General") {

            self.damage_coefficient = crate::rules::ares_switch::not_ares_read(|| {
                section.read_ares_double_bits(
                    "DamageToFirestormDamageCoefficient",
                    self.damage_coefficient,
                )
            });
        }
    }

    pub(crate) fn active_anim(&self) -> Option<&str> {
        self.active_anim.as_deref()
    }

    pub(crate) fn idle_anim(&self) -> Option<&str> {
        self.idle_anim.as_deref()
    }

    pub(crate) fn victim_anim(&self, height: i32) -> Option<&str> {
        if height < 100 {
            self.ground_anim.as_deref()
        } else {
            self.air_anim.as_deref()
        }
    }

    pub(crate) fn warhead<'a>(&'a self, c4_warhead: &'a str) -> Option<&'a str> {
        match &self.warhead {
            None => Some(c4_warhead),
            Some(warhead) => warhead.as_deref(),
        }
    }

    pub(crate) fn damage_coefficient(&self) -> NativeF64Bits {
        self.damage_coefficient
    }
}

pub(crate) const FIRESTORM_DEFAULT_ANIMS: [&str; 4] = ["GAFSDF_A", "FSIDLE", "FSGRND", "FSAIR"];

pub(crate) const FIRESTORM_ANIM_KEYS: [&str; 4] = [
    "FirestormActiveAnim",
    "FirestormIdleAnim",
    "FirestormGroundAnim",
    "FirestormAirAnim",
];

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;

    fn rules(rulesmd: &str, scenario: &str) -> RuleSet {
        let mut layers = RulesLayerStack::new(IniFile::from_str(rulesmd));
        layers.push(RulesLayerKind::Scenario, IniFile::from_str(scenario));
        let processed = layers.process_with_fixed_art(&IniFile::empty()).unwrap();
        RuleSet::from_processed_rules(&processed).unwrap()
    }

    #[test]
    fn firestorm_rules_take_rulesmd_find_defaults_then_every_pass_reads_the_keys() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = rules(
            "[Animations]\n0=FSIDLE\n1=FSGRND\n2=BURN\n[Warheads]\n0=FIRE\n\
             [AudioVisual]\nFirestormGroundAnim=none\n\
             [General]\nDamageToFirestormDamageCoefficient=0.5\n",
            "[Animations]\n3=GAFSDF_A\n[AudioVisual]\nFirestormAirAnim=BURN\n\
             FirestormIdleAnim=MISSING\n[CombatDamage]\nFirestormWarhead=FIRE\n",
        );
        let globals = rules.ares_firestorm_globals();
        assert_eq!(
            globals.active_anim(),
            None,
            "GAFSDF_A is only registered by a later pass"
        );
        assert_eq!(globals.idle_anim(), Some("FSIDLE"), "an unknown name keeps");
        assert_eq!(globals.victim_anim(0), None, "none clears the default");
        assert_eq!(globals.victim_anim(100), Some("BURN"));
        assert_eq!(globals.warhead("C4"), Some("FIRE"));
        assert_eq!(f64::from_bits(globals.damage_coefficient().bits()), 0.5);
        let unset = self::rules("[General]\n", "");
        assert_eq!(unset.ares_firestorm_globals().warhead("C4"), Some("C4"));
    }
}
