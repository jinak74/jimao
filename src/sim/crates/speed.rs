use crate::map::entities::EntityCategory;
use crate::sim::components::DriveCoord;
use crate::sim::houses::Houses;
use crate::sim::movement::ground_pose::position_world_coord;
use crate::sim::world::ObjectSubstrate;
use crate::util::native_x87::{NativeF64Bits, distance_3d_leptons};

pub(crate) fn apply_speed_crate(
    substrate: &mut ObjectSubstrate,
    houses: &Houses,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &crate::sim::intern::StringInterner,
    center: DriveCoord,
    radius: i32,
    multiplier: NativeF64Bits,
) -> bool {
    let ares = rules.ares_form();
    let mut announce = false;

    for &id in substrate
        .display
        .members(crate::sim::world::display_layers::DisplayLayer::GROUND)
    {
        let Some(entity) = substrate.entities.get_mut(id) else {
            continue;
        };
        if !entity.category().is_foot() {
            continue;
        }
        let position = position_world_coord(&entity.position);
        if distance_3d_leptons(
            [center.x, center.y, center.z],
            [position.x, position.y, position.z],
        ) >= radius
        {
            continue;
        }

        if !rules.ares() && entity.category() == EntityCategory::Aircraft {
            continue;
        }
        if entity.foot_speed.accept_speed_crate(multiplier) {

            if ares {
                entity.recompute_ares_attached_stats(rules, interner);
            }
            announce |= houses
                .get(&entity.owner())
                .is_some_and(|house| house.player_control());
        }
    }
    announce
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
    use crate::sim::world::Simulation;
    use crate::sim::{combat::Health, game_entity::GameEntity, house_state::HouseState};
    use crate::util::fixed_math::SimFixed;

    #[test]
    fn lifecycle_ground_membership_controls_recipients_independently_of_logic() {
        use crate::sim::world::{PlacementEvidence, RevealPosition, RevealRequest};
        let mut sim = Simulation::new();
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\nSpeed=4\n",
        ))
        .unwrap();
        let owner = sim.interner.intern("Americans");
        let type_id = sim.interner.intern("E1");
        for id in 1..=3 {
            assert_eq!(sim.substrate.allocate_stable_id(), id);
            let mut entity = GameEntity::new_at_frame_zero_for_test(
                id,
                10,
                10,
                0,
                0,
                owner,
                Health::new(100),
                type_id,
                EntityCategory::Infantry,
                0,
                5,
                true,
            );
            entity.position.set_sub_x_for_test(SimFixed::from_num(128));
            entity.position.set_sub_y_for_test(SimFixed::from_num(128));
            sim.substrate.entities.insert(entity);
            if id != 3 {
                sim.try_reveal_entity(
                    id,
                    RevealRequest {
                        position: RevealPosition::new(
                            10,
                            10,
                            0,
                            None,
                            SimFixed::from_num(128),
                            SimFixed::from_num(128),
                        ),
                        placement: PlacementEvidence::MarkSucceeded,
                        logic_eligible: id == 2,
                    },
                );
            }
        }
        sim.object_conceal(2);
        assert!(sim.substrate.logic.as_slice().is_empty());
        let multiplier = NativeF64Bits::from_bits(1.2f64.to_bits());
        apply_speed_crate(
            &mut sim.substrate,
            &sim.houses,
            &rules,
            &sim.interner,
            DriveCoord {
                x: 2688,
                y: 2688,
                z: 0,
            },
            768,
            multiplier,
        );
        assert_eq!(
            sim.substrate
                .entities
                .get(1)
                .unwrap()
                .foot_speed
                .crate_multiplier(),
            multiplier
        );
        for id in [2, 3] {
            assert_eq!(
                sim.substrate
                    .entities
                    .get(id)
                    .unwrap()
                    .foot_speed
                    .crate_multiplier(),
                NativeF64Bits::ONE
            );
        }
    }

    #[test]
    fn speed_crate_picker_and_recipient_use_profile_and_permanent_baseline() {
        use crate::rules::powerups::POWERUP_SPEED;
        use crate::rules::terrain_rules::LandType;
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=MOVER\n[InfantryTypes]\n0=SOLDIER\n[AircraftTypes]\n0=PLANE\n\
             [MOVER]\nStrength=100\nSpeed=4\n[SOLDIER]\nStrength=100\nSpeed=4\n[PLANE]\nStrength=100\nSpeed=4\n",
        )).unwrap();
        let factor = NativeF64Bits::from_bits(0x3ff3_3333_3333_3333);
        for (category, name) in [
            (EntityCategory::Unit, "MOVER"),
            (EntityCategory::Infantry, "SOLDIER"),
            (EntityCategory::Aircraft, "PLANE"),
        ] {
            for already_upgraded in [false, true] {
                let mut sim = Simulation::with_seed(17);
                let owner = sim.interner.intern("Americans");
                sim.houses
                    .register(HouseState::new(owner, 0, None, true, 0, 10));
                let id = sim.substrate.allocate_stable_id();
                let mut entity =
                    GameEntity::test_default_of_category(id, name, "Americans", 10, 10, category);
                entity.set_owner_for_test(owner);
                entity.set_type_ref_for_test(sim.interner.intern(name));
                entity.position.set_sub_x_for_test(SimFixed::from_num(128));
                entity.position.set_sub_y_for_test(SimFixed::from_num(128));
                if already_upgraded {
                    assert!(entity.foot_speed.accept_speed_crate(factor));
                }
                sim.substrate.entities.insert(entity);

                sim.substrate.display.submit(
                    id,
                    Some(crate::sim::world::display_layers::DisplayLayer::GROUND),
                );
                let expected =
                    !already_upgraded && (rules.ares() || category != EntityCategory::Aircraft);
                let slot = super::super::pickup::multiplayer_eligible_slot(
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.houses,
                    &rules,
                    id,
                    LandType::Clear.as_index(),
                    POWERUP_SPEED,
                );
                assert_eq!(
                    slot == POWERUP_SPEED,
                    expected,
                    "{category:?} prior={already_upgraded}"
                );
                let position = position_world_coord(&sim.entities().get(id).unwrap().position);
                let announced = apply_speed_crate(
                    &mut sim.substrate,
                    &sim.houses,
                    &rules,
                    &sim.interner,
                    DriveCoord {
                        x: position.x,
                        y: position.y,
                        z: position.z,
                    },
                    1,
                    factor,
                );
                assert_eq!(announced, expected, "{category:?} prior={already_upgraded}");
                let state = &sim.entities().get(id).unwrap().foot_speed;
                assert_eq!(
                    state.crate_multiplier(),
                    if expected || already_upgraded {
                        factor
                    } else {
                        NativeF64Bits::ONE
                    }
                );
                assert!(!state.attached());
            }
        }
    }

}
