use super::*;
use crate::rules::ruleset::{CountryIdx, RuleSet, SideIdx};
use serde_json::{Value, json};

fn ordered_ini(sections: &Value) -> IniFile {

    IniFile::from_sections_for_test(sections.as_array().unwrap().iter().map(|input| {
        let mut section = IniSection::new(input["name"].as_str().unwrap().to_owned());
        for entry in input["entries"].as_array().unwrap() {
            section.set(entry[0].as_str().unwrap(), entry[1].as_str().unwrap());
        }
        section
    }))
}

fn reader_ini(row: &Value) -> IniFile {
    row["physical_ini"]
        .as_str()
        .map_or_else(|| ordered_ini(&row["ordered_sections"]), IniFile::from_str)
}

fn assert_registry(
    families: &HashMap<RulesTypeFamily, Vec<ProcessedType>>,
    expected: &Value,
    context: &str,
) {
    let actual_countries: Vec<_> = families
        .get(&RulesTypeFamily::Country)
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(index, member)| {
            json!({
                "index": index,
                "id": member.native_stored_id,
                "name": member.body.read_name("Name", 0x31)
                    .unwrap_or(&member.native_stored_id),
                "color": member.country_color_scheme,
                "side": member.country_side_index,
            })
        })
        .collect();
    let expected_countries: Vec<_> = expected["countries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|member| {
            json!({
                "index": member["index"],
                "id": member["id"],
                "name": member["name"],
                "color": member["color"],
                "side": member["side"],
            })
        })
        .collect();
    assert_eq!(actual_countries, expected_countries, "{context}: Countries");
    let actual_sides: Vec<_> = families
        .get(&RulesTypeFamily::Side)
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(index, member)| {
            json!({
                "index": index,
                "id": member.native_stored_id,
                "members": member.side_country_members,
            })
        })
        .collect();
    let expected_sides: Vec<_> = expected["sides"]
        .as_array()
        .unwrap()
        .iter()
        .map(|member| {
            json!({
                "index": member["index"],
                "id": member["id"],
                "members": member["members"],
            })
        })
        .collect();
    assert_eq!(
        actual_sides, expected_sides,
        "{context}: ordered Side vectors"
    );
}

fn assert_constructors(events: &[NativeTypeConstructionEvent], row: &Value, context: &str) {
    let expected: Vec<_> = row["native_calls"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|call| {
            let (family, registry) = match call["family"].as_str()? {
                "Country" => (NativeTypeConstructorFamily::HouseType, "countries"),
                "Side" => (NativeTypeConstructorFamily::Side, "sides"),
                other => panic!("unexpected native constructor family {other}"),
            };

            let native_id = call["id_before"].as_u64().unwrap() + 1;
            let stored_id = row["after"][registry]
                .as_array()
                .unwrap()
                .iter()
                .find(|member| member["native_id"].as_u64() == Some(native_id))
                .unwrap()["id"]
                .as_str()
                .unwrap();
            Some((family, stored_id))
        })
        .collect();
    assert_eq!(
        events
            .iter()
            .map(|event| (event.family(), event.native_stored_id()))
            .collect::<Vec<_>>(),
        expected,
        "{context}: original constructor order/stored identities"
    );
    let id_delta =
        row["after"]["id_cursor"].as_u64().unwrap() - row["before"]["id_cursor"].as_u64().unwrap();
    assert_eq!(
        events.len() as u64,
        id_delta,
        "{context}: bounded native ID delta"
    );
}

fn setup_processor(controls: &Value, row: &Value) -> RulesPassProcessor {
    let mut processor = RulesPassProcessor::default();
    let art = IniFile::empty();
    processor
        .apply_pass(
            &ordered_ini(&controls["ordered_palette_sections"]),
            &art,
            &crate::rules::sound_ini::EvaRegistry::default(),
            false,
            &crate::rules::sound_ini::SoundRegistry::default(),
        )
        .unwrap();
    processor
        .apply_pass(
            &ordered_ini(&row["ordered_setup_sections"]),
            &art,
            &crate::rules::sound_ini::EvaRegistry::default(),
            false,
            &crate::rules::sound_ini::SoundRegistry::default(),
        )
        .unwrap();
    assert_registry(&processor.families, &row["before"], "direct reader setup");
    assert_eq!(
        processor.native_type_construction_events.len() as u64,
        row["before"]["id_cursor"].as_u64().unwrap() - 1_000_000,
        "the supplied empty initial registries reached the observed constructor count"
    );
    processor
}

#[test]
fn side_lists_naming_earlier_sides_are_refused_past_jim_bound() {

    let chain = |prior: &str| vec![prior; 40].join(",");
    let rules = format!(
        "[Countries]\n0=Americans\n[Sides]\nS1=Americans\nS2={}\nS3={}\nS4={}\nS5={}\n",
        chain("S1"),
        chain("S2"),
        chain("S3"),
        chain("S4"),
    );
    let error = RulesLayerStack::new(IniFile::from_str(&rules))
        .process()
        .expect_err("S5 holds more members than JIM bounds");
    let RulesError::InvalidValue { section, key, .. } = error else {
        panic!("unexpected {error:?}");
    };
    assert_eq!((section.as_str(), key.as_str()), ("Sides", "S5"));

    let within = "[Countries]\n0=Americans\n[Sides]\nS1=Americans\nS2=S1,S1,Americans\n";
    let processed = RulesLayerStack::new(IniFile::from_str(within))
        .process()
        .unwrap();
    let (_, trace) = processed.into_ini_and_native_type_construction_trace();
    let state = trace.into_registry_state_discarding_events();
    let s2 = state.families[&RulesTypeFamily::Side]
        .iter()
        .find(|side| side.native_stored_id == "S2")
        .unwrap();
    assert_eq!(
        s2.side_country_members,
        [0, 0, 0],
        "duplicates stay, as gamemd keeps them"
    );
}
