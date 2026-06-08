pub const DRAGON_FRAME_TABLE: [i32; 32] = {
    let mut out = [0i32; 32];
    let mut i = 0;
    while i < 32 {
        out[i] = (28 - i as i32) & 31;
        i += 1;
    }
    out
};

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    #[test]
    fn dragon_frame_table_equals_gamemd_dump() {

        let expected: [i32; 32] = [
            28, 27, 26, 25, 24, 23, 22, 21, 20, 19, 18, 17, 16, 15, 14, 13, 12, 11, 10, 9, 8, 7, 6,
            5, 4, 3, 2, 1, 0, 31, 30, 29,
        ];
        assert_eq!(DRAGON_FRAME_TABLE, expected);
        for (i, &frame) in DRAGON_FRAME_TABLE.iter().enumerate() {
            assert_eq!(frame, (28 - i as i32) & 31);
        }
    }
}
