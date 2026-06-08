use super::ini_parser::IniFile;
use super::native_processing::{
    NativeTypeConstructorFamily, ProcessedRulesLayers, RulesLayerKind, RulesLayerStack,
};
use super::ruleset::RuleSet;
use serde_json::{Value, json};

#[test]
#[ignore = "slow; CI runs it"]
fn infantry_disguise_defaults_use_retained_native_scalar_reads_and_retail_layers() {
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[General]\nAlliedDisguise=A\nSovietDisguise=B\nThirdDisguise=C\n",
    ));
    let read = |layers: &RulesLayerStack| RuleSet::from_rules_layers(layers).unwrap();
    let first = read(&layers);
    assert_eq!(
        first.general.infantry_disguises,
        [Some("A".into()), Some("B".into()), Some("C".into())]
    );
    assert!(
        first
            .type_array_index(super::object_type::ObjectCategory::Infantry, "A")
            .is_some()
    );
    layers.push(
        RulesLayerKind::LangRule,
        IniFile::from_str("[General]\nAlliedDisguise=\nsovietdisguise=WRONGCASE\n"),
    );
    let retained = read(&layers);
    assert_eq!(
        retained.general.infantry_disguises,
        first.general.infantry_disguises
    );
    layers.push(
        RulesLayerKind::GameMode,
        IniFile::from_str("[General]\nSovietDisguise=<none>\nThirdDisguise=D\n"),
    );
    let changed = read(&layers);
    assert_eq!(
        changed.general.infantry_disguises,
        [Some("A".into()), None, Some("D".into())]
    );
    assert_ne!(
        changed.simulation_config_hash(),
        first.simulation_config_hash()
    );
    let defaults = read(&RulesLayerStack::new(IniFile::from_str(
        "[General]\nMaximumCheerRate=1\n",
    )));
    assert_eq!(defaults.general.infantry_disguises, [None, None, None]);

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(
        &IniFile::from_str("[General]\nAlliedDisguise=\n"),
    ) else {
        return;
    };
    assert_eq!(
        retail.rules.general.infantry_disguises,
        [Some("E1".into()), Some("E2".into()), Some("INIT".into())]
    );
}

pub(super) fn cached_sections(sections: &Value) -> IniFile {
    let mut ini = IniFile::empty();
    for (name, entries) in sections.as_object().unwrap() {
        let section = ini.projection_section_mut(name);
        for (key, value) in entries.as_object().unwrap() {

            section.set(key, value.as_str().unwrap());
        }
    }
    ini
}

fn constructor_layers() -> RulesLayerStack {

    RulesLayerStack::new(IniFile::from_str("[VehicleTypes]\n0=MGTK\n"))
}

fn append_native_layer(layers: &mut RulesLayerStack, source: &Value) {
    if source["absent"] == true {
        assert_eq!(source["file"], "LANGRULE.INI");
        return;
    }
    let kind = match source["file"].as_str().unwrap() {
        "RULESMD.INI" => RulesLayerKind::RulesMd,
        "LANGRULE.INI" => RulesLayerKind::LangRule,
        "MPBattleMD.ini" => RulesLayerKind::GameMode,
        "XMP03T4.MAP" => RulesLayerKind::Scenario,
        other => panic!("unexpected native Mirage source {other}"),
    };
    layers.push(kind, cached_sections(&source["sections"]));
}

fn selected_layers(native: &Value) -> RulesLayerStack {
    let mut layers = constructor_layers();
    for source in native["retail"]["layers"].as_array().unwrap() {
        append_native_layer(&mut layers, source);
    }
    layers
}

fn assert_flags(rules: &RuleSet, expected: &Value, context: &str) {
    let mgtk = rules.object("MGTK").expect("registered MGTK");
    assert_eq!(
        json!({
            "CanDisguise": u8::from(mgtk.can_disguise),
            "PermaDisguise": u8::from(mgtk.perma_disguise),
            "DetectDisguise": u8::from(mgtk.detect_disguise),
            "DisguiseWhenStill": u8::from(mgtk.disguise_when_still),
        }),
        *expected,
        "{context}"
    );
}

fn assert_general(rules: &RuleSet, expected: &Value, context: &str) {
    assert_eq!(
        json!(rules.general.default_mirage_disguises),
        expected["disguises"],
        "{context}: retained resolved TerrainType slots"
    );
    assert_eq!(
        json!(rules.general.infantry_blink_disguise_time),
        expected["infantry_blink_disguise_time"],
        "{context}: signed reveal duration"
    );
}

fn assert_reader_state(rules: &RuleSet, expected: &Value, context: &str) {
    assert_flags(rules, &expected["type"], context);
    assert_general(rules, &expected["general"], context);
}

fn observe_native_allocations(expected: &Value, allocations: &mut Vec<(String, String)>) {
    let pointers = expected["pointers"].as_array().unwrap();
    let names = expected["disguises"].as_array().unwrap();
    assert_eq!(pointers.len(), names.len(), "native pointer/name receipt");
    for (pointer, name) in pointers.iter().zip(names) {
        let pointer = pointer.as_str().unwrap();
        let name = name.as_str().unwrap();
        if let Some((_, stored_name)) = allocations.iter().find(|(seen, _)| seen == pointer) {
            assert_eq!(stored_name, name, "native retained TerrainType identity");
        } else {
            allocations.push((pointer.to_owned(), name.to_owned()));
        }
    }
}

fn assert_general_pass(
    layers: &RulesLayerStack,
    expected: &Value,
    count: &Value,
    allocations: &mut Vec<(String, String)>,
    context: &str,
) {
    let processed = layers.process().expect("production ordered Rules passes");
    let rules = RuleSet::from_processed_rules(&processed).unwrap();
    assert_general(&rules, expected, context);
    assert_eq!(
        json!(processed.default_mirage_disguises()),
        expected["disguises"],
        "{context}: native list owner"
    );
    observe_native_allocations(expected, allocations);
    assert_terrain_identities(&processed, &rules, allocations, count, context);
}

fn assert_terrain_identities(
    processed: &ProcessedRulesLayers,
    rules: &RuleSet,
    allocations: &[(String, String)],
    count: &Value,
    context: &str,
) {

    let expected_names: Vec<_> = allocations.iter().map(|(_, name)| name.as_str()).collect();
    let registry = processed
        .ini()
        .section("TerrainTypes")
        .unwrap()
        .registry_ids();
    assert_eq!(
        json!(registry.len()),
        *count,
        "{context}: native registry count"
    );
    assert_eq!(
        registry, expected_names,
        "{context}: allocation order and spelling"
    );
    let constructed: Vec<_> = processed
        .native_type_construction_trace()
        .events()
        .iter()
        .filter(|event| event.family() == NativeTypeConstructorFamily::TerrainType)
        .map(|event| event.native_stored_id())
        .collect();
    assert_eq!(
        constructed, expected_names,
        "{context}: constructor identities"
    );
    assert_eq!(
        rules.terrain_object_types.len(),
        registry.len(),
        "{context}"
    );
    for name in &rules.general.default_mirage_disguises {
        let terrain = rules
            .terrain_object_type_case_insensitive(name)
            .expect("Mirage slot resolves to its allocated TerrainType");
        assert_eq!(terrain.name, *name, "{context}: stored TerrainType name");
    }
}
