use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::game_entity::GameEntity;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_object_admission::set_logic_order_for_test;

fn fixture(row: &serde_json::Value) -> (Simulation, RuleSet) {
    let input = &row["input"];
    let category = if input["kind"] == "building" {
        "BuildingTypes"
    } else {
        "VehicleTypes"
    };
    let mut rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[{category}]\n0=SIGNED\n[SIGNED]\nStrength={}\nSelfHealing={}\n",
        input["strength"],
        if input["self_healing"] == true {
            "yes"
        } else {
            "no"
        }
    )))
    .unwrap();
    rules.general.repair_rate_minutes = f64::from_bits(
        u64::from_str_radix(input["repair_rate_bits"].as_str().unwrap(), 16).unwrap(),
    );
    let mut sim = Simulation::new();
    let mut entity = GameEntity::test_default(1, "SIGNED", "Americans", 2, 2);
    entity.set_type_ref_for_test(sim.interner.intern("SIGNED"));
    entity.set_owner_for_test(sim.interner.intern("Americans"));
    entity
        .health
        .set_for_test(input["current"].as_i64().unwrap() as i32);
    entity.estimated_health = crate::sim::estimated_health::EstimatedHealth::from_raw(-987654321);
    entity.set_category_for_test(if input["kind"] == "building" {
        EntityCategory::Structure
    } else {
        EntityCategory::Unit
    });
    entity.lifecycle.set_in_limbo_for_test(false);
    sim.substrate.entities.insert(entity);
    sim.session
        .set_binary_frame_for_test(input["frame"].as_u64().unwrap() as u32);
    set_logic_order_for_test(
        &mut sim.substrate,
        &mut sim.terrain_objects,
        &mut sim.projectiles,
        &mut sim.waves,
        sim.smudge_grid.as_ref(),
        vec![1],
    );
    (sim, rules)
}

#[test]
fn building_damage_fire_runs_before_yellow_crossing_selfheal() {
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=B\n[B]\nStrength=100\nSelfHealing=yes\n[General]\nRepairRate=1\n[AudioVisual]\nConditionYellow=50%\n"
    )).unwrap();
    rules.general.repair_rate_minutes = 1.0;
    let mut sim = Simulation::new();
    let id = sim.substrate.allocate_stable_id();
    let mut building = GameEntity::test_default_of_category(
        id,
        "B",
        "A",
        2,
        2,
        crate::map::entities::EntityCategory::Structure,
    );
    building.set_type_ref_for_test(sim.interner.intern("B"));
    building.set_owner_for_test(sim.interner.intern("A"));
    building.health.set_for_test(50);
    sim.substrate.entities.insert(building);
    sim.reveal(id);
    sim.session.set_binary_frame_for_test(900);
    sim.object_ai_stage(Some(&rules));
    let building = sim.entities().get(id).unwrap();
    assert_eq!(building.health.current(), 51);
    assert!(
        building.damage_fires.is_active(),
        "43FC39 precedes6FA756 INC"
    );
    sim.session.set_binary_frame_for_test(901);
    sim.object_ai_stage(Some(&rules));
    assert!(!sim.entities().get(id).unwrap().damage_fires.is_active());
}
