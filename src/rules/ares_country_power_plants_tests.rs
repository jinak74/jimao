use super::*;
use crate::rules::ruleset::RuleSet;

fn processed(ini: &str) -> RuleSet {
    let processed = RulesLayerStack::new(IniFile::from_str(ini))
        .process()
        .expect("country power plant rules parse");
    RuleSet::from_processed_rules(&processed).expect("country power plant projection")
}

const REGISTRY: &str = "\
[General]\nGDIPowerPlant=GAPOWR\nNodRegularPower=NAPOWR\nNodAdvancedPower=NAAPWR\n\
[BuildingTypes]\n0=GAPOWR\n1=NAAPWR\n2=NAPOWR\n\
[GAPOWR]\n[NAAPWR]\n[NAPOWR]\n";

fn plants(rules: &RuleSet, names: &[&str]) -> Vec<i32> {
    names
        .iter()
        .map(|name| rules.building_type_index(name).unwrap())
        .collect()
}

#[test]
fn ares_country_power_plants_keep_registered_building_identities() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = processed(&format!(
        "{REGISTRY}[Countries]\n0=Greece\n\
         [Greece]\nAI.PowerPlants=NAAPWR,UNKNOWN,NAPOWR\n"
    ));
    assert_eq!(
        rules.ares_power_plants("Greece", 0),
        plants(&rules, &["NAAPWR", "NAPOWR"])
    );
}

#[test]
fn ares_country_without_power_plants_answers_the_side_plants() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = processed(&format!("{REGISTRY}[Countries]\n0=Greece\n[Greece]\n"));
    assert_eq!(
        rules.ares_power_plants("Greece", 0),
        plants(&rules, &["GAPOWR"])
    );
    assert_eq!(
        rules.ares_power_plants("Greece", 1),
        plants(&rules, &["NAPOWR", "NAAPWR"])
    );
    assert!(rules.ares_power_plants("Greece", 2).is_empty());
    assert!(rules.ares_power_plants("Nowhere", 3).is_empty());
}

#[test]
fn ares_country_power_plants_follow_the_parent_copy_on_every_pass() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let mut layers = RulesLayerStack::new(IniFile::from_str(&format!(
        "{REGISTRY}[Countries]\n0=Greece\n1=Rome\n2=Sparta\n\
         [Greece]\nAI.PowerPlants=NAAPWR\n\
         [Rome]\nParentCountry=Greece\n\
         [Sparta]\nParentCountry=Greece\nAI.PowerPlants=NAPOWR\n"
    )));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[Greece]\nAI.PowerPlants=GAPOWR\n"),
    );
    let processed = layers.process().expect("country power plant map pass");
    let rules = RuleSet::from_processed_rules(&processed).expect("country power plant projection");
    assert_eq!(
        rules.ares_power_plants("Rome", 0),
        plants(&rules, &["NAAPWR"])
    );
    assert_eq!(
        rules.ares_power_plants("Sparta", 0),
        plants(&rules, &["NAPOWR"])
    );
    assert_eq!(
        rules.ares_power_plants("Greece", 0),
        plants(&rules, &["GAPOWR"])
    );
}
