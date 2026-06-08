use crate::rules::ini_parser::IniSection;

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct BuildingExtraPower {
    output: i32,
    drain: i32,
}

impl BuildingExtraPower {

    pub const fn output(self) -> i32 {
        self.output
    }

    pub const fn drain(self) -> i32 {
        self.drain
    }

    pub(crate) fn read_pass(&mut self, section: &IniSection) {
        let current = if self.output > 0 {
            self.output
        } else {
            self.drain.wrapping_neg()
        };
        let value = section.read_int("ExtraPower", current);
        self.output = value;
        if value < 0 {
            self.drain = value.wrapping_neg();
            self.output = 0;
        }
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;

    fn layered(root: &str, map: &str) -> (i32, i32) {
        let mut layers = RulesLayerStack::new(IniFile::from_str(&format!(
            "[BuildingTypes]\n0=GAP\n[GAP]\n{root}"
        )));
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str(&format!("[GAP]\n{map}")),
        );
        let rules = RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap();
        let extra = rules.object("GAP").unwrap().extra_power;
        (extra.output(), extra.drain())
    }

    #[test]
    fn a_later_non_negative_extra_power_keeps_the_earlier_drain() {
        assert_eq!(layered("ExtraPower=-9000\n", "ExtraPower=0\n"), (0, 9000));
        assert_eq!(
            layered("ExtraPower=-9000\n", "ExtraPower=100\n"),
            (100, 9000)
        );
        assert_eq!(layered("ExtraPower=-9000\n", "Strength=1\n"), (0, 9000));
        assert_eq!(layered("ExtraPower=100\n", "ExtraPower=-50\n"), (0, 50));
        assert_eq!(layered("ExtraPower=100\n", "Strength=1\n"), (100, 0));
        assert_eq!(layered("Strength=1\n", "Strength=1\n"), (0, 0));
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn a_retail_map_extra_power_of_zero_keeps_the_gap_generator_drain() {
        let patch = IniFile::from_str("[GAGAP]\nExtraPower=0\n");
        let Some(retail) =
            crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&patch)
        else {
            return;
        };
        let extra = retail.rules.object("GAGAP").unwrap().extra_power;
        assert_eq!((extra.output(), extra.drain()), (0, 9000));
    }
}
