use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::combat::Health;
use serde_json::Value;

fn bits(row: &Value, key: &str) -> NativeF64Bits {
    NativeF64Bits::from_bits(u64::from_str_radix(row[key].as_str().unwrap(), 16).unwrap())
}

#[test]
fn distance_term_reads_the_weapon_range_in_leptons() {
    for (range, score) in [("-1", 100_000), ("-1.5", 99_990)] {
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[VehicleTypes]\n0=SCORER\n1=CANDIDATE\n\
             [SCORER]\nStrength=100\nPrimary=Gun\n[CANDIDATE]\nStrength=100\n\
             [Gun]\nDamage=1\nRange={range}\nWarhead=HE\n[HE]\nCellSpread=0\n"
        )))
        .unwrap();
        let mut interner = crate::sim::intern::test_interner();
        let mut entities = EntityStore::new();
        let mut scorer = GameEntity::test_default(1, "SCORER", "Americans", 2, 2);
        scorer.set_type_ref_for_test(interner.intern("SCORER"));
        entities.insert(scorer);
        let mut candidate = GameEntity::test_default(2, "CANDIDATE", "Soviet", 2, 2);
        candidate.set_type_ref_for_test(interner.intern("CANDIDATE"));
        entities.insert(candidate);
        let result = calculate_threat_score(
            &entities,
            1,
            2,
            &rules,
            &interner,
            None,
            None,
            ThreatCoefficients {
                my_effectiveness: 0.0,
                target_effectiveness: 0.0,
                target_special_threat: 0.0,
                target_strength: 0.0,
                target_distance: -10.0,
            },
            ThreatReference::NullCoord,
            None,
            0,
        )
        .unwrap();

        assert_eq!(truncate_score(result), score, "Range={range}");
    }
}
