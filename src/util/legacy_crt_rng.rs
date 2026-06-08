#[derive(Debug, Clone)]
pub struct LegacyCrtRng {
    state: u32,
}

impl Default for LegacyCrtRng {
    fn default() -> Self {

        Self::with_seed(1)
    }
}

impl LegacyCrtRng {
    pub const fn with_seed(state: u32) -> Self {
        Self { state }
    }

    pub fn reseed(&mut self, seed: u32) {
        self.state = seed;
    }

    pub fn draw15(&mut self) -> u16 {
        self.state = self.state.wrapping_mul(0x343fd).wrapping_add(0x269ec3);
        ((self.state >> 16) & 0x7fff) as u16
    }
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

}
