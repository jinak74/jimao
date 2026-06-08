use super::*;
use crate::rules::country_loading::AresCountryLoading;
use crate::util::save_codec;
use serde_json::{Value, json};

fn loading_from(value: &Value) -> AresCountryLoading {
    serde_json::from_value(json!({
        "file": value["file"], "palette": value["palette"],
        "name": value["name"], "special": value["special"], "brief": value["brief"],
        "color": value["color"].as_u64().unwrap() as u32 as i32,
    }))
    .unwrap()
}

fn assert_loading(loading: &AresCountryLoading, expected: &Value, label: &str) {
    assert_eq!(
        loading.files(),
        (
            expected["file"].as_str().unwrap(),
            expected["palette"].as_str().unwrap()
        ),
        "{label}"
    );
    assert_eq!(
        loading.labels(),
        [
            expected["name"].as_str().unwrap(),
            expected["special"].as_str().unwrap(),
            expected["brief"].as_str().unwrap()
        ],
        "{label}"
    );
    assert_eq!(
        loading.color_index(),
        expected["color"].as_u64().unwrap() as u32 as i32,
        "{label}"
    );
}

#[test]
fn ares_country_loading_production_passes_and_save_keep_gui_without_sim_hash_changes() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let root = IniFile::from_str(
        "[Countries]\n0=PARENT\n1=CHILD\n[Colors]\nFirst=0,0,128\nSecond=120,255,255\n[PARENT]\nFile.LoadScreen=parent.shp\nLoadScreenText.Name=Name:Parent\n[CHILD]\nParentCountry=PARENT\nFile.LoadScreen=child.shp\nLoadScreenText.Name=Name:Child\n",
    );
    let map = IniFile::from_str(
        "[CHILD]\nFile.LoadScreen=ignored-map.shp\nLoadScreenText.Name=Ignored\nLoadScreenText.Color=Second\n",
    );
    let mut layers = RulesLayerStack::new(root.clone());
    layers.push(RulesLayerKind::Scenario, map);
    let processed = layers.process().unwrap();
    let state = processed.native_registry_state();
    let child = state.families[&RulesTypeFamily::Country][1]
        .country_veterancy
        .loading();
    assert_eq!(child.files().0, "parent.shp");
    assert_eq!(child.labels()[0], "Name:Parent");
    assert_eq!(child.color_index(), 2);
    let before_hash = {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        state.families[&RulesTypeFamily::Country][1]
            .country_veterancy
            .hash(&mut h);
        h.finish()
    };
    let bytes = save_codec::serialize(state).unwrap();
    let restored: NativeRulesRegistryState = save_codec::deserialize(&bytes).unwrap();
    let mut reader = RulesPassProcessor::with_registry_state(restored);
    reader.process_house_family(&root, true);
    let country = &reader.families[&RulesTypeFamily::Country][1].country_veterancy;
    assert_eq!(country.loading().files().0, "child.shp");
    assert_eq!(country.loading().labels()[0], "Name:Child");
    let mut h = std::collections::hash_map::DefaultHasher::new();
    country.hash(&mut h);
    assert_eq!(
        h.finish(),
        before_hash,
        "GUI changes cannot affect simulation CRC"
    );
}
