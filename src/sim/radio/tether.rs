use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tether {
    partner: Option<u64>,
}

impl Tether {

    pub const fn partner(self) -> Option<u64> {
        self.partner
    }

    pub(crate) fn attach(&mut self, partner: u64) {
        self.partner = Some(partner);
    }

    pub(crate) fn release(&mut self) {
        self.partner = None;
    }

    pub(crate) fn forget(&mut self, expired: u64) {
        if self.partner == Some(expired) {
            self.partner = None;
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, partner: Option<u64>) {
        self.partner = partner;
    }
}
