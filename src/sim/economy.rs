use crate::sim::ares_tiberium_storage::AresTiberiumStorage;
use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF32Bits};

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Economy {

    credits: i32,

    #[serde(default)]
    scenario_credits: i32,

    spent_credits: i32,

    score: i32,

    #[serde(default)]
    storage: AresTiberiumStorage,
}

impl Economy {

    pub(crate) const fn new(credits: i32) -> Self {
        Self {
            credits,
            scenario_credits: 0,
            spent_credits: 0,
            score: 0,
            storage: AresTiberiumStorage::new(),
        }
    }

    pub(crate) fn ares_storage(&self) -> &AresTiberiumStorage {
        &self.storage
    }

    pub(crate) fn ares_storage_mut(&mut self) -> &mut AresTiberiumStorage {
        &mut self.storage
    }

    pub const fn credits(&self) -> i32 {
        self.credits
    }

    pub const fn spent_credits(&self) -> i32 {
        self.spent_credits
    }

    pub const fn score(&self) -> i32 {
        self.score
    }

    pub(crate) fn initialize_scenario_credits(
        &mut self,
        raw_credits: i32,
        campaign_player_difficulty: Option<crate::sim::house_state::HouseDifficulty>,
        money_delta_easy: i32,
        money_delta_hard: i32,
    ) {
        self.scenario_credits = raw_credits.wrapping_mul(100);
        self.credits = self.scenario_credits;
        if let Some(difficulty) = campaign_player_difficulty {
            self.credits = match difficulty as i32 {
                0 => self.credits.wrapping_add(money_delta_easy),
                2 => self.credits.wrapping_add(money_delta_hard),
                _ => self.credits,
            }
            .max(0);
        }
    }

    pub const fn scenario_credits(&self) -> i32 {
        self.scenario_credits
    }

    pub fn available_money(&self) -> i32 {
        self.storage.available_money(self.credits)
    }

    pub fn add_credits(&mut self, amount: i32) {
        self.credits = self.credits.wrapping_add(amount);
    }

    pub(crate) fn add_campaign_carry_over(&mut self, amount: i32) {
        self.add_credits(amount);
        self.scenario_credits = self.scenario_credits.wrapping_add(amount);
    }

    pub(crate) fn spend_money(&mut self, amount: i32) {
        let taken = if amount <= self.credits {
            self.credits = self.credits.wrapping_sub(amount);
            amount
        } else {
            let taken = std::mem::take(&mut self.credits);

            let (drained, change) = self.storage.drain_for_spend(amount.wrapping_sub(taken));
            self.credits = change;
            taken.wrapping_add(drained)
        };
        self.spent_credits = self.spent_credits.wrapping_add(taken);
    }

    pub(crate) fn add_score(&mut self, points: i32) {
        self.score = self.score.wrapping_add(points);
    }

    pub(crate) fn add_tiberium_credits(
        &mut self,
        value: i32,
        amount: NativeF32Bits,
        income: NativeF32Bits,
    ) {
        let amount = X87::load_f32(amount);
        self.score = X87::ftol_i32_low_masked(X87::add(
            X87::mul(amount, X87::load_i32(5)),
            X87::load_i32(self.score),
        ));
        self.credits = X87::ftol_i32_low_masked(X87::add(
            X87::mul(
                X87::mul(X87::load_i32(value), X87::load_f32(income)),
                amount,
            ),
            X87::load_i32(self.credits),
        ));
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_credits_for_test(&mut self, credits: i32) {
        self.credits = credits;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_spent_for_test(&mut self, spent: i32) {
        self.spent_credits = spent;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_score_for_test(&mut self, score: i32) {
        self.score = score;
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    use serde_json::Value;

    fn int(value: &Value) -> i32 {
        i32::try_from(value.as_i64().unwrap()).unwrap()
    }

    fn supplied_float(value: f64) -> NativeF32Bits {
        NativeF32Bits::from_bits((value as f32).to_bits())
    }

}
