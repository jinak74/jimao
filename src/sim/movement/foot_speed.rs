use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::{MaskedX87Chop53 as X, NativeF32Bits, NativeF64Bits};

pub fn owner_speed_bonus(
    houses: &crate::sim::houses::Houses,
    entity: &GameEntity,
    object: Option<&ObjectType>,
) -> NativeF32Bits {
    object
        .zip(houses.get(&entity.owner()))
        .map_or(NativeF32Bits::ONE, |(object, house)| {
            house.speed_bonus(object.category)
        })
}

pub(super) fn adjusted_speed(
    entity: &GameEntity,
    object: Option<&ObjectType>,
    veteran_speed: f64,
    houses: &crate::sim::houses::Houses,
) -> SimFixed {
    crate::sim::combat::veterancy::entity_mover_speed_leptons_per_second(
        entity,
        object,
        object.map_or(4, |object| object.speed),
        veteran_speed,
        owner_speed_bonus(houses, entity, object),
    )
}

pub(crate) fn owner_current_speed_from_native_fraction(
    adjusted_speed_per_second: SimFixed,
    current_speed_fraction: NativeF64Bits,
    ae_speed_multiplier: f64,
) -> i32 {
    let adjusted_type_speed = (adjusted_speed_per_second / SimFixed::from_num(15)).to_num::<i32>();
    let speed = X::ftol_i32_low_masked(X::mul(
        X::load_i32(adjusted_type_speed),
        X::load_f64(current_speed_fraction),
    ));

    crate::sim::attach_effect::scale_i32(speed, ae_speed_multiplier)
}

#[cfg(test)]
pub(crate) fn owner_current_speed_from_fraction(
    adjusted_speed_per_second: SimFixed,
    current_speed_fraction: SimFixed,
) -> i32 {
    owner_current_speed_from_native_fraction(
        adjusted_speed_per_second,
        NativeF64Bits::from_bits(current_speed_fraction.to_num::<f64>().to_bits()),
        1.0,
    )
}

#[derive(Clone, Copy)]
pub struct SpeedRules<'a> {
    rules: &'a RuleSet,
    interner: &'a StringInterner,
    houses: &'a crate::sim::houses::Houses,
}

impl<'a> SpeedRules<'a> {
    pub fn new(
        rules: &'a RuleSet,
        interner: &'a StringInterner,
        houses: &'a crate::sim::houses::Houses,
    ) -> Self {
        Self {
            rules,
            interner,
            houses,
        }
    }

    pub fn owner_current_speed(self, entity: &GameEntity) -> i32 {
        owner_current_speed(
            entity,
            self.interner.object_type(entity.type_ref(), self.rules),
            self.rules.general.veteran_speed,
            self.houses,
        )
    }
}

pub fn owner_current_speed(
    entity: &GameEntity,
    object: Option<&ObjectType>,
    veteran_speed: f64,
    houses: &crate::sim::houses::Houses,
) -> i32 {
    owner_current_speed_from_native_fraction(
        adjusted_speed(entity, object, veteran_speed, houses),
        entity.foot_speed.native_applied_fraction(),
        entity.phobos_speed_multiplier(),
    )
}

#[cfg(any(test, feature = "test-support"))]

pub(crate) fn current_speed_for_test(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    houses: &crate::sim::houses::Houses,
    id: u64,
    rules: &RuleSet,
) -> i32 {
    let entity = entities.get(id).expect("live entity");
    owner_current_speed(
        entity,
        interner.object_type(entity.type_ref(), rules),
        rules.general.veteran_speed,
        houses,
    )
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;

    #[test]
    fn attach_effect_speed_multiplier_scales_the_final_getter() {
        let adjusted = SimFixed::from_num(30 * 15);
        let fraction = NativeF64Bits::ONE;
        let speed =
            |multiplier| owner_current_speed_from_native_fraction(adjusted, fraction, multiplier);
        assert_eq!(speed(1.0), 30, "identity");
        assert_eq!(speed(1.5), 45);
        assert_eq!(speed(0.55), 16, "16.5 truncates toward zero");
        assert_eq!(speed(0.0), 0);
        assert_eq!(speed(-1.0), -30);
        assert_eq!(speed(f64::NAN), i32::MIN, "C++'s out-of-range/NaN int cast");
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn retail_track_moves_preserve_native_braking_and_paid_budget() {
        use crate::sim::command::Command;
        use crate::sim::movement::track_process::TrackFamily;
        use crate::util::native_x87::NativeF64Bits;
        let Some(retail) =
            crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
        else {
            return;
        };
        let rules = retail.rules;
        'scenario: for (kind, family) in [("APOC", TrackFamily::Drive), ("SUB", TrackFamily::Ship)]
        {
            let object = rules.object(kind).unwrap();
            assert_eq!(object.speed, 4);
            assert_eq!(object.decel_factor.bits(), 0x3f60_624d_d2f1_a9fc);
            assert_eq!(object.slowdown_distance, 500);
            let mut sim = if family == TrackFamily::Ship {
                crate::sim::arena_fixture::rival_water_arena(&rules, 43710, 64)
            } else {
                crate::sim::arena_fixture::rival_arena_with_size(&rules, 43710, 64)
            };
            crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
            sim.resolve_type_handles(&rules);
            sim.session.game_options_mut_for_test().short_game = false;
            let owner = sim.interner.get("Americans").unwrap();
            sim.session.set_current_house_for_test(Some(owner));
            let actor = sim
                .spawn_object(kind, "Americans", 12, 12, 0, &rules)
                .unwrap();
            assert!(sim.apply_command(
                "Americans",
                &Command::Move {
                    entity_id: actor,
                    target_rx: 40,
                    target_ry: 12,
                },
                Some(&rules)
            ));
            let mut full_speed = false;
            let mut brakes = 0;
            for _ in 0..1500 {
                let entity = sim.entities().get(actor).unwrap();
                let before = entity.foot_speed.applied_fraction().to_bits();
                let prior = entity.locomotor.as_ref().unwrap().track_progress(family);
                let head = entity.locomotor.as_ref().unwrap().track_head(family);
                let commands = sim.take_due_commands();
                sim.advance_app_frame(
                    &commands,
                    &rules,
                    33,
                    crate::sim::world::TickLane::Ordinary,
                    &mut Default::default(),
                )
                .unwrap();
                let entity = sim.entities().get(actor).unwrap();
                let applied = entity.foot_speed.applied_fraction().to_bits();
                let loco = entity.locomotor.as_ref().unwrap();
                let target = loco.track_target_fraction_native(family).unwrap();
                if before == 65536 {
                    full_speed = true;
                }

                if full_speed
                    && target == NativeF64Bits::ONE
                    && (1308..=1312).contains(&(before - applied))
                {
                    assert!(loco.track_progress(family).unwrap().turn_index() < 64);
                    brakes += 1;
                } else if brakes > 0 && before != applied {
                    brakes = 0;
                    full_speed = applied == 65536;
                }
                if brakes == 5 {
                    assert_eq!(
                        entity.foot_speed.native_applied_fraction().bits(),
                        0x3fec_cccc_cccc_cccc,
                        "{kind} exact fifth brake"
                    );
                    assert_eq!(
                        super::SpeedRules::new(&rules, &sim.interner, &sim.houses)
                            .owner_current_speed(entity),
                        8,
                        "{kind} getter"
                    );
                    let before = prior.unwrap();
                    let after = loco.track_progress(family).unwrap();
                    assert_eq!(loco.track_head(family), head, "{kind} paid segment");
                    assert_eq!(after.turn_index(), before.turn_index());
                    assert_eq!(after.reversed(), before.reversed());
                    assert_eq!(
                        7 * (after.cursor() - before.cursor()) + after.residual()
                            - before.residual(),
                        8,
                        "{kind} native budget must reach the paid track cursor"
                    );
                    continue 'scenario;
                }
            }
            panic!("ordinary {kind} Move never produced the full-speed braking history");
        }
    }

    #[test]
    fn retail_movers_below_speed_one_author_no_speed() {
        let Some(ini) = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini") else {
            return;
        };
        let rules =
            crate::rules::retail_ini_fixture::retail_rulesmd_rules().expect("retail rulesmd.ini");
        let slow: Vec<&str> = rules
            .infantry_ids
            .iter()
            .chain(&rules.vehicle_ids)
            .chain(&rules.aircraft_ids)
            .filter(|id| rules.object(id).is_none_or(|object| object.speed < 1))
            .map(String::as_str)
            .collect();
        assert_eq!(
            slow,
            ["DeathDummy", "YDUM", "VISC_LRG", "VISC_SML", "APACHE"]
        );
        assert!(slow.iter().all(|id| {
            ini.section(id)
                .is_none_or(|section| !section.is_present("Speed"))
        }));
    }

    #[test]
    fn owner_house_speed_bonus_reaches_the_live_getter() {
        use crate::rules::ini_parser::IniFile;
        use crate::sim::house_state::HouseState;
        use crate::sim::intern::{test_intern, test_interner};
        let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
            "[Countries]\n0=Americans\n[Americans]\nSpeedUnitsMult=1.5\nSpeedInfantryMult=3\n\
             [VehicleTypes]\n0=MTNK\n[MTNK]\nSpeed=7\n\
             [InfantryTypes]\n0=E1\n[E1]\nSpeed=4\n",
        ))
        .unwrap();
        let mut mtnk =
            crate::sim::game_entity::GameEntity::test_default(1, "MTNK", "Americans", 0, 0);
        mtnk.foot_speed
            .set_speed_fraction(crate::util::fixed_math::SIM_ONE);
        let americans = test_intern("Americans");
        let mut house = HouseState::new(americans, 0, None, false, 0, 10);
        house.project_country_mults(&rules, &test_interner());
        let houses = [house].into_iter().collect::<crate::sim::houses::Houses>();
        let speed = |houses| super::owner_current_speed(&mtnk, rules.object("MTNK"), 1.0, houses);
        let no_houses = crate::sim::houses::Houses::default();
        assert_eq!(speed(&no_houses), 17);
        assert_eq!(speed(&houses), 25);
        let mut e1 = crate::sim::game_entity::GameEntity::test_default(2, "E1", "Americans", 0, 0);
        e1.foot_speed
            .set_speed_fraction(crate::util::fixed_math::SIM_ONE);
        assert_eq!(
            super::owner_current_speed(&e1, rules.object("E1"), 1.0, &houses),
            30
        );
    }

}
