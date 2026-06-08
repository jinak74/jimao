use crate::util::native_x87::{MaskedX87Chop53 as X, NativeF32Bits, NativeF64Bits};

#[derive(Debug, Clone, Copy)]
pub(crate) struct FireDamageStages {

    pub house_firepower: NativeF64Bits,

    pub unit_firepower: NativeF64Bits,

    pub rank_firepower: Option<NativeF64Bits>,

    pub occupied: Option<NativeF32Bits>,

    pub bunkered: Option<NativeF32Bits>,

    pub open_topped: Option<NativeF32Bits>,

    pub ae_firepower: f64,
}

pub(crate) fn fire_damage(damage: i32, zeroed: bool, stages: &FireDamageStages) -> i32 {
    let mut damage = if zeroed { 0 } else { damage };
    if damage > 0 {

        damage = X::ftol_i32_low_masked(X::mul(
            X::mul(
                X::load_f64(stages.house_firepower),
                X::load_f64(stages.unit_firepower),
            ),
            X::load_i32(damage),
        ));

        damage = crate::sim::attach_effect::scale_i32(damage, stages.ae_firepower);
        if let Some(multiplier) = stages.rank_firepower {
            damage = X::ftol_i32_low_masked(X::mul(X::load_i32(damage), X::load_f64(multiplier)));
        }
    }
    for multiplier in [stages.occupied, stages.bunkered, stages.open_topped]
        .into_iter()
        .flatten()
    {
        damage = X::ftol_i32_low_masked(X::mul(X::load_i32(damage), X::load_f32(multiplier)));
    }
    damage
}

#[cfg(all(test, tests_sim_combat_d_z))]
mod tests {
    use super::*;
    use crate::rules::object_type::Ability;
    use crate::sim::combat::damage::receive::tests::object_with_ability;
    use crate::sim::combat::veterancy::{has_weapon_ability, rank_of};

    #[test]
    fn attach_effect_firepower_multiplies_between_the_fold_and_the_rank() {
        let stages = |ae_firepower| FireDamageStages {
            house_firepower: NativeF64Bits::ONE,
            unit_firepower: NativeF64Bits::ONE,
            rank_firepower: Some(NativeF64Bits::from_bits(1.5_f64.to_bits())),
            occupied: None,
            bunkered: None,
            open_topped: None,
            ae_firepower,
        };
        assert_eq!(fire_damage(100, false, &stages(2.0)), 300, "fold, AE, rank");
        assert_eq!(fire_damage(100, false, &stages(0.5)), 75);
        assert_eq!(fire_damage(100, false, &stages(0.0)), 0);
        assert_eq!(
            fire_damage(100, false, &stages(-1.0)),
            -150,
            "a negative multiplier flips the hit inside the positive gate"
        );
        assert_eq!(
            fire_damage(-10, false, &stages(2.0)),
            -10,
            "a heal skips the fold and the AE multiply"
        );
        assert_eq!(
            fire_damage(100, true, &stages(2.0)),
            0,
            "a zeroed weapon stays zero"
        );
    }
}
