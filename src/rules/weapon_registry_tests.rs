use super::*;
use crate::rules::ruleset::RuleSet;
use crate::util::save_codec;
use serde_json::{Value, json};

fn field_state(rules: &RuleSet, name: &str) -> Value {
    let weapon = rules.weapon(name).unwrap();
    json!({"damage": weapon.damage, "warhead": weapon.warhead})
}

fn control_pass(keys: &Value) -> IniFile {
    let mut pass = IniFile::empty();
    if let Some(keys) = keys.as_object() {

        let mut section = IniSection::new("Action42FieldControl".into());
        for (key, value) in keys {
            section.set(key, value.as_str().unwrap());
        }
        pass.replace_first_section(section);
    }
    pass
}

fn discovery() -> IniFile {
    IniFile::from_str(
        "[VehicleTypes]\n0=ProbeCarrier\n[ProbeCarrier]\nPrimary=Action42FieldControl\n\
         [Warheads]\n0=AP\n",
    )
}

#[test]
fn ambiguous_truncated_weapon_or_warhead_refuses_only_the_ordinal_slot() {

    let prefix = "ABCDEFGHIJKLMNOPQRSTUVWX";
    for (registry, first, second) in [
        ("", format!("{prefix}A"), format!("{prefix}B")),
        (
            &format!("[Warheads]\n0={prefix}A\n1={prefix}B\n"),
            "First".to_owned(),
            "Second".to_owned(),
        ),
    ] {
        let pass = IniFile::from_str(&format!(
            "{registry}[VehicleTypes]\n0=CarrierA\n1=CarrierB\n2=CarrierC\n\
             [CarrierA]\nPrimary={first}\n[CarrierB]\nPrimary={second}\n\
             [CarrierC]\nPrimary=Unrelated\n\
             [First]\nWarhead={prefix}\n[Second]\nWarhead={prefix}\n",
        ));
        let rules = RuleSet::from_ini(&pass).unwrap();
        assert!(rules.weapon_by_array_index(0).is_none());
        assert!(rules.weapon_by_array_index(1).is_none());
        assert_eq!(rules.weapon_by_array_index(2).unwrap().id, "Unrelated");
    }
}
