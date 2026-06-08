use super::x87::TruncF64;
use crate::rng_continuation::{MAPGEN_RNG_STATE_WORDS, MapGenRngContinuation};
use crate::util::native_random::{self, LAG};
use crate::util::native_x87::X87Chop53;

const STATE_LEN: usize = MAPGEN_RNG_STATE_WORDS;

pub const RANGE_K_BITS: u64 = 0x3DF0_0000_0010_0000;

#[derive(Debug, Clone)]
pub struct RmgRng {
    state: [u32; STATE_LEN],
    idx_a: usize,
    idx_b: usize,
}

impl RmgRng {

    pub fn new(seed: u16) -> Self {
        Self {
            state: native_random::seeded_words(u32::from(seed)),
            idx_a: 0,
            idx_b: LAG,
        }
    }

    pub fn into_continuation(self) -> MapGenRngContinuation {
        MapGenRngContinuation::from_native_parts(0, self.state, self.idx_a, self.idx_b)
    }

    pub fn next_u32(&mut self) -> u32 {
        native_random::draw(&mut self.state, &mut self.idx_a, &mut self.idx_b)
    }

    pub fn next_unit(&mut self) -> f64 {
        let draw = TruncF64::from_f64(f64::from(self.next_u32()));
        draw.mul(TruncF64::from_f64(f64::from_bits(RANGE_K_BITS)))
            .to_f64()
    }

    pub fn uniform(&mut self, min: i32, max: i32) -> i32 {
        debug_assert!(min <= max, "uniform range must be non-empty");
        let span = TruncF64::from_f64(f64::from(max - min + 1));
        let scale = TruncF64::from_f64(f64::from_bits(RANGE_K_BITS));
        let floor = TruncF64::from_f64(f64::from(min));
        loop {
            let draw = TruncF64::from_f64(f64::from(self.next_u32()));
            let scaled = draw.mul(span).mul(scale).add(floor);
            let value = X87Chop53::ftol_f64_low_masked(scaled.to_f64());
            if value <= max {
                return value;
            }
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn from_native_control(continuation: MapGenRngContinuation) -> Self {
        let (disabled, state, idx_a, idx_b) = continuation.into_native_parts();
        assert_eq!(
            disabled, 0,
            "generation controls require an unlocked MapGen stream"
        );
        assert!(idx_a < STATE_LEN && idx_b < STATE_LEN);
        Self {
            state,
            idx_a,
            idx_b,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    fn cursors(&self) -> (usize, usize) {
        (self.idx_a, self.idx_b)
    }

    #[cfg(any(test, feature = "test-support"))]
    fn state_word(&self, index: usize) -> u32 {
        self.state[index]
    }
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    fn hex_bytes(text: &str) -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn range_constant_is_not_two_pow_minus_32() {
        assert_eq!(RANGE_K_BITS, 0x3DF0_0000_0010_0000);
        assert_ne!(
            RANGE_K_BITS,
            (1.0f64 / 4294967296.0).to_bits(),
            "the original constant carries an extra mantissa bit"
        );
    }

    #[test]
    fn uniform_reaches_both_endpoints() {
        let mut rng = RmgRng::new(4321);
        let mut low = false;
        let mut high = false;
        for _ in 0..4000 {
            match rng.uniform(0, 3) {
                0 => low = true,
                3 => high = true,
                _ => {}
            }
        }
        assert!(low && high, "inclusive range must reach 0 and 3");
    }

    #[test]
    fn cursors_wrap_without_desync() {

        let mut rng = RmgRng::new(99);
        for _ in 0..1000 {
            rng.next_u32();
        }
        let (a, b) = rng.cursors();
        assert!(a < STATE_LEN && b < STATE_LEN, "cursors left the buffer");
        assert_eq!(
            (b + STATE_LEN - a) % STATE_LEN,
            LAG,
            "cursors must stay exactly LAG apart"
        );
    }
}
