use super::*;
use crate::rules::native_processing::{
    NativeRulesRegistryState, ProcessedRulesLayers, RulesLayerStack,
    process_native_rules_cold_start,
};
use crate::util::save_codec;
use serde_json::{Value, json};

fn cached_ini(sections: &Value) -> IniFile {
    let mut ini = IniFile::empty();
    for (name, values) in sections.as_object().unwrap() {
        let mut section = crate::rules::ini_parser::IniSection::new(name.clone());
        for (key, value) in values.as_object().unwrap() {
            section.set(key, value.as_str().unwrap());
        }
        ini.replace_first_section(section);
    }
    ini
}

fn state(processed: &ProcessedRulesLayers) -> Value {
    let (rate, step) = processed.ambient_change_inputs();
    let hex = |bits: NativeF64Bits| {
        bits.bits()
            .to_le_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    };
    json!({"rate_f64_le_hex":hex(rate),"step_f64_le_hex":hex(step)})
}

#[test]
fn retained_ambient_inputs_change_effective_configuration_identity() {
    let mut identities = Vec::new();
    for step in [".1", ".2"] {
        let first = RulesLayerStack::new(IniFile::from_str(&format!(
            "[AudioVisual]\nAmbientChangeStep={step}\n",
        )))
        .process()
        .unwrap();
        let (_, trace) = first.into_ini_and_native_type_construction_trace();
        let processed = RulesLayerStack::new(IniFile::empty())
            .process_with_fixed_art_and_registry_state(
                &IniFile::empty(),
                trace.into_registry_state_discarding_events(),
            )
            .unwrap();
        let rules = RuleSet::from_processed_rules(&processed).unwrap();
        identities.push((rules.source_ini_hash(), rules.simulation_config_hash()));
    }
    assert_eq!(identities[0].0, identities[1].0);
    assert_ne!(identities[0].1, identities[1].1);
}

#[test]
fn malformed_ambient_input_uses_shared_deterministic_parser_policy() {

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[AudioVisual]\nAmbientChangeRate=junk\nAmbientChangeStep=junk\n",
    ))
    .unwrap();
    assert!(!rules.general.ambient_change_rate_nonzero);
    assert_eq!(rules.general.ambient_change_interval_frames, 0);
    assert_eq!(rules.general.ambient_change_step, 0);
}
