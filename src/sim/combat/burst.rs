use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize)]
pub struct WeaponBurst {
    index: i32,

    #[serde(default)]
    radial_index: i32,
}

impl Hash for WeaponBurst {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.index.hash(state);

        if self.radial_index != 0 {
            b"radial-fire-index".hash(state);
            self.radial_index.hash(state);
        }
    }
}

impl WeaponBurst {
    pub(crate) fn index(self) -> i32 {
        self.index
    }

    pub(crate) fn next_index(self) -> i32 {
        self.index.wrapping_add(1)
    }

    pub(crate) fn advance(&mut self) -> i32 {
        self.index = self.next_index();
        self.index
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn radial_index(self) -> i32 {
        self.radial_index
    }

    pub(crate) fn take_radial_index(&mut self, segments: i32) -> i32 {
        let index = self.radial_index;
        if segments > 0 {
            let next = index.wrapping_add(1);
            self.radial_index = if next >= segments { 0 } else { next };
        }
        index
    }

    pub(crate) fn reset(&mut self) {
        self.index = 0;
    }

    pub(crate) fn complete_shot(&mut self, burst: i32) {

        self.index = self.advance().wrapping_rem(burst);
    }
}

#[cfg(all(test, tests_sim_combat_a_c))]
mod tests {
    use super::*;
    use crate::sim::combat::TargetKind;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::mission::concrete_effects::represented_assign_target;

    #[test]
    fn player_orders_cancel_the_previous_burst_through_target_assignment() {
        use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
        use crate::sim::command::Command;
        use crate::sim::pathfinding::PathGrid;
        use crate::sim::world::Simulation;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=TANK\n[TANK]\nStrength=200\nSpeed=6\nPrimary=Gun\n\
             [Gun]\nDamage=10\nROF=100\nRange=8\nBurst=2\n",
        ))
        .unwrap();
        let grid = PathGrid::new(32, 32);
        for order in 0..4 {
            let mut sim = Simulation::with_seed(0);
            crate::sim::world::install_fixture_path_grid(&mut sim.path_grid, Some(&grid));
            let id = sim
                .spawn_object("TANK", "Americans", 4, 4, 64, &rules)
                .unwrap();
            let entity = sim.substrate.entities.get_mut(id).unwrap();
            represented_assign_target(
                entity,
                Some(TargetKind::Cell(5, 4)),
                rules.ares_form(),
                rules.npatch_fixes(),
            );
            entity
                .passive_scan
                .set_passively_acquired_target_for_test(true);
            entity.seldom.weapon_burst.complete_shot(2);
            assert_eq!(entity.seldom.weapon_burst.index(), 1);
            let command = match order {
                0 => Command::Stop { entity_id: id },
                1 => Command::Move {
                    entity_id: id,
                    target_rx: 8,
                    target_ry: 4,
                },
                2 => Command::AttackMove {
                    entity_id: id,
                    target: None,
                    destination: Some(crate::sim::combat::TargetKind::Cell(8, 4)),
                },
                _ => Command::Guard {
                    entity_id: id,
                    target: None,
                },
            };
            assert!(sim.apply_command("Americans", &command, Some(&rules)));
            let entity = sim.substrate.entities.get_mut(id).unwrap();
            assert!(entity.attack_target.target().is_none(), "{command:?}");
            assert!(!entity.passive_scan.acquired(), "{command:?}");

            let reset = if rules.ares_form() || rules.npatch_fixes() {
                1
            } else {
                0
            };
            assert_eq!(entity.seldom.weapon_burst.index(), reset, "{command:?}");

            represented_assign_target(
                entity,
                Some(TargetKind::Cell(6, 4)),
                rules.ares_form(),
                rules.npatch_fixes(),
            );
            assert_eq!(entity.seldom.weapon_burst.index(), reset, "{command:?}");
        }
    }

    #[test]
    fn npatch_an_interrupted_burst_resumes_instead_of_reloading_free() {
        use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
        use crate::sim::command::Command;
        use crate::sim::pathfinding::PathGrid;
        use crate::sim::world::Simulation;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[Animations]\n0=VEHCHUTE\n\
             [General]\nNPatch=yes\nVehicleParachute=VEHCHUTE\n\
             [VehicleTypes]\n0=TANK\n[TANK]\nStrength=200\nSpeed=6\nPrimary=Gun\n\
             [Gun]\nDamage=10\nROF=100\nRange=8\nBurst=2\n",
        ))
        .unwrap();
        assert!(rules.npatch(), "VehicleParachute turns NPatch on");
        let grid = PathGrid::new(32, 32);
        let mut sim = Simulation::with_seed(0);
        crate::sim::world::install_fixture_path_grid(&mut sim.path_grid, Some(&grid));
        let id = sim
            .spawn_object("TANK", "Americans", 4, 4, 64, &rules)
            .unwrap();
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        represented_assign_target(
            entity,
            Some(TargetKind::Cell(5, 4)),
            rules.ares_form(),
            rules.npatch_fixes(),
        );
        entity.seldom.weapon_burst.complete_shot(2);
        assert_eq!(entity.seldom.weapon_burst.index(), 1, "mid-burst");
        assert!(sim.apply_command("Americans", &Command::Stop { entity_id: id }, Some(&rules)));
        assert_eq!(
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .seldom
                .weapon_burst
                .index(),
            1,
            "the interruption keeps the burst slot"
        );

        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity.seldom.weapon_burst.complete_shot(2);
        assert_eq!(entity.seldom.weapon_burst.index(), 0, "the burst wrapped");
    }

    #[test]
    fn special_orders_use_target_setter_after_admission() {
        use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
        use crate::sim::command::Command;
        use crate::sim::world::Simulation;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=TANK\n1=APC\n\
             [InfantryTypes]\n0=TANY\n1=ENGINEER\n\
             [BuildingTypes]\n0=DEPOT\n1=ENEMY\n2=BUNKER\n\
             [TANK]\nStrength=200\nSpeed=6\nPrimary=Gun\nTurret=yes\n\
             [APC]\nStrength=200\nPassengers=5\nSizeLimit=2\n\
             Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
             [TANY]\nStrength=100\nSpeed=4\nC4=yes\nPrimary=Gun\n\
             [ENGINEER]\nStrength=100\nSpeed=4\nEngineer=yes\n\
             [DEPOT]\nStrength=1000\nUnitRepair=yes\n\
             [ENEMY]\nStrength=1000\nCapturable=yes\nCanC4=yes\n\
             [BUNKER]\nStrength=1000\nBunker=yes\n\
             [Gun]\nDamage=10\nROF=100\nRange=8\nBurst=2\n",
        ))
        .unwrap();
        for order in 0..5 {
            for had_target in [false, true] {
                let mut sim = Simulation::with_seed(0);
                let actor_type = match order {
                    1 | 2 => "TANY",
                    3 => "ENGINEER",
                    _ => "TANK",
                };
                let destination_type = match order {
                    0 => "DEPOT",
                    1 => "APC",
                    2 | 3 => "ENEMY",
                    _ => "BUNKER",
                };
                let id = sim
                    .spawn_object(actor_type, "Americans", 4, 4, 64, &rules)
                    .unwrap();
                let destination = sim
                    .spawn_object(
                        destination_type,
                        if matches!(order, 2 | 3) {
                            "Russians"
                        } else {
                            "Americans"
                        },
                        8,
                        4,
                        64,
                        &rules,
                    )
                    .unwrap();
                let actor = sim.substrate.entities.get_mut(id).unwrap();
                actor.health.set_for_test(actor.health.current() / 2);
                if had_target {
                    represented_assign_target(
                        actor,
                        Some(TargetKind::Cell(6, 4)),
                        rules.ares_form(),
                        rules.npatch_fixes(),
                    );
                }
                actor
                    .passive_scan
                    .set_passively_acquired_target_for_test(true);
                actor.seldom.weapon_burst.complete_shot(2);
                let command = match order {
                    2 => Command::PlantC4 {
                        attacker_id: id,
                        target_building_id: destination,
                    },
                    3 => Command::CaptureBuilding {
                        engineer_id: id,
                        target_building_id: destination,
                    },

                    _ => Command::clicked_mission(
                        id,
                        crate::sim::mission::MissionType::Enter,
                        TargetKind::Entity(destination),
                    ),
                };

                if matches!(order, 2 | 3) {
                    assert!(!sim.apply_command("Russians", &command, Some(&rules)));
                    let actor = sim.substrate.entities.get(id).unwrap();
                    assert_eq!(
                        actor.attack_target.target().is_some(),
                        had_target,
                        "{command:?}"
                    );
                    assert!(actor.passive_scan.acquired(), "{command:?}");
                    assert_eq!(actor.seldom.weapon_burst.index(), 1, "{command:?}");
                }

                assert!(
                    sim.apply_command("Americans", &command, Some(&rules)),
                    "{command:?}"
                );
                let actor = sim.substrate.entities.get_mut(id).unwrap();
                assert!(actor.attack_target.target().is_none(), "{command:?}");
                assert!(!actor.passive_scan.acquired(), "{command:?}");

                let kept = i32::from(!had_target || rules.ares_form() || rules.npatch_fixes());
                assert_eq!(actor.seldom.weapon_burst.index(), kept, "{command:?}");

                represented_assign_target(
                    actor,
                    Some(TargetKind::Cell(7, 4)),
                    rules.ares_form(),
                    rules.npatch_fixes(),
                );
                assert_eq!(actor.seldom.weapon_burst.index(), kept, "{command:?}");
            }
        }
    }

}
