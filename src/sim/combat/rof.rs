use crate::rules::weapon_type::WeaponType;
use crate::sim::rng::SimRng;
use crate::util::native_x87::{
    MaskedX87Chop53 as X, MaskedX87Ordering, NativeF32Bits, NativeF64Bits,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RearmTimer {
    timer: crate::sim::timer::CdTimer,
}

impl RearmTimer {

    pub(crate) const fn new(frame: i32) -> Self {
        Self {
            timer: crate::sim::timer::CdTimer::started(frame, 0),
        }
    }

    pub const fn timer(self) -> crate::sim::timer::CdTimer {
        self.timer
    }

    pub const fn start_frame(self) -> i32 {
        self.timer.start_frame()
    }

    pub const fn duration(self) -> i32 {
        self.timer.duration()
    }

    pub fn remaining(self, current_frame: i32) -> i32 {
        self.timer.remaining(current_frame)
    }

    pub(crate) fn start(&mut self, current_frame: i32, duration: i32) {
        self.timer.start(current_frame, duration);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, timer: crate::sim::timer::CdTimer) {
        self.timer = timer;
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct LiveParticles {

    pub spark: bool,

    pub fire: bool,

    pub railgun: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct RofQuery<'a> {

    pub npatch: bool,

    pub building_ammo: Option<i32>,

    pub weapon: Option<&'a WeaponType>,
    pub live: LiveParticles,

    pub burst_index: i32,

    pub unit_burst_delays: Option<[i32; 4]>,

    pub house_rof: NativeF64Bits,

    pub ae_rof: f64,

    pub attached_rof: Option<NativeF64Bits>,

    #[cfg(feature = "phobos")]
    pub rof_random_delay: Option<crate::rules::ini_value::PartialIntPair>,

    pub rof_ability: bool,

    pub veteran_rof: f64,

    pub occupants: Option<i32>,

    pub bunkered: bool,

    pub occupy_rof_multiplier: f32,

    pub bunker_rof_multiplier: f32,
}

pub(crate) fn get_rof(query: &RofQuery<'_>, rng: &mut SimRng) -> i32 {
    let stock_building_shortcut =
        query.building_ammo.is_some_and(|ammo| ammo > 1) && query.attached_rof.is_none();
    if stock_building_shortcut {
        return 1;
    }
    let Some(weapon) = query.weapon else {
        return 1;
    };
    if weapon.is_sonic
        || (weapon.use_spark_particles && query.live.spark)
        || (weapon.use_fire_particles && query.live.fire)
        || (weapon.is_railgun && query.live.railgun)
    {

        if query.npatch && query.rof_ability {
            return X::ftol_i32_low_masked(X::mul(
                X::load_i32(weapon.rof),
                X::load_f64(NativeF64Bits::from_bits(query.veteran_rof.to_bits())),
            ));
        }
        return weapon.rof;
    }
    if query.burst_index < weapon.burst {
        if let Some(delays) = query.unit_burst_delays
            && (1..=4).contains(&query.burst_index)
        {
            let delay = delays[(query.burst_index - 1) as usize];
            if delay != -1 {
                return delay;
            }
        }
        return rng.next_range_u32_inclusive(3, 5) as i32;
    }
    let jitter = rng.next_range_u32_inclusive(0, 2) as i32;

    #[cfg(feature = "phobos")]
    let jitter = match query.rof_random_delay {
        Some(range) if range.is_single() => range.low,
        Some(range) => rng.next_range_i32_inclusive(range.low, range.high),
        None => jitter,
    };

    let phobos_rof = f64::from(weapon.rof) * query.ae_rof;
    let weapon_rof = X::load_f64(NativeF64Bits::from_bits(phobos_rof.to_bits()));

    let weapon_rof = query
        .attached_rof
        .map_or(weapon_rof, |factor| X::mul(weapon_rof, X::load_f64(factor)));
    let mut rof = X::ftol_i32_low_masked(X::add(
        X::mul(weapon_rof, X::load_f64(query.house_rof)),
        X::load_i32(jitter),
    ));
    if query.rof_ability {
        rof = X::ftol_i32_low_masked(X::mul(
            X::load_i32(rof),
            X::load_f64(NativeF64Bits::from_bits(query.veteran_rof.to_bits())),
        ));
    }
    let zero = X::load_i32(0);
    if let Some(occupants) = query.occupants {
        if occupants > 0 {
            rof = rof.wrapping_div(occupants);
        }
        let multiplier = X::load_f32(NativeF32Bits::from_bits(
            query.occupy_rof_multiplier.to_bits(),
        ));
        if X::compare(multiplier, zero) == MaskedX87Ordering::Greater {
            rof = X::ftol_i32_low_masked(X::div(X::load_i32(rof), multiplier));
        }
    }
    if query.bunkered {
        let multiplier = X::load_f32(NativeF32Bits::from_bits(
            query.bunker_rof_multiplier.to_bits(),
        ));
        if !matches!(
            X::compare(multiplier, zero),
            MaskedX87Ordering::Equal | MaskedX87Ordering::Unordered
        ) {
            rof = X::ftol_i32_low_masked(X::div(X::load_i32(rof), multiplier));
        }
    }
    rof
}

#[cfg(all(test, tests_sim_combat_d_z))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    #[test]
    fn garrison_occupant_divisor_applies_at_ra2_identity_multiplier() {
        let weapon = {
            let ini = IniFile::from_str("[GUN]\nROF=120\nBurst=1\n");
            WeaponType::from_ini_section("GUN", ini.section("GUN").unwrap())
        };
        let rof_with = |occupants: i32, rng_seed: u64| {
            let query = RofQuery {
                npatch: false,
                building_ammo: None,
                weapon: Some(&weapon),
                live: LiveParticles::default(),
                burst_index: 1,
                unit_burst_delays: None,
                house_rof: NativeF64Bits::ONE,
                ae_rof: 1.0,
                attached_rof: None,
                #[cfg(feature = "phobos")]
                rof_random_delay: None,
                rof_ability: false,
                veteran_rof: 1.0,
                occupants: Some(occupants),
                bunkered: false,
                occupy_rof_multiplier: 1.0,
                bunker_rof_multiplier: 1.0,
            };
            get_rof(&query, &mut SimRng::new(rng_seed))
        };

        let one = rof_with(1, 9);
        let five = rof_with(5, 9);
        assert_eq!(
            one / 5,
            five,
            "five occupants reload at a fifth of one occupant's rate"
        );
        assert!(five < one, "a full garrison fires faster than a lone one");
    }

    #[cfg(feature = "phobos")]
    #[test]
    fn rof_random_delay_replaces_the_stock_jitter() {
        use crate::rules::ini_value::PartialIntPair;
        let ini = IniFile::from_str("[GUN]\nROF=40\nBurst=1\n");
        let weapon = WeaponType::from_ini_section("GUN", ini.section("GUN").unwrap());
        let rof = |range: PartialIntPair| {
            let query = RofQuery {
                building_ammo: None,
                weapon: Some(&weapon),
                live: LiveParticles::default(),
                burst_index: 1,
                unit_burst_delays: None,
                house_rof: NativeF64Bits::ONE,
                ae_rof: 1.0,
                attached_rof: None,
                rof_random_delay: Some(range),
                rof_ability: false,
                veteran_rof: 1.0,
                occupants: None,
                bunkered: false,
                occupy_rof_multiplier: 1.0,
                bunker_rof_multiplier: 1.0,
            };
            let mut rng = SimRng::new(9);
            let value = get_rof(&query, &mut rng);
            (value, rng.logical_state())
        };
        let mut expected = SimRng::new(9);
        expected.next_range_u32_inclusive(0, 2);
        let after_stock = expected.logical_state();
        let jitter = expected.next_range_i32_inclusive(10, 20);

        assert_eq!(
            rof(PartialIntPair::single(7)),
            (47, after_stock),
            "a single value replaces the jitter with no second draw"
        );
        assert_eq!(
            rof(PartialIntPair {
                low: 10,
                high: 20,
                values: 2,
            }),
            (40 + jitter, expected.logical_state()),
            "a range draws its own jitter after the stock draw"
        );
    }

    #[test]
    fn attach_effect_rof_scales_the_ordinary_arm_before_house_and_jitter() {
        let weapon = |text: &str| {
            let ini = IniFile::from_str(text);
            WeaponType::from_ini_section("GUN", ini.section("GUN").unwrap())
        };
        let ordinary = weapon("[GUN]\nROF=40\nBurst=1\n");
        fn query<'a>(weapon: &'a WeaponType, ae_rof: f64) -> RofQuery<'a> {
            RofQuery {
                npatch: false,
                building_ammo: None,
                weapon: Some(weapon),
                live: LiveParticles::default(),
                burst_index: 1,
                unit_burst_delays: None,
                house_rof: NativeF64Bits::ONE,
                ae_rof,
                attached_rof: None,
                #[cfg(feature = "phobos")]
                rof_random_delay: None,
                rof_ability: false,
                veteran_rof: 1.0,
                occupants: None,
                bunkered: false,
                occupy_rof_multiplier: 1.0,
                bunker_rof_multiplier: 1.0,
            }
        }
        let mut base_rng = SimRng::new(9);
        let mut ae_rng = SimRng::new(9);
        let base = get_rof(&query(&ordinary, 1.0), &mut base_rng);
        let doubled = get_rof(&query(&ordinary, 2.0), &mut ae_rng);
        assert_eq!(
            doubled,
            base + 40,
            "the shared jitter draw cancels; only ROF is doubled"
        );

        let sonic = weapon("[GUN]\nROF=40\nBurst=1\nIsSonic=yes\n");
        let mut rng = SimRng::new(3);
        assert_eq!(
            get_rof(&query(&sonic, 2.0), &mut rng),
            40,
            "the sonic return precedes the AE multiply"
        );
    }

    #[test]
    fn attached_rof_hook_preserves_native_reload_order_and_rng() {

        for (raw_rof, house, factor, ammo, stock, ares) in [
            (
                45,
                0x3ff0_0000_0000_0000,
                0x3ffc_0000_0000_0000_u64,
                None,
                46,
                79,
            ),
            (
                45,
                0x3fe9_9999_a000_0000,
                0x3ffc_0000_0000_0000,
                None,
                37,
                64,
            ),
            (
                10,
                0x3ff0_0000_0000_0000,
                0x3fc9_9999_9999_9999,
                None,
                11,
                2,
            ),
            (
                45,
                0x3ff0_0000_0000_0000,
                0x3ffc_0000_0000_0000,
                Some(2),
                1,
                79,
            ),
        ] {
            let ini = IniFile::from_str(&format!("[GUN]\nROF={raw_rof}\nBurst=1\n"));
            let weapon = WeaponType::from_ini_section("GUN", ini.section("GUN").unwrap());

            for (attached, expected) in [
                (None, stock),
                (Some(NativeF64Bits::from_bits(factor)), ares),
            ] {
                let query = RofQuery {
                    npatch: false,
                    building_ammo: ammo,
                    weapon: Some(&weapon),
                    live: LiveParticles::default(),
                    burst_index: 1,
                    unit_burst_delays: None,
                    house_rof: NativeF64Bits::from_bits(house),
                    ae_rof: 1.0,
                    attached_rof: attached,
                    #[cfg(feature = "phobos")]
                    rof_random_delay: None,
                    rof_ability: false,
                    veteran_rof: 1.0,
                    occupants: None,
                    bunkered: false,
                    occupy_rof_multiplier: 1.0,
                    bunker_rof_multiplier: 1.0,
                };
                let mut rng = SimRng::new(31);
                assert_eq!(get_rof(&query, &mut rng), expected);
                let mut expected_rng = SimRng::new(31);
                if attached.is_some() || ammo.is_none() {
                    expected_rng.next_range_u32_inclusive(0, 2);
                }
                assert_eq!(rng.logical_state(), expected_rng.logical_state());
            }
        }
    }

}

#[cfg(test)]
mod npatch_tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    #[test]
    fn npatch_sonic_and_particle_weapons_take_the_veteran_rof_bonus() {
        let ini = IniFile::from_str("[GUN]\nROF=45\nBurst=1\nIsSonic=yes\n");
        let weapon = WeaponType::from_ini_section("GUN", ini.section("GUN").unwrap());
        let query = |ability: bool| RofQuery {
            npatch: true,
            building_ammo: None,
            weapon: Some(&weapon),
            live: LiveParticles::default(),
            burst_index: 1,
            unit_burst_delays: None,
            house_rof: NativeF64Bits::ONE,
            ae_rof: 1.0,
            attached_rof: None,
            rof_ability: ability,
            veteran_rof: 0.8,
            occupants: None,
            bunkered: false,
            occupy_rof_multiplier: 1.0,
            bunker_rof_multiplier: 1.0,
        };
        let mut rng = SimRng::new(31);
        assert_eq!(
            get_rof(&query(true), &mut rng),
            36,
            "ftol(45 x 0.8) — the veteran reduction applies"
        );
        assert_eq!(get_rof(&query(false), &mut rng), 45, "no ability, raw ROF");
    }
}
