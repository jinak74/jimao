#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct EstimatedHealth(i32);

impl EstimatedHealth {
    pub(crate) const fn from_raw(value: i32) -> Self {
        Self(value)
    }

    pub const fn get(self) -> i32 {
        self.0
    }

    pub fn reset(&mut self, actual_health: i32) {
        self.0 = actual_health;
    }

    pub(crate) fn add_repair(&mut self, amount: i32) {
        self.0 = self.0.wrapping_add(amount);
    }

    pub(crate) fn debit(&mut self, estimate: i32) {
        self.0 = self.0.wrapping_sub(estimate);
    }

    pub(crate) fn recovers(&self, actual_health: i32, binary_frame: u32) -> bool {
        self.0 > actual_health || (binary_frame & 4 != 0 && self.0 < actual_health)
    }

    pub(crate) fn recover(&mut self, actual_health: i32, binary_frame: u32) {
        if !self.recovers(actual_health, binary_frame) {
            return;
        }
        self.0 = self.0.min(actual_health);
        if binary_frame & 4 != 0 && self.0 < actual_health {
            if self.0.wrapping_add(30) < 0 {
                self.0 = -30;
            }
            self.0 = self.0.wrapping_add(1);
        }
    }
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "estimated_health_tests.rs"]
mod tests;
