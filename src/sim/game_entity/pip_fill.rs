use super::GameEntity;
use crate::rules::object_type::{ObjectType, PipScale};
use crate::rules::ruleset::RuleSet;
use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF64Bits};

pub fn rounded_pip_quantity(amount: i32, denominator: i32, maximum: i32) -> i32 {
    X87::ftol_i32_low_masked(X87::add(
        X87::mul(
            X87::div(X87::load_i32(amount), X87::load_i32(denominator)),
            X87::load_i32(maximum),
        ),
        X87::load_f64(NativeF64Bits::from_bits(0x3fe0_0000_0000_0000)),
    ))
}

impl GameEntity {

    pub fn storage_bales(&self) -> &[crate::sim::miner::CargoBale] {
        self.miner()
            .map_or_else(|| self.seldom.slave.cargo(), |miner| miner.cargo())
    }

    pub fn techno_pip_fill_level(
        &self,
        object: &ObjectType,
        rules: &RuleSet,
        controlled_count: Option<i32>,
    ) -> i32 {
        let maximum = object.pip_max(rules);
        let (amount, denominator) = match object.pip_scale {
            PipScale::Ammo => (self.ammo().map_or(0, |ammo| ammo.current()), maximum),
            PipScale::Passengers => (
                self.passenger_role()
                    .cargo()
                    .map_or(0, |cargo| cargo.count() as i32),
                maximum,
            ),
            PipScale::MindControl => {
                let Some(manager) = self.capture_manager() else {
                    return 0;
                };
                (controlled_count.unwrap_or_else(|| manager.count()), maximum)
            }
            PipScale::Tiberium => {

                (self.storage_bales().len() as i32, object.storage)
            }
            PipScale::None | PipScale::Power => return 0,
        };
        let quantity = rounded_pip_quantity(amount, denominator, maximum);

        if quantity == 0 && amount > 0 {
            1
        } else {
            quantity
        }
    }
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "pip_fill_tests.rs"]
mod tests;

impl crate::sim::world::ObjectSubstrate {

    pub(crate) fn add_storage_bales(
        &mut self,
        id: u64,
        bale: crate::sim::miner::CargoBale,
        amount: u16,
    ) {
        if self.has_miner(id) {
            self.update_miner(id, |miner| miner.add_bales(bale, amount));
        } else if let Some(entity) = self.entities.get_mut(id) {
            entity.seldom.slave.add_bales(bale, amount);
        }
    }
}
