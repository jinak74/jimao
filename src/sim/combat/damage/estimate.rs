use super::attacker::{FireDamageStages, fire_damage};
use super::kernel::{DamageWarhead, apply_warhead_damage};
use super::{DefenceDivisors, receive::defence_divides};

#[derive(Debug, Clone, Copy)]
pub(crate) struct EstimateInputs {

    pub damage: i32,

    pub zeroed: bool,

    pub stages: FireDamageStages,

    pub divisors: DefenceDivisors,

    pub warhead: Option<DamageWarhead>,

    pub scenario_no_damage: bool,

    pub max_damage: i32,
}

pub(crate) fn estimated_damage(inputs: &EstimateInputs) -> i32 {
    if inputs.zeroed {
        return 0;
    }
    if inputs.damage <= 0 {
        return inputs.damage;
    }
    let built = fire_damage(inputs.damage, false, &inputs.stages);
    let divided = defence_divides(built, &inputs.divisors);
    let Some(warhead) = inputs.warhead else {
        return 0;
    };
    apply_warhead_damage(
        divided,
        warhead.cell_spread,
        warhead.percent_at_max,
        warhead.armor_multiplier,
        0,
        inputs.scenario_no_damage,
        inputs.max_damage,
    )
}

#[cfg(all(test, tests_sim_combat_d_z))]
mod tests {
    use super::*;
    use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};
    use serde_json::Value;

    fn f64_bits(value: &Value) -> NativeF64Bits {
        NativeF64Bits::from_bits(u64::from_str_radix(value.as_str().unwrap(), 16).unwrap())
    }

    fn f32_bits(value: &Value) -> NativeF32Bits {
        NativeF32Bits::from_bits(u32::from_str_radix(value.as_str().unwrap(), 16).unwrap())
    }

    fn rank(bits: &Value) -> (bool, bool) {
        let rank = f32::from_bits(f32_bits(bits).bits());
        ((1.0..2.0).contains(&rank), rank >= 2.0)
    }

    fn widened_f32(bits: &Value) -> f64 {
        let raw = f32_bits(bits).bits();
        if raw & 0x7f80_0000 == 0x7f80_0000 {
            f64::from_bits(
                (u64::from(raw & 0x8000_0000) << 32)
                    | 0x7ff0_0000_0000_0000
                    | (u64::from(raw & 0x007f_ffff) << 29),
            )
        } else {
            f64::from(f32::from_bits(raw))
        }
    }

    fn category_armor(input: &Value) -> NativeF32Bits {
        let rtti =
            input["attacker_type_rtti_override"]
                .as_i64()
                .unwrap_or(match input["attacker_class"].as_str().unwrap() {
                    "aircraft" => 3,
                    "building" => 7,
                    "infantry" => 16,
                    _ => 40,
                });
        let slot = match rtti {
            16 => 0,
            40 => 1,
            3 => 2,
            7 if input["attacker_build_category"] == 5 => 4,
            7 => 3,
            _ => return NativeF32Bits::from_bits(1.0_f32.to_bits()),
        };
        f32_bits(&input["target_country_armor"][slot])
    }

}
