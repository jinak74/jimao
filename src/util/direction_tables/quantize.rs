pub fn dir_from_facing16(f: u16) -> u8 {
    ((((f >> 12) + 1) >> 1) & 7) as u8
}

pub fn round_facing16_to_8(f: u16) -> u8 {
    (((u32::from(f) >> 7) + 1) >> 1) as u8
}

pub fn step32_from_facing16(f16: u16) -> u8 {
    ((((f16 >> 10) + 1) >> 1) & 0x1F) as u8
}

pub fn muzzle_anim_index_8way(f16: u16) -> u8 {
    (dir_from_facing16(f16) + 1) & 7
}

pub fn ares_facing_bucket(count: u32, f16: u16) -> u32 {
    let Some(log2) = count.checked_ilog2().filter(|&log2| log2 >= 3) else {
        return 0;
    };
    let raw = u32::from(f16) + 0x2000;
    if log2 >= 16 {
        raw
    } else {
        (((raw >> (15 - log2)) + 1) >> 1) & ((1 << log2) - 1)
    }
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    #[test]
    fn dir_from_facing16_ignores_low_byte() {
        for hi in 0u8..=255 {
            for lo in [0u8, 1, 127, 255] {
                let f16 = ((hi as u16) << 8) | lo as u16;
                assert_eq!(
                    dir_from_facing16(f16),
                    crate::util::direction::direction_from_facing(hi),
                    "hi={hi} lo={lo}"
                );
            }
        }
    }
}
