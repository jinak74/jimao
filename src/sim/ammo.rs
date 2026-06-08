#[derive(Debug, Clone, Hash, serde::Serialize, serde::Deserialize)]
pub struct TechnoAmmo {

    current: i32,

    max: i32,

    pending_release: bool,

    dock: Option<u64>,
}

impl TechnoAmmo {

    pub(crate) fn from_type(obj: &crate::rules::object_type::ObjectType) -> Self {
        let mut ammo = Self::new(obj.ammo);
        if obj.initial_ammo != -1 {
            ammo.current = obj.initial_ammo;
        }
        ammo
    }

    pub fn new(max_ammo: i32) -> Self {
        Self {
            current: max_ammo,
            max: max_ammo,
            pending_release: false,
            dock: None,
        }
    }

    pub const fn current(&self) -> i32 {
        self.current
    }

    pub const fn max(&self) -> i32 {
        self.max
    }

    pub(crate) const fn is_empty(&self) -> bool {
        self.current == 0
    }

    pub(crate) fn change_type_capacity(&mut self, maximum: i32) {
        self.current = self.current.min(maximum);
        self.max = maximum;
    }

    pub(crate) fn add(&mut self, delta: i32) -> i32 {
        self.current = self.current.wrapping_add(delta);
        self.current
    }

    pub(crate) fn decrease_by(&mut self, amount: i32) {
        if self.current > 0 && amount > 0 {
            self.current -= amount.min(self.current);
        }
    }

    pub(crate) fn reduce_readiness(
        &mut self,
        damage: i32,
        strength: i32,
        max: i32,
        multiplier: f32,
    ) {
        use crate::util::native_x87::{MaskedX87Chop53 as X, NativeF32Bits};
        let fraction = X::div(X::load_i32(damage), X::load_i32(strength));
        let reduction = X::mul(
            X::load_i32(max),
            X::mul(
                X::load_f32(NativeF32Bits::from_bits(multiplier.to_bits())),
                fraction,
            ),
        );
        self.current = X::ftol_i32_low_masked(X::sub(X::load_i32(self.current), reduction)).max(0);
    }

    pub(crate) fn set_clamped(&mut self, count: i64, maximum: i32) -> bool {
        if maximum <= 0 {
            return false;
        }
        self.current = count.clamp(0, i64::from(maximum)) as i32;
        true
    }

    pub(crate) fn reload_round(&mut self) {
        self.current = self.current.wrapping_add(1);
    }

    pub(crate) fn reload_rounds(&mut self, amount: i32, type_ammo: i32) {
        let ammo = self.current.wrapping_add(amount);
        self.current = if ammo < 0 { 0 } else { ammo.min(type_ammo) };
    }

    pub(crate) fn refill(&mut self) {
        self.current = self.max;
    }

    pub(crate) fn refill_empty_from_type(&mut self, type_ammo: i32) {
        if self.is_empty() {
            self.current = type_ammo;
        }
    }

    pub(crate) fn load_single_round(&mut self) {
        self.current = 1;
    }

    pub(crate) fn empty(&mut self) {
        self.current = 0;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_current_for_test(&mut self, current: i32) {
        self.current = current;
    }

    pub(crate) const fn dock(&self) -> Option<u64> {
        self.dock
    }

    pub(crate) fn set_dock(&mut self, dock: Option<u64>, _: crate::sim::game_entity::NameNote) {
        self.dock = dock;
    }

    pub(crate) fn begin_release(&mut self) {
        self.pending_release = true;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn release_pending(&self) -> bool {
        self.pending_release
    }

    pub(crate) fn consume_release(&mut self, positive_only: bool) {
        if std::mem::take(&mut self.pending_release) && (!positive_only || self.current > 0) {
            self.current = self.current.wrapping_sub(1);
        }
    }
}

#[cfg(all(test, tests_sim_a_b))]
mod tests {
    use super::*;

}
