use super::ini_parser::{IniFile, IniSection};
use super::native_processing::{ProcessedRulesLayers, RulesLayerStack};
use super::ruleset::RuleSet;
use crate::util::save_codec;

fn start() -> ProcessedRulesLayers {
    RulesLayerStack::new(IniFile::from_str(
        "[Countries]\n0=ZERO\n1=PARENT\n2=CHILD\n",
    ))
    .process()
    .unwrap()
}

fn advance(processed: ProcessedRulesLayers, body: &str) -> ProcessedRulesLayers {
    let (_, trace) = processed.into_ini_and_native_type_construction_trace();
    RulesLayerStack::new(IniFile::from_str(body))
        .process_with_fixed_art_and_registry_state(
            &IniFile::empty(),
            trace.into_registry_state_discarding_events(),
        )
        .unwrap()
}

#[test]
fn parent_state_survives_save_handoff_and_is_cleared_by_destructive_reset() {
    let processed = advance(start(), "[CHILD]\nParentCountry=PARENT\n");
    let bytes = save_codec::serialize(&processed).unwrap();
    let saved: ProcessedRulesLayers = save_codec::deserialize(&bytes).unwrap();
    assert_eq!(
        RuleSet::from_processed_rules(&saved)
            .unwrap()
            .simulation_config_hash(),
        RuleSet::from_processed_rules(&processed)
            .unwrap()
            .simulation_config_hash()
    );
    let continued = advance(saved, "");
    let rules = RuleSet::from_processed_rules(&continued).unwrap();
    assert_eq!(rules.country_parent_name("CHILD"), Some("PARENT"));
    let self_parent = advance(advance(start(), "[CHILD]\nName=CHILD\n"), "");
    assert_ne!(
        rules.simulation_config_hash(),
        RuleSet::from_processed_rules(&self_parent)
            .unwrap()
            .simulation_config_hash()
    );
    let (_, trace) = continued.into_ini_and_native_type_construction_trace();
    let reset = RulesLayerStack::new(IniFile::from_str("[Countries]\n0=CHILD\n"))
        .process_with_fixed_art_and_registry_state(
            &IniFile::empty(),
            trace
                .into_registry_state_discarding_events()
                .destructive_reset(),
        )
        .unwrap();
    assert_eq!(
        RuleSet::from_processed_rules(&reset)
            .unwrap()
            .country_parent_name("CHILD"),
        Some("")
    );
}

#[test]
fn retained_parent_lookup_aliases_and_order_enter_configuration_hash() {
    let make = |alias: &str, reverse: bool| {
        let registry = if reverse {
            "[Countries]\n0=ZERO\n1=CHILD\n2=PARENT\n"
        } else {
            "[Countries]\n0=ZERO\n1=PARENT\n2=CHILD\n"
        };
        let processed = RulesLayerStack::new(IniFile::from_str(&format!(
            "{registry}[PARENT]\nName={alias}\n[CHILD]\nParentCountry=ParentAlias\n"
        )))
        .process()
        .unwrap();
        RuleSet::from_processed_rules(&advance(processed, "")).unwrap()
    };
    let selected = make("ParentAlias", false);
    let missing = make("OtherAlias", false);
    let reordered = make("ParentAlias", true);
    assert_eq!(selected.source_ini_hash(), missing.source_ini_hash());
    assert_eq!(selected.source_ini_hash(), reordered.source_ini_hash());
    assert_ne!(
        selected.country_owner_mask("CHILD"),
        missing.country_owner_mask("CHILD")
    );
    assert_ne!(
        selected.country_owner_mask("CHILD"),
        reordered.country_owner_mask("CHILD")
    );
    assert_ne!(
        selected.simulation_config_hash(),
        missing.simulation_config_hash()
    );
    assert_ne!(
        selected.simulation_config_hash(),
        reordered.simulation_config_hash()
    );
}
