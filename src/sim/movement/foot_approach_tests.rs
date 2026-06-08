use super::*;
use crate::sim::world::intern_rule_type_ids;
use serde_json::Value;

#[test]
#[ignore = "slow; run when changing what it covers"]
fn retail_legionnaire_attacks_distant_object_after_teleport_recovery() {
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::house_state::HouseState;
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let rules = retail.rules;
    for (target_type, target_x, stop_after_freeze) in [
        ("HTNK", 25, false),
        ("GAWEAP", 25, false),
        ("E1", 25, false),
        ("HTNK", 13, false),
        ("HTNK", 25, true),
    ] {
        let mut sim = Simulation::with_seed(11);
        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        for (name, side) in [("Americans", 0), ("Russians", 1)] {
            let owner = sim.intern(name);
            sim.houses
                .register(HouseState::new(owner, side, None, true, 0, 10));
        }
        let grid = crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
        let target = sim
            .spawn_object_at_height(target_type, "Russians", target_x, 10, 0, 0, &rules)
            .unwrap();

        sim.substrate
            .entities
            .get_mut(target)
            .unwrap()
            .mission
            .set_current_for_test(
                crate::sim::mission::MissionId::from_known(MissionType::Sleep),
                0,
            );
        let cleg = sim
            .spawn_object_at_height("CLEG", "Americans", 10, 10, 0, 0, &rules)
            .unwrap();
        let owner = sim.intern("Americans");
        let command = CommandEnvelope::new(
            owner,
            1,
            Command::Attack {
                attacker_id: cleg,
                target_id: target,
            },
        );
        let mut warped = false;
        let mut frozen = false;
        let mut completed = false;
        let mut stop = None;
        let mut stop_issued = false;
        let original_health = sim.substrate.entities.get(target).unwrap().health.current();
        for frame in 0..2200 {
            let pending = stop.take();
            let commands = if frame == 0 {
                std::slice::from_ref(&command)
            } else {
                pending.as_slice()
            };
            sim.advance_tick(commands, Some(&rules), Some(&grid), None, 33);
            let actor = sim.substrate.entities.get(cleg).unwrap();
            warped |= actor.is_warping_in();
            if actor.temporal.warp_target() == Some(target) {
                assert!(!actor.is_warping_in(), "cannot fire before recovery");
                assert_ne!(
                    (actor.position.rx(), actor.position.ry()),
                    (target_x, 10),
                    "approach must choose a firing position, not the occupied target cell"
                );
                frozen = true;
                if stop_after_freeze && !stop_issued {
                    stop = Some(CommandEnvelope::new(
                        owner,
                        sim.session.tick() + 1,
                        Command::Stop { entity_id: cleg },
                    ));
                    stop_issued = true;
                }
            }
            if stop_issued && !actor.temporal.is_warping_someone() {
                let victim = sim.substrate.entities.get(target).unwrap();
                assert!(victim.lifecycle.object_alive());
                assert!(!victim.ai_frozen());
                assert_eq!(victim.health.current(), original_health);
                assert!(actor.attack_target.target().is_none());
                completed = true;
                break;
            }
            if sim
                .substrate
                .entities
                .get(target)
                .is_none_or(|t| !t.lifecycle.object_alive())
            {
                assert!(
                    !actor.temporal.is_warping_someone(),
                    "erase detaches the beam"
                );
                completed = true;
                break;
            }
        }
        assert_eq!(
            warped,
            target_x == 25,
            "{target_type}: only distant Attack needs teleport"
        );
        assert!(
            frozen,
            "{target_type}: Attack retains its target and freezes it after recovery"
        );
        assert!(
            completed,
            "{target_type}: erasure or Stop must clean up the beam"
        );
    }
}

#[test]
fn retail_balloons_take_their_target_with_vertical_weapons() {
    use crate::sim::combat::combat_weapon::{primary_for_tier, secondary_for_tier};
    use crate::sim::combat::veterancy::RANK_ELITE_U16;
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
        return;
    };
    let zep = rules.object("ZEP").unwrap();
    let disk = rules.object("DISK").unwrap();
    assert!(zep.balloon_hover && disk.balloon_hover);
    for (weapon, vertical) in [
        (primary_for_tier(zep, 0), true),
        (primary_for_tier(zep, RANK_ELITE_U16), true),
        (primary_for_tier(disk, 0), false),
        (secondary_for_tier(disk, 0), true),
    ] {
        let weapon = rules.weapon(weapon.unwrap()).unwrap();
        assert_eq!(
            balloon_hover_destination(Some(weapon), TargetKind::Entity(7), &rules),
            vertical.then_some(NavTargetRef::object(7)),
            "{}",
            weapon.id
        );
    }
}

fn tank_rules() -> RuleSet {
    RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[VehicleTypes]\n0=TANK\n\
         [TANK]\nStrength=300\nArmor=heavy\nSpeed=6\nSight=10\nPrimary=TankGun\n\
         Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
         [TankGun]\nDamage=10\nROF=20\nRange=4\nProjectile=InvisibleAll\nWarhead=HITWH\n\
         [InvisibleAll]\nInviso=yes\nAA=yes\nAG=yes\n\
         [HITWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("tank rules")
}

fn stamp_destroyable_cliff(sim: &mut Simulation) {
    let terrain = sim.resolved_terrain.as_mut().unwrap();
    terrain.test_install_destroyable_cliff_catalog(100);
    for row in 0..4u8 {
        for column in 0..6u8 {
            let sub_tile = row * 6 + column;
            if [0, 5, 18, 23].contains(&sub_tile) {
                continue;
            }
            let cell = terrain
                .cell_mut_for_test(8 + u16::from(column), 9 + u16::from(row))
                .unwrap();
            cell.final_tile_index = 100;
            cell.final_sub_tile = sub_tile;
        }
    }
}

#[test]
fn the_destroyable_cliff_redirect_takes_the_nearest_imaged_cell() {
    let mut sim = Simulation::new();
    sim.install_resolved_terrain_for_new_map(crate::map::resolved_terrain::test_flat_ground_grid(
        32,
    ));
    sim.set_playfield_bounds_for_test(Some(crate::sim::arena_fixture::OPEN_PLAYFIELD));
    stamp_destroyable_cliff(&mut sim);

    for (target, own, nearest) in [
        ((10, 10), (4, 8), (8, 10)),
        ((12, 11), (14, 8), (12, 9)),
        ((20, 20), (4, 8), (20, 20)),
    ] {
        assert_eq!(
            destroyable_cliff_nearest_cell(
                sim.playfield_bounds(),
                sim.resolved_terrain.as_ref(),
                target,
                own
            ),
            nearest,
            "{target:?} from {own:?}"
        );
    }
}

#[test]
fn approach_retargets_a_destroyable_cliff_cell_to_its_nearest_imaged_cell() {
    let rules = tank_rules();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x4D5ABE);
    stamp_destroyable_cliff(&mut sim);
    let tank = sim
        .spawn_object_at_height("TANK", "Americans", 2, 8, 0, 0, &rules)
        .expect("tank spawns");
    sim.substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .attack_target
        .set_for_test(Some(combat::TargetKind::Cell(10, 10)));

    sim.approach_target(tank, &rules, None, &mut FrameEffects::default());

    let tank = sim.substrate.entities.get(tank).unwrap();
    assert_eq!(tank.attack_target.target(), Some(TargetKind::Cell(8, 10)));
    assert!(
        matches!(tank.navigation.nav_com(), Some(NavTargetRef::Cell { .. })),
        "{:?}",
        tank.navigation.nav_com()
    );
}

#[test]
fn approach_takes_the_first_queued_destination_of_any_kind() {
    let rules = tank_rules();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x4D5A4D);
    let spawn = |sim: &mut Simulation, owner: &str, rx: u16| {
        sim.spawn_object_at_height("TANK", owner, rx, 10, 0, 0, &rules)
            .expect("tank spawns")
    };
    let tank = spawn(&mut sim, "Americans", 4);
    let enemy = spawn(&mut sim, "Russians", 20);
    let escort = spawn(&mut sim, "Americans", 8);
    let queued = [NavTargetRef::object(escort), NavTargetRef::cell(5, 5)];
    let actor = sim.substrate.entities.get_mut(tank).unwrap();
    actor
        .attack_target
        .set_for_test(Some(combat::TargetKind::Entity(enemy)));
    actor.navigation.set_nav_queue_for_test(queued.to_vec());

    let answer = sim
        .approach_foot_target(tank, &rules, None, &mut FrameEffects::default())
        .unwrap();

    let actor = sim.substrate.entities.get(tank).unwrap();
    assert_eq!(answer, Some(queued[0]));
    assert_eq!(actor.navigation.nav_com(), Some(queued[0]));
    assert_eq!(actor.navigation.nav_queue(), &queued[1..]);
}
