use crate::util::native_x87::{
    MaskedX87Chop53 as X87, MaskedX87Ordering, MaskedX87Value, NativeF32Bits, NativeF64Bits,
};

#[derive(Debug, Clone, Copy)]
pub(crate) struct DamageWarhead {
    pub cell_spread: f64,
    pub percent_at_max: f64,
    pub armor_multiplier: NativeF64Bits,
}

const KERNEL_LEPTONS_PER_CELL: NativeF32Bits = NativeF32Bits::from_bits(0x4380_0000);

#[inline]
fn decoded_f32(value: f64) -> MaskedX87Value {

    let raw = value.to_bits();
    let bits = if raw & 0x7ff0_0000_0000_0000 == 0x7ff0_0000_0000_0000 {

        let fraction = raw & 0x000f_ffff_ffff_ffff;
        let payload = (fraction >> 29) as u32;
        ((raw >> 32) as u32 & 0x8000_0000)
            | 0x7f80_0000
            | if fraction != 0 && payload == 0 {
                1
            } else {
                payload
            }
    } else {
        (value as f32).to_bits()
    };
    X87::load_f32(NativeF32Bits::from_bits(bits))
}

pub(crate) fn apply_warhead_damage(
    damage: i32,
    cell_spread: f64,
    percent_at_max: f64,
    armor_multiplier: NativeF64Bits,
    distance_leptons: i32,
    scenario_no_damage: bool,
    max_damage: i32,
) -> i32 {

    if damage == 0 || scenario_no_damage {
        return 0;
    }

    if damage < 0 {
        return if distance_leptons < 8 { damage } else { 0 };
    }

    let exact_damage = X87::load_i32(damage);
    let damage_spill = X87::store_f32_masked_chop(exact_damage);
    let product_spill =
        X87::store_f32_masked_chop(X87::mul(exact_damage, decoded_f32(percent_at_max)));
    let stored_damage = X87::load_f32(damage_spill);
    let stored_product = X87::load_f32(product_spill);

    let spread = X87::ftol_i32_low_masked(X87::mul(
        decoded_f32(cell_spread),
        X87::load_f32(KERNEL_LEPTONS_PER_CELL),
    ));
    let falloff = if matches!(
        X87::compare(stored_product, stored_damage),
        MaskedX87Ordering::Less | MaskedX87Ordering::Greater
    ) && spread != 0
    {

        let difference = X87::sub(stored_damage, stored_product);
        let scaled_difference = X87::mul(
            difference,
            X87::load_i32(spread.wrapping_sub(distance_leptons)),
        );
        let divided = X87::div(scaled_difference, X87::load_i32(spread));
        X87::ftol_i32_low_masked(X87::add(divided, stored_product))
    } else {
        damage
    };

    let scaled = X87::ftol_i32_low_masked(X87::mul(
        X87::load_i32(falloff.max(0)),
        X87::load_f64(armor_multiplier),
    ));

    scaled.min(max_damage)
}

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "kernel_tests.rs"]
mod native_tests;
