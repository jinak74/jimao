use super::*;
use serde_json::Value;

pub(crate) fn f64_bits(value: &Value) -> NativeF64Bits {
    NativeF64Bits::from_bits(
        u64::from_str_radix(value.as_str().unwrap().trim_start_matches("0x"), 16).unwrap(),
    )
}

pub(crate) fn decode_hex(value: &Value) -> Vec<u8> {
    let hex = value.as_str().unwrap();
    assert_eq!(hex.len() % 2, 0);
    hex.as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}
