use super::{GameEntity, damage::DamageState};
use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF64Bits};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Health {
    current: i32,
}

impl Health {

    pub const fn new(current: i32) -> Self {
        Self { current }
    }

    pub const fn current(self) -> i32 {
        self.current
    }

    pub(crate) fn set(&mut self, value: i32) {
        self.current = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, value: i32) {
        self.current = value;
    }

    pub(crate) fn heal(&mut self, amount: i32) {
        self.current = self.current.wrapping_add(amount);
    }

    pub fn ratio(self, strength: i32) -> crate::util::native_x87::MaskedX87Value {
        X87::div(X87::load_i32(self.current), X87::load_i32(strength))
    }

    pub(crate) fn set_fraction(&mut self, fraction: NativeF64Bits, strength: i32) {
        let fraction = X87::load_f64(fraction);
        self.current = if X87::compare(fraction, X87::load_i32(0)) == MaskedX87Ordering::Greater {
            let product = X87::ftol_i32_low_masked(X87::mul(fraction, X87::load_i32(strength)));
            if product == 0 { 1 } else { product }
        } else {
            0
        };
    }

    pub fn is_full(self, strength: i32) -> bool {
        match strength.cmp(&0) {
            std::cmp::Ordering::Greater => self.current >= strength,
            std::cmp::Ordering::Less => self.current <= strength,
            std::cmp::Ordering::Equal => self.current > 0,
        }
    }

    pub fn compare_ratio(self, strength: i32, threshold: f64) -> MaskedX87Ordering {
        X87::compare(
            self.ratio(strength),
            X87::load_f64(NativeF64Bits::from_bits(threshold.to_bits())),
        )
    }
}

pub fn health_category(current: i32, strength: i32, red: f64, yellow: f64) -> u8 {
    use crate::util::native_x87::MaskedX87Ordering::Greater;
    let health = crate::sim::combat::Health::new(current);

    let above_red = health.compare_ratio(strength, red) == Greater;
    if current > 0 && !above_red {
        0
    } else if above_red && health.compare_ratio(strength, yellow) != Greater {
        1
    } else {
        2
    }
}

pub(crate) fn ares_can_cull(
    warhead: &crate::rules::warhead_type::WarheadType,
    attacker_veterancy: crate::util::native_x87::NativeF32Bits,
    victim: Health,
    victim_strength: i32,
    condition_red: f64,
    condition_yellow: f64,
    scenario_rng: &mut crate::sim::rng::SimRng,
) -> bool {
    let Some(combat) = warhead.ares_combat().filter(|_| warhead.culling) else {
        return false;
    };
    let veterancy = f32::from_bits(attacker_veterancy.bits());
    let rank = if !(veterancy < 2.0) {
        2
    } else if veterancy < 1.0 {
        0
    } else {
        1
    };
    let (below_health, chance) = combat.culling(rank);
    if below_health > 0 {
        let percent = X87::ftol_i32_low_masked(X87::mul(
            victim.ratio(victim_strength),
            X87::load_f64(NativeF64Bits::from_bits(100.0_f64.to_bits())),
        ));
        if percent > below_health {
            return false;
        }
    } else {
        let status = health_category(
            victim.current(),
            victim_strength,
            condition_red,
            condition_yellow,
        );
        if u32::from(status) > below_health.wrapping_neg() as u32 {
            return false;
        }
    }
    chance < 0 || scenario_rng.next_range_i32_inclusive(0, 99) < chance
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HealthCallback {
    Changed,
    Tag { kind: i32, with_source: bool },
    Kill,
    Destroy,
}

pub(super) trait ObjectHealthHost {

    fn npatch_fixes(&self) -> bool {
        false
    }
    fn object(&self) -> Option<&GameEntity>;
    fn object_mut(&mut self) -> Option<&mut GameEntity>;
    fn current_strength(&self) -> Option<i32>;
    fn write_damage(&mut self, _damage: i32) {}

    fn culls(&mut self) -> bool {
        false
    }

    fn invoke(&mut self, callback: HealthCallback);
}

pub(super) fn commit(
    host: &mut impl ObjectHealthHost,
    packet: &mut i32,
    strength: i32,
    admitted: bool,
    building_no_c4: bool,
    condition_red: f64,
    source_present: bool,
    ares: bool,
) -> DamageState {
    let Some(previous) = host.object().map(|target| target.health.current) else {
        return DamageState::Unaffected;
    };
    if previous <= 0 || !admitted {
        return DamageState::Unaffected;
    }
    if building_no_c4 {
        *packet = (*packet).max(1);
        host.write_damage(*packet);
    }

    if *packet > 0 && host.culls() {
        *packet = previous;
        host.write_damage(*packet);
    }

    if *packet == 0 {
        return DamageState::Unaffected;
    }
    if *packet < 0 {

        let changed = {
            let target = host.object_mut().expect("represented receive target");
            target.health.current = previous.wrapping_sub(*packet);
            if target.health.current > strength {
                target.health.current = strength;
            }
            target.health.current != previous
        };
        if changed {
            host.invoke(HealthCallback::Changed);
        }
        return DamageState::Unaffected;
    }
    *packet = (*packet).min(previous);
    host.write_damage(*packet);
    let post = previous.wrapping_sub(*packet);
    let mut result = DamageState::Damaged;
    let yellow = strength >> 1;

    let yellow_crossed = if host.npatch_fixes() {
        yellow < previous && post <= yellow
    } else {
        yellow <= previous && post < yellow
    };
    if yellow_crossed {
        result = DamageState::Yellow;
    }
    let red = X87::mul(
        X87::load_i32(strength),
        X87::load_f64(NativeF64Bits::from_bits(condition_red.to_bits())),
    );
    if X87::compare(red, X87::load_i32(previous)) == MaskedX87Ordering::Less
        && X87::compare(X87::load_i32(post), red) == MaskedX87Ordering::Less
    {
        result = DamageState::Red;
    }
    host.object_mut()
        .expect("represented receive target")
        .health
        .current = post;

    if result == DamageState::Yellow {
        if source_present {
            host.invoke(HealthCallback::Tag {
                kind: 39,
                with_source: false,
            });
        }
        if !host
            .object()
            .is_some_and(|target| target.lifecycle.object_alive())
        {
            return DamageState::AlreadyDead;
        }
        host.invoke(HealthCallback::Tag {
            kind: 42,
            with_source: false,
        });
    }
    if !host
        .object()
        .is_some_and(|target| target.lifecycle.object_alive())
    {
        return DamageState::AlreadyDead;
    }
    if result == DamageState::Red {
        if source_present {
            host.invoke(HealthCallback::Tag {
                kind: 40,
                with_source: false,
            });
        }
        if !host
            .object()
            .is_some_and(|target| target.lifecycle.object_alive())
        {
            return DamageState::AlreadyDead;
        }
        host.invoke(HealthCallback::Tag {
            kind: 43,
            with_source: false,
        });
    }
    if !host
        .object()
        .is_some_and(|target| target.lifecycle.object_alive())
    {
        return DamageState::AlreadyDead;
    }

    if host
        .object()
        .is_some_and(|target| target.health.current != previous)
        && host.current_strength() == Some(previous)
    {
        if source_present {
            host.invoke(HealthCallback::Tag {
                kind: 38,
                with_source: false,
            });
        }
        if !host
            .object()
            .is_some_and(|target| target.lifecycle.object_alive())
        {
            return DamageState::AlreadyDead;
        }
        host.invoke(HealthCallback::Tag {
            kind: 41,
            with_source: false,
        });
        if !host
            .object()
            .is_some_and(|target| target.lifecycle.object_alive())
        {
            return DamageState::AlreadyDead;
        }
        if source_present {
            host.invoke(HealthCallback::Tag {
                kind: 41,
                with_source: true,
            });
        }
    }
    if !host
        .object()
        .is_some_and(|target| target.lifecycle.object_alive())
    {
        return DamageState::AlreadyDead;
    }

    if post > 0
        && host
            .object()
            .is_none_or(|target| target.health.current <= 0)
    {
        return DamageState::AlreadyDead;
    }
    if host
        .object()
        .is_some_and(|target| target.health.current == 0)
    {
        host.invoke(HealthCallback::Kill);
        result = DamageState::Dead;

        host.invoke(HealthCallback::Destroy);
    }
    if !host
        .object()
        .is_some_and(|target| target.lifecycle.object_alive())
    {
        return result;
    }
    fn alive(host: &impl ObjectHealthHost) -> bool {
        host.object()
            .is_some_and(|target| target.lifecycle.object_alive())
    }

    let source_gate = ares || source_present;
    if result != DamageState::Dead && source_gate {
        host.invoke(HealthCallback::Tag {
            kind: 6,
            with_source: true,
        });
        if !alive(host) {
            return result;
        }
        host.invoke(HealthCallback::Tag {
            kind: 44,
            with_source: true,
        });
    }
    if ares {
        for kind in [84, 83] {
            if !alive(host) {
                break;
            }
            host.invoke(HealthCallback::Tag {
                kind,
                with_source: true,
            });
        }
    }
    result
}

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "object_health_tests.rs"]
mod tests;
