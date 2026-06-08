use super::*;
use serde::Deserialize;
use std::collections::BTreeSet;

#[derive(Deserialize)]
struct Row {
    input: Input,
    output_bits: Option<String>,
    ordering: Option<String>,
    integer_low: Option<i32>,
    original_opcodes_authenticated: bool,
    agrees_with_unicorn: bool,
}

#[derive(Deserialize)]
struct Input {
    name: String,
    operation: String,
    lhs_format: String,
    lhs_bits: String,
    rhs_format: Option<String>,
    rhs_bits: Option<String>,
}

fn load(format: &str, bits: &str) -> MaskedX87Value {
    match format {
        "f32" => MaskedX87Chop53::load_f32(NativeF32Bits::from_bits(
            u32::from_str_radix(bits, 16).unwrap(),
        )),
        "f64" => MaskedX87Chop53::load_f64(NativeF64Bits::from_bits(
            u64::from_str_radix(bits, 16).unwrap(),
        )),
        _ => panic!("unknown operand format"),
    }
}
