use super::*;
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::world_fire::fireat_rearm_frames;
use crate::sim::timer::CdTimer;
use crate::util::save_codec;
use serde_json::Value;

fn int(row: &Value, key: &str) -> i32 {
    row[key].as_i64().unwrap() as i32
}

fn object(native: &Value, charge: bool, count: i32, gunner: bool, gattling: bool) -> ObjectType {
    let root = native["physical"]["layers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|layer| layer["file"] == "rulesmd.ini")
        .unwrap();
    let mut section = IniSection::new("FV".into());

    for (key, value) in root["sections"]["FV"].as_object().unwrap() {
        section.set(key, value.as_str().unwrap());
    }
    section.set("IsChargeTurret", if charge { "yes" } else { "no" });
    section.set("TurretCount", &count.to_string());
    section.set("Gunner", if gunner { "yes" } else { "no" });
    section.set("IsGattling", if gattling { "yes" } else { "no" });
    let mut registry = IniSection::new("VehicleTypes".into());
    registry.set("0", "FV");

    let rules =
        RuleSet::from_ini(&IniFile::from_sections_for_test([registry, section])).expect("FV rules");
    rules.object("FV").expect("FV type").clone()
}

fn assert_selection(entity: &GameEntity, expected: &Value, context: &str) {
    assert_eq!(
        (
            entity.current_weapon_number(),
            entity.current_turret_index()
        ),
        (int(expected, "weapon"), int(expected, "turret")),
        "{context}"
    );
}

fn replay_selector_events(entity: &mut GameEntity, object: &ObjectType, events: &Value) {
    let before_timer = entity.seldom.rearm_timer.timer();
    let before_delay = entity.seldom.turret_selection.charge_turret_delay;
    for event in events.as_array().unwrap() {
        assert_eq!(event["event"], "set_gunner", "unexpected native event");
        entity.set_gunner_weapon(int(event, "mode"), object, false);
    }
    assert_eq!(entity.seldom.rearm_timer.timer(), before_timer);
    assert_eq!(
        entity.seldom.turret_selection.charge_turret_delay,
        before_delay
    );
}

#[test]
fn ares_passenger_turret_follows_the_passenger_count() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=IFV\n[IFV]\nPassengers=5\nTurretCount=3\nPassengerTurret=yes\n",
    ))
    .unwrap();
    let object = rules.object("IFV").unwrap();
    let turret = |passengers: usize| {
        let mut entity = GameEntity::test_default(1, "IFV", "A", 1, 1);
        entity
            .passenger_role_mut_for_test()
            .ensure_hold()
            .set_passengers_for_test((10..10 + passengers as u64).collect());
        entity.update_passenger_turret(object);
        entity.current_turret_index()
    };
    assert_eq!((turret(0), turret(1), turret(4)), (0, 1, 2));
}
