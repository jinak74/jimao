use super::HouseTracking;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::ruleset::RuleSet;
use crate::sim::house_state::HouseState;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::world::Simulation;
use crate::util::save_codec;

#[test]
fn keep_alive_retains_nullable_input_through_rules_registry_save() {
    let resume = |setting: Option<&str>| {
        let row = setting.map_or_else(String::new, |value| format!("KeepAlive={value}\n"));
        let initial = RulesLayerStack::new(IniFile::from_str(&format!(
            "[VehicleTypes]\n0=CONTROL\n[CONTROL]\n{row}",
        )))
        .process()
        .unwrap();
        let (_, trace) = initial.into_ini_and_native_type_construction_trace();
        let registry = trace.into_registry_state_discarding_events();
        let registry = save_codec::deserialize(&save_codec::serialize(&registry).unwrap()).unwrap();
        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[VehicleTypes]\n0=CONTROL\n[CONTROL]\nKeepAlive=<none>\n",
        ));
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[CONTROL]\nName=Retained\n"),
        );
        let resumed = layers
            .process_with_fixed_art_and_registry_state(&IniFile::empty(), registry)
            .unwrap();
        RuleSet::from_processed_rules(&resumed).unwrap()
    };
    let absent = resume(None);
    let yes = resume(Some("yes"));
    let no = resume(Some("none"));
    assert_eq!(absent.object("CONTROL").unwrap().keep_alive(), None);
    assert_eq!(
        yes.object("CONTROL").unwrap().keep_alive(),
        yes.ares_form().then_some(true)
    );
    assert_eq!(
        no.object("CONTROL").unwrap().keep_alive(),
        no.ares_form().then_some(false)
    );
    assert_eq!(
        yes.simulation_config_hash() != no.simulation_config_hash(),
        yes.ares_form(),
        "identical current layers retain the earlier effective input",
    );
    assert_eq!(
        absent.simulation_config_hash() != no.simulation_config_hash(),
        absent.ares_form(),
        "unset and explicit false are distinct type state",
    );
}
