use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

fn past_128() -> String {
    ",".repeat(130)
}

fn rules(source: &str) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(source)).expect("buffer rules")
}

#[test]
fn ares_rules_lists_read_long_values_and_skip_unknown_names() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules(&format!(
        "[InfantryTypes]\n0=E1\n[VehicleTypes]\n0=MCV\n[BuildingTypes]\n0=YARD\n\
         [E1]\nStrength=100\n[MCV]\nStrength=100\n[YARD]\nStrength=100\n\
         [General]\nAmerParaDropInf={},E1\nAmerParaDropNum=3,x,2\nBaseUnit=NOSUCH,MCV\n\
         [AI]\nBuildConst=NOYARD,YARD\nAIForcePredictionFudge=5,junk,80\n",
        past_128()
    ));
    assert_eq!(rules.general.amer_paradrop.infantry, ["E1"]);
    assert_eq!(rules.general.amer_paradrop.counts, [3, 2]);
    assert_eq!(rules.general.base_unit_types, ["MCV"]);
    assert_eq!(rules.build_const_types(), ["YARD"]);
    assert_eq!(rules.general.ai_force_prediction_fudge, [5, 80]);
    assert!(rules.object("NOSUCH").is_none() && rules.object("NOYARD").is_none());
}

#[test]
fn ares_type_lists_find_existing_types_only() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules(
        "[VehicleTypes]\n0=TANK\n[BuildingTypes]\n0=DEPOT\n[Animations]\n0=EXPA\n\
         [Warheads]\n0=HE\n\
         [TANK]\nStrength=100\nPrimary=Gun\nDock=NODEPOT,DEPOT\nDebrisMaximums=2,x,1\n\
         [DEPOT]\nStrength=100\n\
         [Gun]\nDamage=10\nRange=5\nWarhead=HE\nAnim=NOANIM,EXPA\n\
         [HE]\nAnimList=NOANIM,EXPA\nDebrisMaximums=x,4\n",
    );
    let tank = rules.object("TANK").unwrap();
    assert_eq!(tank.dock, ["DEPOT"]);
    assert_eq!(tank.debris_maximums, [2, 1]);
    assert_eq!(rules.weapon("Gun").unwrap().anim, ["EXPA"]);
    let warhead = rules.warhead("HE").unwrap();
    assert_eq!(warhead.anim_list, ["EXPA"]);
    assert_eq!(warhead.debris_maximums, [4]);
    assert!(rules.object("NODEPOT").is_none());
}

#[test]
fn ares_house_lists_read_past_128_bytes() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules(&format!(
        "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=TANK\n\
         [TANK]\nStrength=100\nRequiredHouses={},Russians\n",
        past_128()
    ));
    assert_eq!(
        rules.object("TANK").unwrap().required_houses_mask(&rules),
        0b10
    );
}
