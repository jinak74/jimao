pub fn resolve(techno: Option<bool>, global: Option<bool>, is_dropship: bool) -> bool {
    techno.or(global).unwrap_or(is_dropship)
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;

    #[test]
    fn techno_then_global_then_the_retail_dropship_rule() {

        assert!(resolve(Some(true), Some(false), false));
        assert!(!resolve(Some(false), Some(true), true));

        assert!(resolve(None, Some(true), false));
        assert!(!resolve(None, Some(false), true));

        assert!(!resolve(None, None, false));
        assert!(resolve(None, None, true));
    }

    #[test]
    fn ruleset_resolves_the_branch_value_from_each_layer() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;

        for (global, techno, dropship, expected) in [
            (None, None, false, false),
            (None, None, true, true),
            (Some("no"), None, false, false),
            (Some("yes"), None, false, true),

            (None, Some("yes"), false, true),

            (Some("yes"), Some("no"), true, false),
        ] {
            let mut text = String::new();
            if let Some(global) = global {
                text.push_str(&format!("[AudioVisual]\nFlyNoWobbles={global}\n"));
            }
            text.push_str("[AircraftTypes]\n0=TEST\n[TEST]\n");
            if let Some(techno) = techno {
                text.push_str(&format!("FlyNoWobbles={techno}\n"));
            }
            text.push_str(if dropship {
                "IsDropship=yes\n"
            } else {
                "IsDropship=no\n"
            });
            let rules = RuleSet::from_ini(&IniFile::from_str(&text)).expect("rules read");
            let ty = rules.object("TEST").expect("TEST type");
            assert_eq!(rules.fly_no_wobbles_for(ty), expected, "{text}");
        }
    }

    #[test]
    fn only_aircraft_sections_carry_the_key() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=TANK\n[TANK]\nFlyNoWobbles=yes\n",
        ))
        .expect("rules read");
        let ty = rules.object("TANK").expect("TANK type");
        assert!(!rules.fly_no_wobbles_for(ty));
    }
}
