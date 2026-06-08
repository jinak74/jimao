use super::*;
use serde_json::{Value, json};

fn fixture(root: &str) -> NativeRulesProcessOwner {
    NativeRulesProcessOwner::from_cold_start_sources(
        IniFile::from_str(root),
        None,
        IniFile::empty(),
        Arc::new(SoundRegistry::from_ini(&IniFile::empty())),
        Default::default(),
    )
    .unwrap()
}

fn snapshot(owner: &NativeRulesProcessOwner) -> Value {
    let state = owner.registry.as_ref().unwrap().registry_state();
    Value::Array(
        state
            .country_projection()
            .enumerate()
            .map(|(index, (id, body, ..))| {
                json!({"index":index,"id":id,"name":body.read_name("Name",0x31).unwrap_or(id),
                            "multiplay":u8::from(body.read_bool("Multiplay",false))
                })
            })
            .collect(),
    )
}

#[test]
fn session_country_allocation_projects_and_survives_until_type_reset() {
    let root = "[Countries]\n0=Alpha\n[Alpha]\nName=Alias\n[Orphan]\nName=Other\nMultiplay=yes\n";
    let mut owner = fixture(root);
    let settings = IniFile::from_str("[MultiPlayer]\nSide=Orphan\n");
    assert_eq!(owner.read_multiplayer_country(&settings, -1), 1);
    owner.refresh_multiplayer_country_bodies();
    let mut projection = RuleSet::from_ini(&IniFile::from_str(root)).unwrap();
    owner.project_multiplayer_countries(&mut projection);
    assert_eq!(
        projection.country_name(crate::rules::ruleset::CountryIdx(1)),
        Some("Orphan")
    );
    assert!(projection.country_multiplay("Orphan"));
    assert_eq!(owner.country_name(1), Some("Orphan"));

    owner.refresh_multiplayer_country_bodies();
    assert_eq!(owner.country_name(1), Some("Orphan"));
    let loaded = owner
        .load_scenario(
            NativeScenarioRulesPrefix::NonCampaign(None),
            &IniFile::empty(),
        )
        .unwrap();
    let (rules, _, _, receipt) = loaded.into_parts();
    assert!(rules.country_index("Orphan").is_none());
    assert_eq!(owner.country_name(0), Some("Alpha"));
    assert_eq!(owner.country_name(1), None);

    assert_eq!(receipt.pre_reset().event_count(), 0);
}

#[test]
fn a_country_refresh_projects_type_house_masks_again() {
    let root = "[Countries]\n0=Alpha\n[Alpha]\nName=Alias\n[Orphan]\nName=Other\nMultiplay=yes\n\
                [InfantryTypes]\n0=E1\n[E1]\nOwner=Orphan\nForbiddenHouses=Orphan\n";
    let mut owner = fixture(root);
    let settings = IniFile::from_str("[MultiPlayer]\nSide=Orphan\n");
    assert_eq!(owner.read_multiplayer_country(&settings, -1), 1);
    owner.refresh_multiplayer_country_bodies();
    let mut rules = RuleSet::from_ini(&IniFile::from_str(root)).unwrap();
    let masks = |rules: &RuleSet| {
        let e1 = rules.object("E1").unwrap();
        (e1.owner_mask(rules), e1.forbidden_houses_mask(rules))
    };
    assert_eq!(masks(&rules), (0, 0));
    owner.project_multiplayer_countries(&mut rules);
    assert_eq!(masks(&rules), (1 << 1, 1 << 1));
}
