use super::gates::{evaluate_early_gates, evaluate_late_gates};
use super::kernel::{DamageWarhead, apply_warhead_damage};
use super::{DamageGate, DamageOutcome, DefenceDivisors, ImmunityInputs, TargetDamageView};
use crate::util::native_x87::MaskedX87Chop53 as X;

pub(crate) fn defence_divides(damage: i32, divisors: &DefenceDivisors) -> i32 {
    defence_divides_unfloored(damage, divisors).max(1)
}

fn defence_divides_unfloored(damage: i32, divisors: &DefenceDivisors) -> i32 {
    let mut damage = X::ftol_i32_low_masked(X::div(
        X::load_i32(damage),
        X::mul(
            X::load_f32(divisors.house_type_armor),
            X::load_f64(divisors.unit_armor),
        ),
    ));

    if divisors.ae_armor != 1.0 {
        damage = crate::sim::attach_effect::divide_i32(damage, divisors.ae_armor);
    }
    if let Some(rank_armor) = divisors.rank_armor {
        damage = X::ftol_i32_low_masked(X::div(X::load_i32(damage), X::load_f64(rank_armor)));
    }
    damage
}

pub(crate) fn receive_damage(
    incoming: i32,
    warhead: Option<DamageWarhead>,
    target: &TargetDamageView,
    divisors: &DefenceDivisors,
    gates: &ImmunityInputs,
    distance_leptons: i32,
    scenario_no_damage: bool,
    max_damage: i32,
) -> DamageOutcome {
    let unaffected = DamageOutcome {
        readiness_damage: None,
        apply_object_damage: false,
        hp_delta: 0,
        post_object_damage: None,
        psychedelic_value: None,
        invulnerability_impact_damage: None,
        reached_survivor_postlude: false,
    };

    let mut dmg = incoming;
    if !gates.ignore_defenses && dmg >= 0 {
        dmg = defence_divides_unfloored(dmg, divisors);
        if !gates.skip_low_damage_check {
            dmg = dmg.max(1);
        }
    }

    let (gate, readiness_damage) = match evaluate_early_gates(gates) {
        Some(gate) => (gate, None),
        None => (evaluate_late_gates(gates), Some(dmg)),
    };
    let unaffected = DamageOutcome {
        readiness_damage,
        ..unaffected
    };
    let kernel_damage = |damage, distance| {
        warhead.map_or(0, |warhead| {
            apply_warhead_damage(
                damage,
                warhead.cell_spread,
                warhead.percent_at_max,
                warhead.armor_multiplier,
                distance,
                scenario_no_damage,
                max_damage,
            )
        })
    };
    match gate {
        DamageGate::Nullified { clear_damage } => {
            return DamageOutcome {

                post_object_damage: Some(if clear_damage { 0 } else { dmg }),
                ..unaffected
            };
        }
        DamageGate::Invulnerable => {
            return DamageOutcome {
                invulnerability_impact_damage: Some(dmg.wrapping_shl(1)),
                post_object_damage: Some(0),
                ..unaffected
            };
        }
        DamageGate::MindControlled => {

            let psychedelic_value = kernel_damage(dmg, 0);
            return DamageOutcome {
                readiness_damage,
                apply_object_damage: false,
                hp_delta: 0,
                post_object_damage: Some(psychedelic_value),
                psychedelic_value: Some(psychedelic_value),
                invulnerability_impact_damage: None,
                reached_survivor_postlude: false,
            };
        }
        DamageGate::Pass => {}
    }

    if target.current_hp < 1 || dmg == 0 || (!gates.ignore_defenses && target.object_immune) {
        return DamageOutcome {
            post_object_damage: Some(dmg),
            reached_survivor_postlude: true,
            ..unaffected
        };
    }

    if let Some(relative) = target.relative_damage {
        dmg = if dmg < 0 {
            relative.wrapping_neg()
        } else {
            relative
        };
    }

    let delta = if gates.ignore_defenses {
        dmg
    } else {
        kernel_damage(dmg, distance_leptons)
    };

    DamageOutcome {
        readiness_damage,
        apply_object_damage: true,
        hp_delta: delta,
        post_object_damage: Some(delta),
        psychedelic_value: None,
        invulnerability_impact_damage: None,
        reached_survivor_postlude: true,
    }
}

#[cfg(all(test, tests_sim_combat_d_z))]
pub(crate) mod tests {
    use super::*;
    use crate::sim::combat::damage::{DefenceDivisors, ImmunityInputs, TargetDamageView};
    use crate::util::native_x87::NativeF64Bits;

    const MAXD: i32 = 10000;

    fn direct_warhead(verses: f64) -> Option<DamageWarhead> {
        Some(DamageWarhead {
            cell_spread: 0.0,
            percent_at_max: 1.0,
            armor_multiplier: multiplier(verses),
        })
    }

    #[test]
    fn attach_effect_armor_divides_between_the_stock_and_rank_divides() {
        let divided = |ae_armor, rank_armor| {
            super::defence_divides(
                100,
                &DefenceDivisors {
                    ae_armor,
                    rank_armor,
                    ..DefenceDivisors::default()
                },
            )
        };
        assert_eq!(divided(2.0, None), 50);
        assert_eq!(divided(0.5, None), 200);
        assert_eq!(
            divided(2.0, Some(NativeF64Bits::from_bits(1.5_f64.to_bits()))),
            33,
            "the rank divide follows the effect divide"
        );
        assert_eq!(divided(1.0, None), 100, "identity");
        assert_eq!(
            divided(0.0, None),
            1,
            "an infinite quotient casts to INT_MIN and floors to 1"
        );
    }

    pub(crate) fn object_with_ability(
        ability: crate::rules::object_type::Ability,
        veteran: bool,
        elite: bool,
    ) -> crate::rules::object_type::ObjectType {
        use crate::rules::object_type::{AbilityFlags, ObjectCategory, ObjectType};
        let ini = crate::rules::ini_parser::IniFile::from_str("[X]\nStrength=300\n");
        let mut object =
            ObjectType::from_ini_section("X", ini.section("X").unwrap(), ObjectCategory::Vehicle);
        let flags = |on: bool| {
            if on {
                AbilityFlags::from_abilities(&[ability])
            } else {
                AbilityFlags::from_abilities(&[])
            }
        };
        object.veteran_abilities = flags(veteran);
        object.elite_abilities = flags(elite);
        object
    }

    fn tgt(_strength: i32, hp: i32) -> TargetDamageView {
        TargetDamageView {
            current_hp: hp,
            object_immune: false,
            relative_damage: None,
        }
    }
    fn allow() -> ImmunityInputs {
        ImmunityInputs {
            affects_allies: true,
            ..Default::default()
        }
    }
    fn multiplier(v: f64) -> NativeF64Bits {
        NativeF64Bits::from_bits(v.to_bits())
    }

    #[test]
    fn the_shield_zero_packet_suppresses_the_low_damage_floor() {
        let target = tgt(300, 300);
        let unflagged = receive_damage(
            0,
            direct_warhead(1.0),
            &target,
            &DefenceDivisors::default(),
            &allow(),
            0,
            false,
            MAXD,
        );
        assert_eq!(unflagged.post_object_damage, Some(1));
        let flagged = receive_damage(
            0,
            direct_warhead(1.0),
            &target,
            &DefenceDivisors::default(),
            &ImmunityInputs {
                affects_allies: true,
                skip_low_damage_check: true,
                ..Default::default()
            },
            0,
            false,
            MAXD,
        );
        assert_eq!(flagged.post_object_damage, Some(0));
    }

    #[test]
    fn gsi_08_09_dead_target_skips_the_kernel_and_reports_pre_kernel_damage() {
        let dead = receive_damage(
            400,
            direct_warhead(0.25),
            &tgt(300, 0),
            &DefenceDivisors::default(),
            &allow(),
            0,
            false,
            MAXD,
        );
        assert_eq!(dead.hp_delta, 0);

        assert_eq!(dead.post_object_damage, Some(400));
        assert!(dead.reached_survivor_postlude);
    }

    #[test]
    fn gsi_08_09_dead_target_is_gated_even_when_defenses_are_ignored() {
        let ignoring = ImmunityInputs {
            affects_allies: true,
            ignore_defenses: true,
            ..Default::default()
        };
        let out = receive_damage(
            400,
            direct_warhead(1.0),
            &tgt(300, 0),
            &DefenceDivisors::default(),
            &ignoring,
            0,
            false,
            MAXD,
        );
        assert_eq!(out.hp_delta, 0);
    }

    #[test]
    fn gsi_08_09_hp_one_still_enters_the_kernel() {
        let alive = receive_damage(
            400,
            direct_warhead(0.25),
            &tgt(300, 1),
            &DefenceDivisors::default(),
            &allow(),
            0,
            false,
            MAXD,
        );
        assert_eq!(alive.hp_delta, 100);
    }

    #[test]
    fn overkill_stays_uncommitted_until_object_owner() {

        let o = receive_damage(
            500,
            direct_warhead(1.0),
            &tgt(300, 50),
            &DefenceDivisors::default(),
            &allow(),
            0,
            false,
            MAXD,
        );
        assert_eq!(o.hp_delta, 500);
    }

    #[test]
    fn non_building_zero_verses_is_unaffected() {

        let o = receive_damage(
            10,
            direct_warhead(0.0001),
            &tgt(1000, 1000),
            &DefenceDivisors::default(),
            &allow(),
            0,
            false,
            MAXD,
        );
        assert_eq!(o.hp_delta, 0);
    }

    #[test]
    fn mindcontrol_applies_zero_hp() {
        let g = ImmunityInputs {
            attacker_present: true,
            psychedelic: true,
            ..allow()
        };
        let o = receive_damage(
            100,
            direct_warhead(1.0),
            &tgt(300, 300),
            &DefenceDivisors::default(),
            &g,
            0,
            false,
            MAXD,
        );
        assert_eq!(o.hp_delta, 0);
        assert_eq!(o.psychedelic_value, Some(100));
    }

    #[test]
    fn invulnerability_returns_native_doubled_impact_argument() {
        let g = ImmunityInputs {
            invulnerable: true,
            ..allow()
        };
        let o = receive_damage(
            100,
            direct_warhead(1.0),
            &tgt(300, 300),
            &DefenceDivisors::default(),
            &g,
            0,
            false,
            MAXD,
        );
        assert_eq!(o.hp_delta, 0);
        assert_eq!(o.invulnerability_impact_damage, Some(200));
    }
}
