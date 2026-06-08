pub mod impulse;
pub(crate) mod ion_blast;
pub mod rocking_system;
pub mod self_destruct;

#[cfg(all(test, tests_sim_p_s))]
#[path = "rocking_tests.rs"]
mod rocking_tests;

pub use impulse::{RockerImpulse, apply_rocker_impulse};
pub(crate) use rocking_system::{update, updates};

use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits, X87Chop53 as X, X87Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RockingState {
    angle_sideways: NativeF32Bits,
    angle_forwards: NativeF32Bits,
    vel_sideways: NativeF32Bits,
    vel_forwards: NativeF32Bits,
}

impl Default for RockingState {
    fn default() -> Self {
        Self {
            angle_sideways: NativeF32Bits::POSITIVE_ZERO,
            angle_forwards: NativeF32Bits::POSITIVE_ZERO,
            vel_sideways: NativeF32Bits::POSITIVE_ZERO,
            vel_forwards: NativeF32Bits::POSITIVE_ZERO,
        }
    }
}

impl crate::sim::game_entity::GameEntity {

    pub(crate) fn rocking_mut(&mut self) -> &mut RockingState {
        self.rocking.get_or_insert_with(RockingState::default)
    }
}

impl RockingState {

    pub(crate) fn at_rest(&self) -> bool {
        [
            (self.angle_sideways, self.vel_sideways),
            (self.angle_forwards, self.vel_forwards),
        ]
        .into_iter()
        .all(|(angle, rate)| {
            angle == NativeF32Bits::POSITIVE_ZERO
                && X::compare(load(rate), X::load_i32(0))
                    == crate::util::native_x87::X87Ordering::Equal
        })
    }

    pub fn angle_sideways(&self) -> SimFixed {
        fixed(self.angle_sideways)
    }
    pub fn angle_forwards(&self) -> SimFixed {
        fixed(self.angle_forwards)
    }
    #[cfg(test)]
    pub fn vel_sideways(&self) -> SimFixed {
        fixed(self.vel_sideways)
    }
    #[cfg(test)]
    pub fn vel_forwards(&self) -> SimFixed {
        fixed(self.vel_forwards)
    }

    pub fn angles_native(&self) -> [f32; 2] {
        [self.angle_sideways, self.angle_forwards].map(|word| f32::from_bits(word.bits()))
    }

    pub fn native_bits(&self) -> [u32; 4] {
        [
            self.angle_sideways,
            self.angle_forwards,
            self.vel_sideways,
            self.vel_forwards,
        ]
        .map(NativeF32Bits::bits)
    }

    pub(crate) fn spin_for_crash(
        rocking: &mut Option<Self>,
        sideways: SimFixed,
        forwards: SimFixed,
    ) {
        let state = rocking.get_or_insert_with(Self::default);
        state.vel_sideways = fixed_word(sideways);
        state.vel_forwards = fixed_word(forwards);
    }

    pub fn set_angle_sideways(&mut self, angle: SimFixed) {
        self.angle_sideways = fixed_word(angle);
    }

    pub(crate) fn set_vel_sideways_native(&mut self, velocity: NativeF32Bits) {
        self.vel_sideways = velocity;
    }

    pub(crate) fn set_vel_forwards_native(&mut self, velocity: NativeF32Bits) {
        self.vel_forwards = velocity;
    }

    pub(crate) fn recoil_after_overlay_crush(&mut self) {
        self.vel_forwards = store(X::add(
            load(self.vel_forwards),
            load(NativeF32Bits::from_bits(0x3ca3_d70a)),
        ));
    }

    pub(crate) fn tilt_after_unit_crush(&mut self) {
        let forwards = f32::from_bits(self.vel_forwards.bits());
        if forwards == 0.0 || forwards.is_nan() {
            self.vel_forwards = NativeF32Bits::from_bits(0xbd4c_cccd);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_angle_forwards_for_test(&mut self, angle: SimFixed) {
        self.angle_forwards = fixed_word(angle);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_angles_native_for_test(&mut self, [sideways, forwards]: [f32; 2]) {
        self.angle_sideways = NativeF32Bits::from_bits(sideways.to_bits());
        self.angle_forwards = NativeF32Bits::from_bits(forwards.to_bits());
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_vel_sideways_for_test(&mut self, value: SimFixed) {
        self.vel_sideways = fixed_word(value);
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn is_neutral(&self) -> bool {
        self.angles_native()
            .iter()
            .all(|angle| angle.abs() <= 0.00002)
    }
}

fn fixed(word: NativeF32Bits) -> SimFixed {
    SimFixed::saturating_from_num(f32::from_bits(word.bits()))
}
fn fixed_word(value: SimFixed) -> NativeF32Bits {
    NativeF32Bits::from_bits(value.to_num::<f32>().to_bits())
}
pub(super) fn load(word: NativeF32Bits) -> X87Value {
    X::load_f32(word).expect("finite rocking state")
}
pub(super) fn double(bits: u64) -> X87Value {
    X::load_f64(NativeF64Bits::from_bits(bits)).unwrap()
}
pub(super) fn store(value: X87Value) -> NativeF32Bits {
    X::store_f32_masked_chop(value)
}
pub(super) fn absolute(value: X87Value) -> X87Value {
    if X::compare(value, X::load_i32(0)) == crate::util::native_x87::X87Ordering::Less {
        X::neg(value)
    } else {
        value
    }
}
