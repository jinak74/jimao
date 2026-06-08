use super::super::ordinary::test_host::Host;
use super::*;
use serde_json::{Value, json};

impl OrdinaryRepairHost for Host {
    fn variant(&mut self) -> u8 {
        self.trace
            .push(json!({"kind":"random","minimum":0,"maximum":3,"result":self.variant}));
        self.variant
    }
}
