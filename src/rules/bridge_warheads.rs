#[derive(Debug, Clone, Default)]
pub struct BridgeWarheads {

    pub ion_cannon_name: String,

    pub c4_name: String,

    pub crush_name: String,
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    fn read(text: &str) -> BridgeWarheads {
        crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(text))
            .unwrap()
            .bridge_warheads
    }

    #[test]
    fn parses_keys_from_combat_damage_section() {
        let bw = read(
            "[CombatDamage]\nIonCannonWarhead=CustomIon\nC4Warhead=CustomC4\nCrushWarhead=CustomCrush\n",
        );
        assert_eq!(bw.ion_cannon_name, "CustomIon");
        assert_eq!(bw.c4_name, "CustomC4");
        assert_eq!(bw.crush_name, "CustomCrush");
    }
}
