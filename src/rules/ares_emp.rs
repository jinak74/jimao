use crate::rules::ini_parser::IniSection;
use crate::util::native_x87::NativeF64Bits;

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct EmpTypeRules {
    modifier: NativeF64Bits,
    threshold: i32,
    immune: Option<bool>,
    sparkles: Option<Option<String>>,

    veteran_immune: bool,
    elite_immune: bool,
}
impl Default for EmpTypeRules {
    fn default() -> Self {
        Self {
            modifier: NativeF64Bits::ONE,
            threshold: -1,
            immune: None,
            sparkles: None,
            veteran_immune: false,
            elite_immune: false,
        }
    }
}
impl EmpTypeRules {
    pub(crate) fn modifier(&self) -> NativeF64Bits {
        self.modifier
    }
    pub(crate) fn threshold(&self) -> i32 {
        self.threshold
    }
    pub(crate) fn immune(&self) -> Option<bool> {
        self.immune
    }
    pub(crate) fn sparkles(&self) -> Option<Option<&str>> {
        self.sparkles.as_ref().map(|name| name.as_deref())
    }
    pub(crate) fn read_pass(&mut self, section: &IniSection, sparkle: Option<Option<String>>) {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.immune = section.read_ares_nullable_bool("ImmuneToEMP", self.immune);
        self.modifier = section.read_ares_double_bits("EMP.Modifier", self.modifier);
        if let Some(sparkle) = sparkle {
            self.sparkles = Some(sparkle);
        }
        self.threshold = section.read_ares_emp_threshold("EMP.Threshold", self.threshold);
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;
    use crate::rules::{
        ini_parser::IniFile,
        native_processing::{RulesLayerKind, RulesLayerStack},
        ruleset::RuleSet,
    };
    #[test]
    fn ares_emp_production_layers_retain_existing_anim_and_nullable_settings() {
        for ares_way in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
            let root = IniFile::from_str(
                "[VehicleTypes]\n0=TANK\n[Warheads]\n0=EMPWH\n[Animations]\n0=SPARK\n[General]\nEMPulseSparkles=SPARK\n[TANK]\nImmuneToEMP=no\nEMP.Modifier=50%\nEMP.Threshold=inair\nEMP.Sparkles=SPARK\nVeteranAbilities=EMPIMMUNE\n[EMPWH]\nEMP.Duration=121\nEMP.Cap=120\nEMP.Sparkles=SPARK\nAffectsOwner=yes\n",
            );
            let scenario = "[TANK]\nEMP.Modifier=junk\nEMP.Sparkles=UNKNOWN\nVeteranAbilities=RADIMMUNE\nEliteAbilities=empimmune\n[EMPWH]\nEMP.Duration=\nEMP.Cap=0\n";
            let mut layers = RulesLayerStack::new(root.clone());
            layers.push(RulesLayerKind::Scenario, IniFile::from_str(scenario));
            let rules = RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap();
            let object = rules.object("TANK").unwrap();
            if ares_way {
                let config = object.emp_rules().unwrap();
                assert_eq!(
                    config.modifier(),
                    NativeF64Bits::from_bits(0.5f64.to_bits())
                );
                assert_eq!(config.immune(), Some(false));
                assert_eq!(config.threshold(), -1);
                assert_eq!(config.sparkles(), Some(Some("SPARK")));
                let abilities = object.promotion_abilities().unwrap();
                assert!(!abilities.emp_immune(100));
                assert!(abilities.emp_immune(200));
                let wh = rules.warhead("EMPWH").unwrap().ares_rules().unwrap();
                assert_eq!(wh.duration(), 121);
                assert_eq!(wh.cap(), 0);
                assert!(wh.can_affect_house(true, true, true, false));
                assert_eq!(rules.emp_sparkles(), Some("SPARK"));
                let hash = rules.simulation_config_hash();
                let mut null_layers = RulesLayerStack::new(root);
                null_layers.push(
                    RulesLayerKind::Scenario,
                    IniFile::from_str(
                        &scenario.replace("EMP.Sparkles=UNKNOWN", "EMP.Sparkles=<none>"),
                    ),
                );
                let null_rules =
                    RuleSet::from_processed_rules(&null_layers.process().unwrap()).unwrap();
                assert_eq!(
                    null_rules
                        .object("TANK")
                        .unwrap()
                        .emp_rules()
                        .unwrap()
                        .sparkles(),
                    Some(None)
                );
                assert_ne!(null_rules.simulation_config_hash(), hash);
            } else {
                assert!(object.emp_rules().is_none());
                assert!(rules.warhead("EMPWH").unwrap().ares_rules().is_none());
            }
        }
    }
}
