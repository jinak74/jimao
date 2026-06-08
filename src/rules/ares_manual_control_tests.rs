use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::ruleset::RuleSet;
use crate::util::save_codec;

#[test]
fn ares_no_manual_fire_registry_save_retains_policy_and_configuration_identity() {
    for ares_way in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
        let continue_policy = |setting| {
            let initial = RulesLayerStack::new(IniFile::from_str(&format!(
                "[VehicleTypes]\n0=CONTROL\n[CONTROL]\nNoManualFire={setting}\n"
            )))
            .process()
            .unwrap();
            let (_, trace) = initial.into_ini_and_native_type_construction_trace();
            let registry = trace.into_registry_state_discarding_events();
            let registry =
                save_codec::deserialize(&save_codec::serialize(&registry).unwrap()).unwrap();
            let resumed = RulesLayerStack::new(IniFile::from_str(
                "[VehicleTypes]\n0=CONTROL\n[CONTROL]\nNoManualFire=invalid\n",
            ))
            .process_with_fixed_art_and_registry_state(&IniFile::empty(), registry)
            .unwrap();
            RuleSet::from_processed_rules(&resumed).unwrap()
        };
        let enabled = continue_policy("yes");
        let disabled = continue_policy("no");
        assert_eq!(
            enabled.object("CONTROL").unwrap().no_manual_fire(),
            ares_way,
        );
        assert!(!disabled.object("CONTROL").unwrap().no_manual_fire());
        assert_eq!(
            enabled.simulation_config_hash() != disabled.simulation_config_hash(),
            ares_way,
            "identical current source stacks must retain effective policy identity",
        );
    }
}

#[test]
fn ares_no_manual_fire_ignores_a_body_from_before_type_allocation() {
    let mut layers = RulesLayerStack::new(IniFile::from_str("[CONTROL]\nNoManualFire=yes\n"));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[VehicleTypes]\n0=CONTROL\n[CONTROL]\nStrength=100\n"),
    );
    let rules = RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap();
    assert!(!rules.object("CONTROL").unwrap().no_manual_fire());
}
