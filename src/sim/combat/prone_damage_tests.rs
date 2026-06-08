use super::infantry_prone_raw_damage;
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::warhead_type::WarheadType;
use crate::sim::game_entity::GameEntity;
use crate::sim::infantry::InfantryRuntime;
use serde_json::Value;

fn bits(value: &Value) -> u64 {
    u64::from_str_radix(value.as_str().unwrap(), 16).unwrap()
}

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn warhead(raw: &str) -> WarheadType {
    let ini = IniFile::from_str(&format!("[WH]\nProneDamage={raw}\n"));
    WarheadType::from_ini_section("WH", ini.section("WH").unwrap())
}

fn infantry(prone: bool) -> GameEntity {
    let mut entity = GameEntity::test_default(1, "E1", "Americans", 5, 5);
    entity.set_category_for_test(EntityCategory::Infantry);
    let mut runtime = InfantryRuntime::new();
    runtime.set_is_prone_for_test(prone);
    entity.infantry = Some(runtime);
    entity
}
