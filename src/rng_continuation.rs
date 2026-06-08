pub(crate) const MAPGEN_RNG_STATE_WORDS: usize = crate::util::native_random::STATE_WORDS;

#[derive(Debug)]
pub struct MapGenRngContinuation {
    disabled: u8,
    words: [u32; MAPGEN_RNG_STATE_WORDS],
    index_a: usize,
    index_b: usize,
}

impl MapGenRngContinuation {

    pub fn snapshot_for_fresh_load(&self) -> Self {
        Self {
            disabled: self.disabled,
            words: self.words,
            index_a: self.index_a,
            index_b: self.index_b,
        }
    }

    pub(crate) fn from_native_parts(
        disabled: u8,
        words: [u32; MAPGEN_RNG_STATE_WORDS],
        index_a: usize,
        index_b: usize,
    ) -> Self {
        Self {
            disabled,
            words,
            index_a,
            index_b,
        }
    }

    pub(crate) fn into_native_parts(self) -> (u8, [u32; MAPGEN_RNG_STATE_WORDS], usize, usize) {
        (self.disabled, self.words, self.index_a, self.index_b)
    }
}

#[cfg(all(test, tests_scenario))]
mod tests {
    use super::MapGenRngContinuation;
    use crate::map::rmg::RmgRng;
    use crate::sim::rng::SimRng;

    #[test]
    fn post_generation_cursor_transfers_full_state_across_cursor_wraps() {
        for seed in [0, u16::MAX] {
            for prefix_draws in [0, 249, 250, 353] {
                let mut generated = RmgRng::new(seed);
                for _ in 0..prefix_draws {
                    let _ = generated.next_u32();
                }
                let mut expected = generated.clone();
                let continuation: MapGenRngContinuation = generated.into_continuation();
                let mut live = SimRng::from_mapgen_continuation(continuation);

                for draw in 0..500 {
                    assert_eq!(
                        live.next_u32(),
                        expected.next_u32(),
                        "seed {seed}, prefix {prefix_draws}, continuation draw {draw}"
                    );
                }
            }
        }
    }
}
