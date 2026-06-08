use super::combat_weapon::{
    current_weapon, get_weapon, half_foundation, is_occupied, weapon_range,
};
use crate::map::entities::EntityCategory;
use crate::rules::foundation::FOUNDATION_TABLE;
use crate::rules::ini_parser::IniFile;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::{StringInterner, test_interner};
use crate::sim::passenger::PassengerRole;
use serde_json::Value;
use std::fmt::Write;

#[test]
fn ra2_garrison_fires_building_gun_without_yr_fields() {
    let ini = IniFile::from_str(
        "[BuildingTypes]\n0=HOUSE\n[InfantryTypes]\n0=E1\n\
         [HOUSE]\nStrength=800\nCanBeOccupied=yes\nPrimary=AlliedOccupyW\n\
         [E1]\nStrength=125\nPrimary=E1Rifle\n\
         [AlliedOccupyW]\nRange=7\nDamage=30\nWarhead=WH\n\
         [E1Rifle]\nRange=3\nDamage=15\nWarhead=WH\n[WH]\n",
    );
    let mut rules = RuleSet::from_ini(&ini).unwrap();
    rules.set_ra2_for_test(true);
    let object = rules.object("HOUSE").unwrap();

    assert!(!object.can_occupy_fire);
    assert!(
        object.occupants_fire(),
        "GetFireError's B1 reads the same answer"
    );
    let mut building = GameEntity::test_default_of_category(
        1, "HOUSE", "Test", 10, 10, EntityCategory::Structure,
    );
    building
        .passenger_role_mut_for_test()
        .occupants_mut()
        .add_for_test(2);
    let mut entities = EntityStore::new();
    entities.insert(GameEntity::test_default_of_category(
        2, "E1", "Test", 10, 10, EntityCategory::Infantry,
    ));
    let interner = test_interner();

    assert!(is_occupied(&building, object), "RA2 garrison must be armed");
    let selected = get_weapon(&building, object, 0, &entities, &rules, &interner).unwrap();
    assert_eq!(selected.id, "AlliedOccupyW", "RA2 fires the building gun");
    let reach = super::combat_weapon::occupied_reach_cells(object, &rules);
    assert_eq!(reach, 7, "RA2 uses the gun Range (Range=7) cells");
}
