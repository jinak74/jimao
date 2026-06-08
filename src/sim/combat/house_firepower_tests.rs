use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::{CountryDifficultyBiases, RuleSet};
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::{HouseDifficulty, HouseState};
use crate::sim::world::Simulation;
use crate::util::native_x87::NativeF64Bits;

fn scene(damage: i32, firepower: u64) -> (Simulation, RuleSet) {
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nVeteranCombat=1\nVeteranArmor=1\n\
         [CombatDamage]\nMaxDamage=2147483647\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [VehicleTypes]\n0=MTNK\n[InfantryTypes]\n0=E1\n\
         [MTNK]\nStrength=100\nPrimary=Gun\nVeteranAbilities=FIREPOWER\n\
         [E1]\nStrength=100\nArmor=plate\nVeteranAbilities=STRONGER\n\
         [Gun]\nDamage={damage}\nWarhead=WH\nProjectile=P\n\
         [P]\nInviso=yes\n\
         [WH]\nCellSpread=0\nPercentAtMax=1\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    ))).unwrap();
    let mut sim = Simulation::new();
    for (index, name) in ["Americans", "Russians"].into_iter().enumerate() {
        let owner = sim.interner.intern(name);
        let mut house = HouseState::new(owner, 0, Some(owner), index == 0, 0, 10);
        let mut general = rules.general.clone();
        general.difficulty_rows[1].firepower = f64::from_bits(if index == 0 {
            firepower
        } else {
            17f64.to_bits()
        });
        house.set_difficulty(
            HouseDifficulty::Normal,
            &general,
            CountryDifficultyBiases::default(),
            crate::rules::rule_policy::RulePolicy::stock_campaign(),
            index as i32,
            0,
        );
        sim.houses.register(house);
    }
    for (id, kind, owner, rx) in [(1, "MTNK", "Americans", 2), (2, "E1", "Russians", 3)] {
        let mut entity = GameEntity::test_default(id, kind, owner, rx, 2);
        entity.set_owner_for_test(sim.interner.get(owner).unwrap());
        entity.set_type_ref_for_test(sim.interner.intern(kind));

        entity.veterancy.set_rank_for_test(200);
        entity
            .seldom
            .crate_multipliers
            .set_firepower_multiplier_for_test(NativeF64Bits::from_bits(if id == 1 {
                1f64.to_bits()
            } else {
                19f64.to_bits()
            }));
        entity
            .seldom
            .crate_multipliers
            .set_armor_multiplier_for_test(NativeF64Bits::from_bits(if id == 1 {
                1f64.to_bits()
            } else {
                23f64.to_bits()
            }));
        sim.substrate.entities.insert(entity);
    }
    (sim, rules)
}

#[test]
#[cfg(feature = "phobos")]
fn phobos_firepower_multiplier_folds_the_constructor_stages() {
    use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};

    let stages = super::damage::attacker::FireDamageStages {
        house_firepower: NativeF64Bits::from_bits(1.5_f64.to_bits()),
        unit_firepower: NativeF64Bits::from_bits(2.0_f64.to_bits()),
        rank_firepower: Some(NativeF64Bits::from_bits(1.2_f64.to_bits())),
        occupied: Some(NativeF32Bits::from_bits(0.5_f32.to_bits())),
        bunkered: None,
        open_topped: None,
        ae_firepower: 1.1,
    };
    let value = super::phobos_firepower_multiplier(&stages);
    assert!((f64::from_bits(value.bits()) - 1.98).abs() < 1e-12);
}
