use super::*;
use crate::util::fnv::{FNV1A64_OFFSET_BASIS, fnv1a64_fold_bytes};
use serde_json::Value;

fn int(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}

#[test]
fn generated_bytes_read_rows_below() {
    let frames = RippleFrames::generate(TrigTable::embedded());
    let mut moves: Vec<[i32; 2]> = frames
        .bytes()
        .iter()
        .filter_map(|&byte| displacement(byte))
        .collect();
    moves.sort_unstable();
    moves.dedup();
    assert_eq!(moves, [[0, 2], [0, 4], [0, 6], [0, 8], [0, 10]]);
}
