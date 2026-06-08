use super::*;
use crate::rules::projectile_type::ProjectileType;
use crate::rules::ruleset::RuleSet;
use serde_json::Value;

#[test]
fn production_kirov_projectile_retains_default_lightgold_shade53() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
        return;
    };
    let kirov = rules.object("ZEP").unwrap();

    assert_eq!(kirov.primary(), Some("BlimpBomb"));
    assert_eq!(kirov.elite_primary(), Some("BlimpBombE"));
    for name in [kirov.primary().unwrap(), kirov.elite_primary().unwrap()] {
        let projectile = rules.weapon(name).unwrap().projectile.as_deref().unwrap();
        let kind = rules.projectile(projectile).unwrap();
        assert_eq!(kind.id, "BlimpBombP");
        assert_eq!(kind.voxel_image_load(), Some("ZBOMB"));
        assert_eq!(
            kind.color_scheme(),
            1,
            "{name}: ctor0 -> ReadColor missing -> shade53"
        );
        assert_eq!(
            rules.color_schemes[kind.color_scheme() as usize / 2].name,
            "LightGold"
        );
    }
}

#[test]
fn projectile_color_uses_current_registry_and_survives_layer_handoff() {
    let first = IniFile::from_str(
        "[VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=GUN\n[GUN]\nProjectile=SHOT\n[Colors]\nFirst=0,0,0\n[SHOT]\nColor=Later\n",
    );
    let first = RulesLayerStack::new(first).process().unwrap();
    let (_, receipt) = first.into_ini_and_native_type_construction_trace();
    let mut registry = receipt.into_registry_state_discarding_events();
    for (body, expected) in [
        ("[Colors]\nLater=1,2,3\n", 0),
        ("[SHOT]\nName=present, Color absent\n", 1),
        ("[SHOT]\nColor=Later\n", 3),
        ("[Other]\nName=whole SHOT section absent\n", 3),
        ("[SHOT]\nColor=unknown\n", 3),
    ] {
        let processed = RulesLayerStack::new(IniFile::from_str(body))
            .process_with_fixed_art_and_registry_state(&IniFile::empty(), registry)
            .unwrap();
        let rules = RuleSet::from_processed_rules(&processed).unwrap();
        assert_eq!(
            rules.projectile("SHOT").unwrap().color_scheme(),
            expected,
            "{body}"
        );
        let (_, receipt) = processed.into_ini_and_native_type_construction_trace();

        registry = serde_json::from_value(
            serde_json::to_value(receipt.into_registry_state_discarding_events()).unwrap(),
        )
        .unwrap();
    }
}

#[test]
fn projectile_voxel_load_retains_attempt_identity_independently_of_shp_and_inviso() {

    let art = IniFile::from_str("[V]\nVoxel=yes\n[S]\nVoxel=no\n");
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=GUN\n[GUN]\nProjectile=SHOT\n",
    ));
    for (body, expected, expected_shp) in [
        ("[SHOT]\nImage=V\nInviso=yes\n", Some("V"), None),
        ("[SHOT]\nName=missing Image, still Voxel\n", Some(""), None),
        ("[SHOT]\nImage=S\n", Some(""), Some("S")),
        ("[SHOT]\nImage=V\n", Some("V"), Some("S")),
        ("[Other]\nName=absent SHOT\n", Some("V"), Some("S")),
    ] {
        layers.push(RulesLayerKind::Scenario, IniFile::from_str(body));
        let processed = layers.process_with_fixed_art(&art).unwrap();
        let rules = RuleSet::from_processed_rules(&processed).unwrap();
        let kind = rules.projectile("SHOT").unwrap();
        assert!(kind.inviso, "{body}");
        assert_eq!(kind.voxel_image_load(), expected, "{body}");
        assert_eq!(
            kind.image_loads.first().map(|load| load.image.as_str()),
            expected_shp,
            "base non-Voxel SHP load precedes Bullet Inviso: {body}"
        );
    }
}

fn compare(actual: &ProjectileType, expected: &Value, context: &str) {
    assert_eq!(
        actual.image.as_deref().unwrap_or(""),
        expected["image"].as_str().unwrap(),
        "{context} Image"
    );
    for (name, value) in [
        ("voxel", actual.voxel),
        ("theater", actual.theater),
        ("new_theater", actual.new_theater),
        ("inverse_rotates", actual.rotates),
        ("flat", actual.flat),
        ("anim_palette", actual.anim_palette),
        ("inviso", actual.inviso),
    ] {
        assert_eq!(value, expected[name].as_bool().unwrap(), "{context} {name}");
    }
    for (name, value) in [
        ("anim_low", actual.anim_low),
        ("anim_high", actual.anim_high),
        ("anim_rate", actual.anim_rate),
        ("spawn_delay", actual.spawn_delay),
    ] {
        assert_eq!(
            i64::from(value),
            expected[name].as_i64().unwrap(),
            "{context} {name}"
        );
    }
    assert_eq!(
        actual.trailer.as_deref(),
        expected["trailer"].as_str(),
        "{context} Trailer"
    );
    let image_load = actual.image_loads.first().map(|load| {
        serde_json::json!({
            "image": load.image, "theater": load.theater, "new_theater": load.new_theater,
        })
    });
    assert_eq!(
        image_load,
        expected["image_load"]
            .as_object()
            .map(|_| expected["image_load"].clone()),
        "{context} admitted image load"
    );
}

#[test]
fn effective_projectile_art_changes_configuration_hash_and_rejects_old_restore() {
    use crate::sim::snapshot::{GameSnapshot, SnapshotError};
    let ini = IniFile::from_str(
        "[VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=GUN\n[GUN]\nProjectile=SHOT\n[SHOT]\nImage=IMAGE\n",
    );
    let make = |body: &str| {
        RuleSet::from_ini_with_fixed_art_for_test(
            &ini,
            &IniFile::from_str(&format!("[IMAGE]\n{body}")),
        )
        .unwrap()
    };
    let original = make("");
    let sim = crate::sim::world::Simulation::new();
    let bytes =
        GameSnapshot::save_validated(&sim, 11, original.simulation_config_hash(), "Bullet ART", 0);
    for field in [
        "Voxel=yes",
        "Theater=yes",
        "NewTheater=yes",
        "Rotates=yes",
        "Flat=yes",
        "AnimPalette=yes",
        "AnimLow=1",
        "AnimHigh=2",
        "AnimRate=3",
        "SpawnDelay=4",
        "Trailer=TRAIL",
    ] {
        let changed = make(field);
        assert_eq!(original.source_ini_hash(), changed.source_ini_hash());
        assert_ne!(
            original.simulation_config_hash(),
            changed.simulation_config_hash(),
            "{field}"
        );
        assert!(
            matches!(
                GameSnapshot::load_validated(
                    &bytes,
                    11,
                    changed.simulation_config_hash(),
                    &sim.session.map_name()
                ),
                Err(SnapshotError::RulesMismatch { .. })
            ),
            "{field}"
        );
    }
    assert_eq!(
        original.simulation_config_hash(),
        make("Image=UNREAD_REDIRECT\nRotates=no\nAnimLow=0\nSpawnDelay=3").simulation_config_hash()
    );
}
