use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::native_processing::{ProcessedRulesLayers, RulesLayerKind, RulesLayerStack};
use crate::rules::ruleset::RuleSet;
use crate::util::save_codec;
use serde_json::Value;

fn discovery() -> IniFile {
    IniFile::from_str("[Warheads]\n0=HE\n")
}

fn control_pass(sections: &Value) -> IniFile {
    let mut text = String::new();
    for (name, keys) in sections.as_object().unwrap() {
        text.push_str(&format!("[{name}]\n"));
        for (key, value) in keys.as_object().unwrap() {
            text.push_str(&format!("{key}={}\n", value.as_str().unwrap()));
        }
    }
    IniFile::from_str(&text)
}

fn table(rules: &RuleSet) -> [u64; 11] {
    rules.warhead("HE").unwrap().verses_f64.map(f64::to_bits)
}

fn golden(state: &Value) -> [u64; 11] {
    std::array::from_fn(|index| {
        u64::from_str_radix(state["verses_bits"][index].as_str().unwrap(), 16).unwrap()
    })
}

fn continue_process(processed: ProcessedRulesLayers, pass: IniFile) -> ProcessedRulesLayers {
    let (_, trace) = processed.into_ini_and_native_type_construction_trace();
    RulesLayerStack::new(pass)
        .process_with_fixed_art_and_registry_state(
            &IniFile::empty(),
            trace.into_registry_state_discarding_events(),
        )
        .unwrap()
}
