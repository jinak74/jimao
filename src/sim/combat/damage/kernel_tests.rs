use super::*;
use crate::util::native_x87::X87Chop53;
use serde::Deserialize;
use std::collections::BTreeSet;

#[derive(Deserialize)]
struct Corpus {
    row_count: usize,
    rows: Vec<Row>,
}

#[derive(Deserialize)]
struct Row {
    input: Input,
    result_i32: i32,
    callbacks: Vec<Callback>,
    floating_stores: Vec<Store>,
    original_code_and_tables_unchanged: bool,
}

#[derive(Deserialize)]
struct Input {
    name: String,
    scope: String,
    warhead_cell_spread: String,
    warhead_percent_at_max: String,
    warhead_verses: [String; 11],
    scenario_flags: u8,
    rules_max_damage: i32,
}

#[derive(Deserialize)]
struct Callback {
    name: String,
    damage: Option<i32>,
    warhead: Option<u32>,
    armor: Option<u8>,
    distance: Option<i32>,
}

#[derive(Deserialize)]
struct Store {
    instruction: String,
    bits: String,
}

fn f32_bits(bits: &str) -> NativeF32Bits {
    NativeF32Bits::from_bits(u32::from_str_radix(bits, 16).unwrap())
}

fn widened_f32(bits: &str) -> f64 {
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

fn verses(input: &Input) -> [f64; 11] {
    std::array::from_fn(|index| {
        f64::from_bits(u64::from_str_radix(&input.warhead_verses[index], 16).unwrap())
    })
}

#[test]
fn parser_admitted_percent_overflow_uses_native_masked_kernel() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::warhead_type::WarheadType;

    for authored in ["1e40", "-1e40"] {
        for (spread, expected) in [(0, 100), (1, 0)] {
            let ini = IniFile::from_str(&format!(
                "[WH]\nCellSpread={spread}\nPercentAtMax={authored}\n"
            ));
            let warhead = WarheadType::from_ini_section("WH", ini.section("WH").unwrap());
            assert!(warhead.percent_at_max_f64.is_infinite());
            let actual = apply_warhead_damage(
                100,
                warhead.cell_spread_f64,
                warhead.percent_at_max_f64,
                warhead
                    .interaction(crate::rules::armor::armor_index("plate"))
                    .multiplier(),
                0,
                false,
                i32::MAX,
            );
            assert_eq!(actual, expected, "PAM={authored}, spread={spread}");
        }
    }
}

#[test]
fn native_binary32_spill_can_change_distance_zero_damage() {
    let run = |spread| {
        apply_warhead_damage(
            16_777_217,
            spread,
            0.0,
            NativeF64Bits::ONE,
            0,
            false,
            i32::MAX,
        )
    };
    assert_eq!(run(1.0), 16_777_216);
    assert_eq!(run(0.0), 16_777_217);
}
