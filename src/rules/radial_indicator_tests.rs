use super::ini_parser::IniFile;
use super::native_processing::{RulesLayerKind, RulesLayerStack};
use super::object_type::{ObjectCategory, ObjectType};
use super::ruleset::RuleSet;

fn fields(object: &ObjectType) -> serde_json::Value {
    serde_json::json!({
        "has_radial_indicator":object.has_radial_indicator(),
        "concentric":object.concentric_radial_indicator(),
        "gap_generator":object.gap_generator,
        "gap_radius":object.gap_radius_in_cells,
        "super_gap_radius":object.super_gap_radius_in_cells,
        "sensor_array":object.sensor_array,
        "cloak_generator":object.cloak_generator,
        "cloak_radius":object.cloak_radius_in_cells,
        "psychic_radius":object.psychic_detection_radius,
    })
}

fn assert_fields(object: &ObjectType, expected: &serde_json::Value) {
    for (key, value) in fields(object).as_object().unwrap() {

        if crate::rules::ares_switch::ares_way() && key.ends_with("gap_radius") {
            continue;
        }
        assert_eq!(value, &expected[key], "{} {key}", object.id);
    }
}

#[test]
fn ares_gap_radius_keeps_the_whole_int() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let ini = IniFile::from_str("[GAP]\nGapGenerator=yes\nGapRadiusInCells=128\n");
    let object =
        ObjectType::from_ini_section("GAP", ini.section_or_empty("GAP"), ObjectCategory::Building);
    assert_eq!(object.gap_radius_in_cells, 128);
    assert_eq!(object.building_sensor_range(false, None, true, false), 128);
}

#[test]
fn ares_radial_indicator_radius_answers_the_sensor_range() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=GAP\n1=PSY\n\
         [GAP]\nGapGenerator=yes\nGapRadiusInCells=10\nRadialIndicatorRadius=3\n\
         [PSY]\nPsychicDetectionRadius=9\n",
    ))
    .unwrap();
    let range = |name: &str| {
        rules
            .object(name)
            .unwrap()
            .building_sensor_range(true, Some(0x800), rules.ares(), rules.npatch_fixes())
    };
    assert_eq!(range("GAP"), 3);
    assert_eq!(range("PSY"), 9);
}

#[test]
fn npatch_sensor_array_ring_uses_the_weapon_range_not_the_cloak_radius() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=SENS\n1=CLAK\n\
         [SENS]\nSensorArray=yes\nCloakRadiusInCells=11\n\
         [CLAK]\nCloakGenerator=yes\nCloakRadiusInCells=11\n",
    ))
    .unwrap();
    let sensor = rules.object("SENS").unwrap();
    assert!(sensor.sensor_array && !sensor.cloak_generator);

    assert_eq!(sensor.building_sensor_range(false, Some(800), false, false), 11);
    assert_eq!(sensor.building_sensor_range(false, Some(800), false, true), 3);
    assert_eq!(sensor.building_sensor_range(true, Some(800), false, true), 3);
    assert_eq!(sensor.building_sensor_range(false, None, false, true), 0);

    let cloak = rules.object("CLAK").unwrap();
    assert!(cloak.cloak_generator && !cloak.sensor_array);
    assert_eq!(cloak.building_sensor_range(false, Some(800), false, true), 11);
}
