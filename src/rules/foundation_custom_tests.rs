use super::Foundation;
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::RulesLayerStack;
use crate::rules::ruleset::RuleSet;
use serde_json::Value;

fn base_ini() -> IniFile {
    IniFile::from_str(
        "[Clear]\nBuildable=yes\n[Countries]\n0=Americans\n[Americans]\nSide=GDI\n\
        [BuildingTypes]\n0=CUSTOM_TEST\n[CUSTOM_TEST]\nImage=CUSTOM_ART\n\
        Owner=Americans\nStrength=500\nTechLevel=1\nFoundation=4x4\n",
    )
}

pub(crate) fn fixed_art(row: &Value) -> IniFile {
    let mut text = String::from("[CUSTOM_ART]\nHeight=3\n");
    for (key, value) in row["authored"].as_object().unwrap() {
        text.push_str(&format!("{key}={}\n", value.as_str().unwrap()));
    }
    IniFile::from_str(&text)
}

pub(crate) fn rules(row: &Value) -> RuleSet {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let art = fixed_art(row);
    let processed = RulesLayerStack::new(base_ini())
        .process_with_fixed_art(&art)
        .unwrap();
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art));
    rules
}

fn terminated(row: &Value) -> Value {
    let values = row.as_array().unwrap();
    Value::Array(values[..values.len() - 1].to_vec())
}

#[test]
fn custom_foundation_width_feeds_the_stock_building_pip_max() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules_for = |cells: &str, pips: &str| {
        let art = IniFile::from_str(&format!(
            "[CUSTOM_ART]\nFoundation=Custom\n{cells}Foundation.0=0,0\nFoundation.1=1,0\n\
             Foundation.2=2,0\n"
        ));
        let ini = IniFile::from_str(&format!(
            "[Clear]\nBuildable=yes\n[Countries]\n0=Americans\n[Americans]\nSide=GDI\n\
             [VehicleTypes]\n0=MCV\n[MCV]\nStrength=100\n\
             [BuildingTypes]\n0=CUSTOM_TEST\n[CUSTOM_TEST]\nImage=CUSTOM_ART\n\
             Owner=Americans\nStrength=500\nTechLevel=1\n{pips}UndeploysInto=MCV\n",
        ));
        let processed = RulesLayerStack::new(ini)
            .process_with_fixed_art(&art)
            .unwrap();
        let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
        rules.install_art_data(ArtRegistry::from_ini(&art));
        rules
    };
    let passengers = "PipScale=Passengers\nPassengers=5\n";
    let wide = rules_for("Foundation.X=3\nFoundation.Y=1\n", passengers);
    let object = wide.object("CUSTOM_TEST").unwrap();
    assert!(matches!(object.foundation, Foundation::Custom(_)));
    assert_eq!(object.pip_max(&wide), 5);
    assert!(!object.is_1x1_with_undeploy());
    let silo = rules_for(
        "Foundation.X=3\nFoundation.Y=1\n",
        "PipScale=Tiberium\nStorage=200\n",
    );
    assert_eq!(silo.object("CUSTOM_TEST").unwrap().pip_max(&silo), 22);
    let single = rules_for("Foundation.X=1\nFoundation.Y=1\n", passengers);
    let object = single.object("CUSTOM_TEST").unwrap();
    assert_eq!(object.pip_max(&single), 5);
    assert!(object.is_1x1_with_undeploy());
}
