use crate::util::native_x87::X87Chop53;

const COUNT_TABLE: [u32; 12] = [1, 9, 21, 37, 61, 89, 121, 161, 205, 253, 309, 369];

#[rustfmt::skip]
const OFFSET_TABLE: [(i16, i16); 369] = [
    (0, 0), (1, -1), (0, -1), (-1, -1), (-1, 0), (1, 0), (-1, 1), (0, 1), (1, 1),
    (-1, -2), (0, -2), (1, -2), (-2, -1), (2, -1), (-2, 0), (2, 0), (-2, 1), (2, 1),
    (-1, 2), (0, 2), (1, 2), (-1, -3), (0, -3), (1, -3), (-2, -2), (2, -2), (-3, -1),
    (3, -1), (-3, 0), (3, 0), (-3, 1), (3, 1), (-2, 2), (2, 2), (-1, 3), (0, 3),
    (1, 3), (-1, -4), (0, -4), (1, -4), (-3, -3), (-2, -3), (2, -3), (3, -3), (-3, -2),
    (3, -2), (-4, -1), (4, -1), (-4, 0), (4, 0), (-4, 1), (4, 1), (-3, 2), (3, 2),
    (-3, 3), (-2, 3), (2, 3), (3, 3), (-1, 4), (0, 4), (1, 4), (-1, -5), (0, -5),
    (1, -5), (-3, -4), (-2, -4), (2, -4), (3, -4), (-4, -3), (4, -3), (-4, -2), (4, -2),
    (-5, -1), (5, -1), (-5, 0), (5, 0), (-5, 1), (5, 1), (-4, 2), (4, 2), (-4, 3),
    (4, 3), (-3, 4), (-2, 4), (2, 4), (3, 4), (-1, 5), (0, 5), (1, 5), (-1, -6),
    (0, -6), (1, -6), (-3, -5), (-2, -5), (2, -5), (3, -5), (-4, -4), (4, -4), (-5, -3),
    (5, -3), (-5, -2), (5, -2), (-6, -1), (6, -1), (-6, 0), (6, 0), (-6, 1), (6, 1),
    (-5, 2), (5, 2), (-5, 3), (5, 3), (-4, 4), (4, 4), (-3, 5), (-2, 5), (2, 5),
    (3, 5), (-1, 6), (0, 6), (1, 6), (-1, -7), (0, -7), (1, -7), (-3, -6), (-2, -6),
    (2, -6), (3, -6), (-5, -5), (-4, -5), (4, -5), (5, -5), (-5, -4), (5, -4), (-6, -3),
    (6, -3), (-6, -2), (6, -2), (-7, -1), (7, -1), (-7, 0), (7, 0), (-7, 1), (7, 1),
    (-6, 2), (6, 2), (-6, 3), (6, 3), (-5, 4), (5, 4), (-5, 5), (-4, 5), (4, 5),
    (5, 5), (-3, 6), (-2, 6), (2, 6), (3, 6), (-1, 7), (0, 7), (1, 7), (-1, -8),
    (0, -8), (1, -8), (-3, -7), (-2, -7), (2, -7), (3, -7), (-5, -6), (-4, -6), (4, -6),
    (5, -6), (-6, -5), (6, -5), (-6, -4), (6, -4), (-7, -3), (7, -3), (-7, -2), (7, -2),
    (-8, -1), (8, -1), (-8, 0), (8, 0), (-8, 1), (8, 1), (-7, 2), (7, 2), (-7, 3),
    (7, 3), (-6, 4), (6, 4), (-6, 5), (6, 5), (-5, 6), (-4, 6), (4, 6), (5, 6),
    (-3, 7), (-2, 7), (2, 7), (3, 7), (-1, 8), (0, 8), (1, 8), (-1, -9), (0, -9),
    (1, -9), (-3, -8), (-2, -8), (2, -8), (3, -8), (-5, -7), (-4, -7), (4, -7), (5, -7),
    (-6, -6), (6, -6), (-7, -5), (7, -5), (-7, -4), (7, -4), (-8, -3), (8, -3), (-8, -2),
    (8, -2), (-9, -1), (9, -1), (-9, 0), (9, 0), (-9, 1), (9, 1), (-8, 2), (8, 2),
    (-8, 3), (8, 3), (-7, 4), (7, 4), (-7, 5), (7, 5), (-6, 6), (6, 6), (-5, 7),
    (-4, 7), (4, 7), (5, 7), (-3, 8), (-2, 8), (2, 8), (3, 8), (-1, 9), (0, 9),
    (1, 9), (-1, -10), (0, -10), (1, -10), (-3, -9), (-2, -9), (2, -9), (3, -9), (-5, -8),
    (-4, -8), (4, -8), (5, -8), (-7, -7), (-6, -7), (6, -7), (7, -7), (-7, -6), (7, -6),
    (-8, -5), (8, -5), (-8, -4), (8, -4), (-9, -3), (9, -3), (-9, -2), (9, -2), (-10, -1),
    (10, -1), (-10, 0), (10, 0), (-10, 1), (10, 1), (-9, 2), (9, 2), (-9, 3), (9, 3),
    (-8, 4), (8, 4), (-8, 5), (8, 5), (-7, 6), (7, 6), (-7, 7), (-6, 7), (6, 7),
    (7, 7), (-5, 8), (-4, 8), (4, 8), (5, 8), (-3, 9), (-2, 9), (2, 9), (3, 9),
    (-1, 10), (0, 10), (1, 10), (0, 11), (0, -11), (-1, 11), (1, 11), (-1, -11), (1, -11),
    (-2, 11), (2, 11), (-2, -11), (2, -11), (-3, 11), (3, 11), (-3, -11), (-3, 11), (-4, 9),
    (4, 9), (-4, -9), (4, -9), (-5, 9), (5, 9), (-5, -9), (5, -9), (-6, 8), (6, 8),
    (-6, -8), (6, -8), (-7, 8), (7, 8), (-7, -8), (7, -8), (-8, 7), (8, 7), (-8, -7),
    (8, -7), (-8, 6), (8, 6), (-8, -6), (8, -6), (-9, 5), (9, 5), (-9, -5), (9, -5),
    (-9, 4), (9, 4), (-9, -4), (9, -4), (-10, 3), (10, 3), (-10, -3), (10, -3), (-10, 2),
    (10, 2), (-10, -2), (10, -2), (-11, 1), (11, 1), (-11, -1), (11, -1), (11, 0), (-11, 0),
];

const MAX_COUNT_INDEX: usize = COUNT_TABLE.len() - 1;

pub fn splash_count_index(cell_spread: f64) -> usize {
    if cell_spread <= 0.0 {
        return 0;
    }
    (cell_spread + 0.99) as usize
}

pub fn splash_cells(cell_spread: f64) -> &'static [(i16, i16)] {
    sweep(splash_count_index(cell_spread))
}

pub fn area_damage_cells(cell_spread: f64, ares: bool) -> impl Iterator<Item = (i16, i16)> {
    let (stock, enumerator): (&'static [(i16, i16)], _) = if ares {
        let band = X87Chop53::ftol_f64_low_masked(cell_spread + 0.99);
        let enumerator = usize::try_from(band)
            .ok()
            .map(crate::sim::cell_rect::cell_spread_offsets);
        (&[], enumerator)
    } else {
        (splash_cells(cell_spread), None)
    };
    stock
        .iter()
        .copied()
        .chain(enumerator.into_iter().flatten())
}

pub fn whole_cells(cell_spread: f64) -> i32 {
    X87Chop53::ftol_f64_low_masked(cell_spread)
}

pub fn sweep(band: usize) -> &'static [(i16, i16)] {
    &OFFSET_TABLE[..COUNT_TABLE[band.min(MAX_COUNT_INDEX)] as usize]
}

pub fn inclusive_sweep(band: usize) -> &'static [(i16, i16)] {
    let last = (COUNT_TABLE[band.min(MAX_COUNT_INDEX)] as usize).min(OFFSET_TABLE.len() - 1);
    &OFFSET_TABLE[..=last]
}

pub fn splash_threshold_leptons(cell_spread: f64) -> i64 {
    i64::from(X87Chop53::ftol_f64_low_masked(cell_spread * 256.0))
}

#[cfg(all(test, tests_sim_combat_a_c))]
mod tests {
    use super::*;

    #[test]
    fn count_table_exact_gamemd() {

        assert_eq!(
            COUNT_TABLE,
            [1, 9, 21, 37, 61, 89, 121, 161, 205, 253, 309, 369]
        );
    }

    #[test]
    fn offset_r1_sweep_exact_order() {

        assert_eq!(
            OFFSET_TABLE[1..9],
            [
                (1, -1),
                (0, -1),
                (-1, -1),
                (-1, 0),
                (1, 0),
                (-1, 1),
                (0, 1),
                (1, 1)
            ]
        );
    }

    #[test]
    fn offset_band_starts_exact() {
        let t = &OFFSET_TABLE;
        assert_eq!(t[96], (-4, -4));
        assert_eq!(t[121], (-1, -7));
        assert_eq!(t[161], (-1, -8));
        assert_eq!(t[205], (-1, -9));
        assert_eq!(t[253], (-1, -10));
        assert_eq!(t[309], (0, 11));
        assert_eq!(t[368], (-11, 0));
    }

    #[test]
    fn r11_duplicate_preserved_verbatim() {
        let t = &OFFSET_TABLE;
        assert_eq!(t[319], (-3, 11));
        assert_eq!(t[322], (-3, 11));
        assert!(
            !t.contains(&(3, -11)),
            "gamemd never writes the (3,-11) mirror"
        );
    }

    #[test]
    fn full_table_symmetric_except_r11_defect() {

        let t = &OFFSET_TABLE;
        let set: std::collections::HashSet<(i16, i16)> = t.iter().copied().collect();
        for (i, &(dx, dy)) in t.iter().enumerate() {
            if i == 319 || i == 322 || (dx == 0 && dy == 0) {
                continue;
            }
            assert!(
                set.contains(&(-dx, -dy)),
                "idx {i} {:?} missing mirror",
                (dx, dy)
            );
        }
    }

    #[test]
    fn splash_band_matches_the_x87_sum_at_every_band_edge() {
        use crate::util::native_x87::{NativeF32Bits, NativeF64Bits, X87Chop53};
        let addend = X87Chop53::load_f64(NativeF64Bits::from_bits(0x3FEF_AE14_7AE1_47AE))
            .expect("the 0.99 constant at 0x007E5160");
        for band in 1..=(1_u32 << 15) {
            let edge = (f64::from(band) - 0.99) as f32;
            for step in -4..=4 {
                let bits = edge.to_bits().wrapping_add_signed(step);
                let cell_spread = f32::from_bits(bits);
                if cell_spread <= 0.0 {
                    continue;
                }
                let spread =
                    X87Chop53::load_f32(NativeF32Bits::from_bits(bits)).expect("finite binary32");
                let native = X87Chop53::ftol_i32_low_masked(X87Chop53::add(spread, addend));
                assert_eq!(
                    splash_count_index(f64::from(cell_spread)),
                    native as usize,
                    "CS={cell_spread:e}"
                );
            }
        }
    }

    #[test]
    fn splash_cells_count_matches_index() {
        assert_eq!(splash_cells(0.0).len(), 1);
        assert_eq!(splash_cells(0.5).len(), 9);
        assert_eq!(splash_cells(2.0).len(), 21);
        assert_eq!(splash_cells(10.0).len(), 309);

        assert_eq!(splash_cells(99.0).len(), 369);
    }

    #[test]
    fn splash_threshold_leptons_boundaries() {
        for (cs, want) in [
            (0.0, 0i64),
            (0.5, 128),
            (1.0, 256),
            (2.0, 512),
            (2.5, 640),
            (10.0, 2560),
            (0.1, 25),
        ] {
            assert_eq!(
                splash_threshold_leptons(f64::from(cs as f32)),
                want,
                "CS={cs}"
            );
        }
    }

    #[test]
    fn whole_cells_truncate_toward_zero() {
        for (cs, want) in [(0.0, 0), (0.9, 0), (1.0, 1), (2.5, 2), (10.0, 10)] {
            assert_eq!(whole_cells(f64::from(cs as f32)), want, "CS={cs}");
        }
    }
}
