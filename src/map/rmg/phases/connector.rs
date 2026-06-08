use crate::map::rmg::rng::RmgRng;
use crate::map::rmg::scratch::RmgScratch;
use crate::map::rmg::x87::{self, TruncF64};
use crate::util::native_x87::X87Chop53;

const RING_SPAN: i32 = 3;

const WINDOW: i32 = 5;

const WINDOW_ORIGIN: i32 = 2;

const THRESHOLD_AT_STRICT: f64 = 15.0;
const THRESHOLD_AT_LENIENT: f64 = 5.0;

pub(crate) const FALLBACK_LENIENCY: f32 = 0.5;

const LENIENCY_STEP: f32 = 0.01;

pub(crate) fn leniency(attempt: i32) -> f32 {
    x87::store_f32(
        TruncF64::from_f64(f64::from(attempt)).mul(TruncF64::from_f64(f64::from(LENIENCY_STEP))),
    )
}

const JITTER_SCALE_BITS: u64 = 0x3E00_0000_0010_0000;

const RING_SLOT_BITS: [u8; 9] = [0x40, 0x80, 0x01, 0x20, 0x00, 0x02, 0x10, 0x08, 0x04];

pub(crate) const NE: u8 = 0x01;
pub(crate) const E: u8 = 0x02;
pub(crate) const SE: u8 = 0x04;
pub(crate) const S: u8 = 0x08;
pub(crate) const SW: u8 = 0x10;
pub(crate) const W: u8 = 0x20;
pub(crate) const NW: u8 = 0x40;
pub(crate) const N: u8 = 0x80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RampShape {

    ClearWest,

    ClearEast,

    ClearNorth,

    ClearSouth,
}

pub(crate) fn region_meets_quota_in_rect(
    scratch: &RmgScratch,
    rect: (i32, i32, i32, i32),
    region: i32,
    threshold: i32,
) -> bool {
    let (rx, ry, w, h) = rect;
    let mut count = 0;
    for row in 0..h {
        for col in 0..w {
            let (x, y) = (rx + col, ry + row);
            if !scratch.in_diamond(x, y) {
                continue;
            }
            if scratch.get(x, y).region != region {
                continue;
            }
            count += 1;
            if count >= threshold {
                return true;
            }
        }
    }
    false
}

fn window_threshold(leniency: f32) -> i32 {
    let span = TruncF64::from_f64(THRESHOLD_AT_STRICT - THRESHOLD_AT_LENIENT);
    let remaining = TruncF64::from_f64(1.0).sub(TruncF64::from_f64(f64::from(leniency)));
    X87Chop53::ftol_f64_low_masked(
        span.mul(remaining)
            .add(TruncF64::from_f64(THRESHOLD_AT_LENIENT))
            .to_f64(),
    )
}

pub(crate) fn ring_orientation_mask(
    scratch: &RmgScratch,
    cell: (i32, i32),
    region: i32,
    leniency: f32,
) -> Option<u8> {
    let threshold = window_threshold(leniency);
    let origin = (cell.0 - WINDOW_ORIGIN, cell.1 - WINDOW_ORIGIN);
    if !region_meets_quota_in_rect(
        scratch,
        (origin.0, origin.1, WINDOW, WINDOW),
        region,
        threshold,
    ) {
        return None;
    }

    let mut mask = 0u8;
    for row in 0..RING_SPAN {
        for col in 0..RING_SPAN {
            if row == 1 && col == 1 {
                continue;
            }
            let rect = (
                origin.0 + WINDOW * (col - 1),
                origin.1 + WINDOW * (row - 1),
                WINDOW,
                WINDOW,
            );
            if region_meets_quota_in_rect(scratch, rect, region, threshold) {
                mask |= RING_SLOT_BITS[(col + RING_SPAN * row) as usize];
            }
        }
    }
    Some(mask)
}

pub(crate) fn jitter(rng: &mut RmgRng) -> i32 {
    let scale = TruncF64::from_f64(f64::from_bits(JITTER_SCALE_BITS));
    loop {
        let value = X87Chop53::ftol_f64_low_masked(
            TruncF64::from_f64(f64::from(rng.next_u32()))
                .mul(scale)
                .to_f64(),
        );
        if value <= 1 {
            return value;
        }
    }
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    fn scratch() -> RmgScratch {
        let (dmin, dmax) = (34, 34 + 2 * 42);
        RmgScratch::new((34 + 42 + 1) as usize, dmin, dmax)
    }

    fn paint(scratch: &mut RmgScratch, rect: (i32, i32, i32, i32), region: i32) {
        let (rx, ry, w, h) = rect;
        for row in 0..h {
            for col in 0..w {
                let (x, y) = (rx + col, ry + row);
                if scratch.in_diamond(x, y) {
                    scratch.get_mut(x, y).region = region;
                }
            }
        }
    }

    #[test]
    fn the_threshold_falls_from_fifteen_to_five() {

        assert_eq!(window_threshold(0.0), 15, "first attempt is strictest");
        assert_eq!(window_threshold(leniency(99)), 5, "last attempt");
        assert_eq!(window_threshold(leniency(50)), 10, "halfway");
    }

    #[test]
    fn the_leniency_subtraction_happens_in_double_precision() {

        assert_eq!(window_threshold(leniency(10)), 14);
    }

    #[test]
    fn a_window_over_the_diamond_edge_still_counts_its_inside() {

        let mut s = scratch();
        let rect = (16, 16, WINDOW, WINDOW);
        paint(&mut s, rect, 7);
        assert!(!s.in_diamond(16, 16), "the rect really does hang off");
        assert!(region_meets_quota_in_rect(&s, rect, 7, 15));
        assert!(
            !region_meets_quota_in_rect(&s, rect, 7, 20),
            "only 19 inside"
        );
    }

    #[test]
    fn the_ring_mask_puts_north_in_the_high_bit() {

        let mut s = scratch();
        let cell = (40, 50);

        paint(&mut s, (38, 48, 5, 5), 7);
        paint(&mut s, (38, 43, 5, 5), 7);
        assert_eq!(
            ring_orientation_mask(&s, cell, 7, 0.0),
            Some(0x80),
            "north only"
        );
    }

    #[test]
    fn a_lower_bar_can_turn_a_reject_into_a_mask() {

        let mut s = scratch();
        paint(&mut s, (38, 48, 3, 3), 7);
        assert_eq!(ring_orientation_mask(&s, (40, 50), 7, 0.0), None);
        assert_eq!(
            ring_orientation_mask(&s, (40, 50), 7, leniency(99)),
            Some(0)
        );
    }
}
