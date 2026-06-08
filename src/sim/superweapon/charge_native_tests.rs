use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::house_state::HouseState;
use crate::sim::rng::SimRng;
use serde_json::Value;

fn stock_rules() -> RuleSet {

    RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
         [BuildingTypes]\n0=YAPPET\n\
         [YAPPET]\nStrength=1000\nPower=-1000\n\
         SuperWeapon=PsychicDominatorSpecial\n\
         [SuperWeaponTypes]\n0=PsychicDominatorSpecial\n\
         [PsychicDominatorSpecial]\nType=PsychicDominator\n\
         RechargeTime=10\nIsPowered=yes\nShowTimer=yes\n",
    ))
    .unwrap()
}

fn int(row: &Value, key: &str) -> i32 {
    row[key].as_i64().unwrap().try_into().unwrap()
}

fn assert_state(instance: &SuperWeaponInstance, expected: &Value, label: &str) {
    assert_eq!(
        instance.charge_start_tick,
        int(expected, "start"),
        "{label}: start"
    );
    assert_eq!(
        instance.charge_duration,
        int(expected, "duration"),
        "{label}: duration"
    );
    assert_eq!(
        instance.is_active,
        expected["granted"].as_bool().unwrap(),
        "{label}: grant"
    );
    assert_eq!(
        instance.is_ready,
        expected["ready"].as_bool().unwrap(),
        "{label}: ready"
    );
    assert_eq!(
        instance.is_suspended,
        expected["held"].as_bool().unwrap(),
        "{label}: hold"
    );
    if let Some(custom) = expected["custom_recharge"].as_i64() {
        assert_eq!(
            i64::from(instance.custom_recharge_time),
            custom,
            "{label}: custom"
        );
    }
}

#[test]
fn pending_house_tech_tree_tail_is_hashed_and_saved() {
    let mut sim = Simulation::with_seed(0);
    let owner = sim.interner.intern("Confederation");
    sim.houses
        .register(HouseState::new(owner, 2, None, false, 0, 10));
    assert!(sim.houses.get_mut(&owner).unwrap().take_tech_recheck());
    let clean_hash = sim.state_hash();
    sim.houses.request_house_tech_tree_recheck(owner);
    let dirty_hash = sim.state_hash();
    assert_ne!(dirty_hash, clean_hash);
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "pending-super-recheck", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .unwrap()
        .sim;
    assert_eq!(restored.state_hash(), dirty_hash);
    assert!(restored.houses.get_mut(&owner).unwrap().take_tech_recheck());
    assert!(!restored.houses.get_mut(&owner).unwrap().take_tech_recheck());
    assert_eq!(restored.state_hash(), clean_hash);
}
