use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::house_state::HouseState;
use crate::sim::world::intern_rule_type_ids;

const OWNER: &str = "Americans";
const REVEAL: &str = "RevealSpecial";

fn rules() -> RuleSet {
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
        [BuildingTypes]\n0=SILO\n1=LAB\n2=NUKES\n3=RADAR\n\
        [SILO]\nStrength=1000\nSuperWeapon=RevealSpecial\nSuperWeaponPerBuilding=yes\n\
        [LAB]\nStrength=1000\nSuperWeapon=RevealSpecial\n\
        [RADAR]\nStrength=1000\nRadar=yes\n\
        [NUKES]\nStrength=1000\nNukeSilo=yes\nSuperWeapon=NukeSpecial\nSuperWeaponPerBuilding=yes\n\
        [SuperWeaponTypes]\n0=RevealSpecial\n1=NukeSpecial\n\
        [RevealSpecial]\nType=PsychicReveal\nRechargeTime=1\nIsPowered=no\n\
        [NukeSpecial]\nType=MultiMissile\nRechargeTime=1\nIsPowered=no\nShowTimer=yes\n",
    );
    let art = IniFile::from_str(
        "[SILO]\nFoundation=1x1\n[LAB]\nFoundation=1x1\n[NUKES]\nFoundation=1x1\n\
         [RADAR]\nFoundation=1x1\n",
    );
    RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap()
}

fn world(rules: &RuleSet) -> Simulation {
    let mut sim = Simulation::with_seed(23);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    let owner = sim.interner.intern(OWNER);
    sim.houses
        .register(HouseState::new(owner, 0, None, true, 2000, 10));
    construct_house_supers(
        &mut sim.interner,
        &mut sim.native_unique_ids,
        &mut sim.super_weapons,
        sim.session.binary_frame(),
        rules,
        owner,
        false,
    );
    sim.session.game_options_mut_for_test().super_weapons = true;
    *sim.resolved_terrain = Some(crate::map::resolved_terrain::test_grid(32, 32, |x, y| {
        super::cell_receiver_tests::test_terrain_cell(x, y)
    }));
    sim.set_playfield_bounds_for_test(Some(super::cell_receiver_tests::test_playfield_bounds()));
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    sim
}

fn build(sim: &mut Simulation, rules: &RuleSet, name: &str, x: u16) -> u64 {
    let id = sim
        .spawn_object_at_height(name, OWNER, x, 10, 0, 0, rules)
        .unwrap();
    let owner = sim.interner.get(OWNER).unwrap();
    sim.recheck_house_tech_tree(owner, rules, &mut Default::default());
    id
}

fn super_of<'a>(sim: &'a Simulation, name: &str) -> &'a SuperWeaponInstance {
    &sim.super_weapons[&sim.interner.get(OWNER).unwrap()][&sim.interner.get(name).unwrap()]
}

fn super_of_mut<'a>(sim: &'a mut Simulation, name: &str) -> &'a mut SuperWeaponInstance {
    let owner = sim.interner.get(OWNER).unwrap();
    let id = sim.interner.get(name).unwrap();
    sim.super_weapons
        .map_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .get_mut(&id)
        .unwrap()
}

fn recharge(rules: &RuleSet) -> i32 {
    rules.super_weapon(REVEAL).unwrap().recharge_time_frames
}

fn remove(sim: &mut Simulation, rules: &RuleSet, id: u64) {
    sim.techno_limbo_with_rules(id, rules);
    let owner = sim.interner.get(OWNER).unwrap();
    sim.recheck_house_tech_tree(owner, rules, &mut Default::default());
}

fn animated_rules() -> RuleSet {
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
        [BuildingTypes]\n0=SILO\n\
        [SILO]\nStrength=1000\nSuperWeapon=RevealSpecial\nSuperWeaponPerBuilding=yes\n\
        ChargedAnimTime=0.05\n\
        [SuperWeaponTypes]\n0=RevealSpecial\n\
        [RevealSpecial]\nType=PsychicReveal\nRechargeTime=900\nIsPowered=no\n\
        [Animations]\n0=CHARGE\n1=OPENING\n2=OPEN\n3=CLOSING\n",
    );
    let art = IniFile::from_str(
        "[SILO]\nFoundation=1x1\nSuperAnim=CHARGE\nSuperAnimTwo=OPENING\n\
         SuperAnimThree=OPEN\nSuperAnimFour=CLOSING\n\
         [CHARGE]\nEnd=1\n[OPENING]\nEnd=1\n[OPEN]\nEnd=1\n[CLOSING]\nEnd=1\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();

    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    for name in ["CHARGE", "OPENING", "OPEN", "CLOSING"] {
        rules.bind_anim_frame_count_for_test(name, 1);
    }
    rules
}

fn reveal(sim: &Simulation) -> &SuperWeaponInstance {
    super_of(sim, REVEAL)
}

fn fire(sim: &mut Simulation, rules: &RuleSet, name: &str, cell: (u16, u16)) -> bool {
    let owner = sim.interner.get(OWNER).unwrap();
    let id = sim.interner.get(name).unwrap();
    sim.fire_super_weapon(
        rules,
        owner,
        id,
        cell,
        None,
        &mut FrameEffects::default(),
        false,
    )
}

fn tick(sim: &mut Simulation, rules: &RuleSet, frame: u32) {
    sim.session.set_binary_frame_for_test(frame);
    let owner = sim.interner.get(OWNER).unwrap();
    tick_house_superweapon_instances(sim, rules, owner, &mut Default::default());
}

#[test]
fn a_second_silo_charges_its_own_shot_and_a_lab_without_the_key_does_not() {
    let rules = rules();
    let mut sim = world(&rules);
    let first = build(&mut sim, &rules, "SILO", 10);
    let second = build(&mut sim, &rules, "SILO", 12);
    build(&mut sim, &rules, "LAB", 14);
    let recharge = rules.super_weapon(REVEAL).unwrap().recharge_time_frames;
    assert!(reveal(&sim).is_active());

    assert_eq!(reveal(&sim).charge_owner, Some(first));
    assert_eq!(
        reveal(&sim).building_charges,
        [BuildingCharge {
            building: second,
            left: recharge
        }]
    );
    assert_eq!(
        reveal(&sim).building_charge_remaining(first, 0),
        Some(recharge)
    );
    assert_eq!(
        reveal(&sim).building_charge_remaining(second, 0),
        Some(recharge)
    );
    for frame in 1..=recharge as u32 {
        tick(&mut sim, &rules, frame);
    }
    assert!(reveal(&sim).is_ready());
    assert_eq!(reveal(&sim).ready_shots(), 2);

    assert!(fire(&mut sim, &rules, REVEAL, (15, 15)));

    assert_eq!(reveal(&sim).charge_owner, Some(second));
    assert_eq!(
        reveal(&sim).building_charges,
        [BuildingCharge {
            building: first,
            left: recharge
        }]
    );
    tick(&mut sim, &rules, recharge as u32 + 1);
    assert!(reveal(&sim).is_ready());
    assert_eq!(reveal(&sim).ready_shots(), 1);
}

#[test]
fn a_lost_building_takes_its_own_charge_with_it() {
    let rules = rules();
    let mut sim = world(&rules);
    let first = build(&mut sim, &rules, "SILO", 10);
    let second = build(&mut sim, &rules, "SILO", 12);
    let third = build(&mut sim, &rules, "SILO", 14);
    let frame = recharge(&rules);

    assert_eq!(reveal(&sim).charge_owner, Some(first));
    assert_eq!(
        reveal(&sim).building_charge_remaining(third, 0),
        Some(frame)
    );

    remove(&mut sim, &rules, second);
    assert_eq!(reveal(&sim).charge_owner, Some(first));
    assert_eq!(reveal(&sim).building_charge_remaining(second, 0), None);
    assert_eq!(
        reveal(&sim).building_charge_remaining(third, 0),
        Some(frame)
    );

    remove(&mut sim, &rules, first);
    assert_eq!(reveal(&sim).charge_owner, Some(third));
    assert_eq!(
        reveal(&sim).building_charge_remaining(third, 0),
        Some(frame)
    );
}

fn anim_slots(sim: &Simulation, id: u64) -> (bool, bool) {
    let entity = sim.substrate.entities.get(id).unwrap();
    (
        entity.building_art.anim_slots()[14].is_some(),
        entity.building_art.anim_slots()[16].is_some(),
    )
}

#[test]
fn each_silo_closes_and_opens_on_its_own_charge() {
    let rules = animated_rules();
    let mut sim = world(&rules);
    let first = build(&mut sim, &rules, "SILO", 10);
    let second = build(&mut sim, &rules, "SILO", 12);

    for id in [first, second] {
        super_of_mut(&mut sim, REVEAL).set_building_charge_left_for_test(id, 10, 0);
        assert_eq!(
            super_of(&sim, REVEAL).building_charge_remaining(id, 0),
            Some(10),
            "own charge for {id}"
        );
        sim.open_super_weapon_anims(id, false, false, &rules);
        assert_eq!(anim_slots(&sim, id), (false, true), "opened {id}");
    }

    super_of_mut(&mut sim, REVEAL).set_building_charge_left_for_test(first, 900, 0);
    sim.update_super_weapon_anims(first, &rules);
    sim.update_super_weapon_anims(second, &rules);
    assert_eq!(
        anim_slots(&sim, first),
        (false, false),
        "the fired silo closes"
    );
    assert_eq!(
        anim_slots(&sim, second),
        (false, true),
        "the other silo stays open"
    );
}

#[test]
fn each_building_reports_the_lines_it_draws() {
    let rules = rules();
    let mut sim = world(&rules);
    let first = build(&mut sim, &rules, "SILO", 10);
    let second = build(&mut sim, &rules, "SILO", 12);
    let lab = build(&mut sim, &rules, "LAB", 14);
    super_of_mut(&mut sim, REVEAL).set_building_charge_left_for_test(first, 30, 0);
    super_of_mut(&mut sim, REVEAL).set_building_charge_left_for_test(second, 7, 0);
    let reveal = sim.interner.get(REVEAL).unwrap();
    let lines =
        |sim: &Simulation, id| crate::sim::superweapon::building_super_charges(sim, &rules, id);
    assert_eq!(
        lines(&sim, first),
        [SuperChargeLine {
            super_id: reveal,
            left: 30,
            own: true
        }]
    );
    assert_eq!(
        lines(&sim, second),
        [SuperChargeLine {
            super_id: reveal,
            left: 7,
            own: true
        }]
    );

    assert_eq!(
        lines(&sim, lab),
        [SuperChargeLine {
            super_id: reveal,
            left: 30,
            own: false
        }]
    );

    let radar = build(&mut sim, &rules, "RADAR", 16);
    assert!(lines(&sim, radar).is_empty());

    super_of_mut(&mut sim, REVEAL).set_is_active_for_test(false);
    assert_eq!(
        lines(&sim, second),
        [SuperChargeLine {
            super_id: reveal,
            left: 7,
            own: true
        }]
    );
}

#[test]
fn a_reset_such_as_a_spy_costs_one_charged_shot_not_all() {
    let rules = rules();
    let mut sim = world(&rules);
    build(&mut sim, &rules, "SILO", 10);
    build(&mut sim, &rules, "SILO", 12);
    let recharge = rules.super_weapon(REVEAL).unwrap().recharge_time_frames;
    for frame in 1..=recharge as u32 {
        tick(&mut sim, &rules, frame);
    }
    let owner = sim.interner.get(OWNER).unwrap();
    reset_super(
        &sim.interner,
        &sim.session,
        &mut sim.substrate,
        &mut sim.sound_events,
        &mut sim.super_weapons,
        &rules,
        owner,
        REVEAL,
    );
    tick(&mut sim, &rules, recharge as u32 + 1);
    assert!(reveal(&sim).is_ready());
    assert_eq!(reveal(&sim).ready_shots(), 1);
}

#[test]
fn two_quick_nukes_leave_from_two_silos_each_with_its_own_target() {
    let rules = rules();
    let mut sim = world(&rules);
    build(&mut sim, &rules, "NUKES", 10);
    build(&mut sim, &rules, "NUKES", 12);
    let recharge = rules
        .super_weapon("NukeSpecial")
        .unwrap()
        .recharge_time_frames;
    for frame in 1..=recharge as u32 {
        tick(&mut sim, &rules, frame);
    }
    assert!(fire(&mut sim, &rules, "NukeSpecial", (15, 15)));
    tick(&mut sim, &rules, recharge as u32 + 1);
    assert!(super_of(&sim, "NukeSpecial").is_ready());
    assert!(fire(&mut sim, &rules, "NukeSpecial", (20, 20)));
    let owner = sim.interner.get(OWNER).unwrap();
    let mut targets: Vec<_> = sim
        .houses
        .get(&owner)
        .unwrap()
        .base_projection()
        .buildings()
        .iter()
        .filter_map(|&id| {
            sim.substrate
                .entities
                .get(id)?
                .mission_leaf
                .as_building()?
                .own_nuke_target()
        })
        .collect();
    targets.sort();
    assert_eq!(targets, [(15, 15), (20, 20)]);
}

#[test]
fn the_next_missile_leaves_the_silo_that_holds_the_ready_charge() {
    let rules = rules();
    let mut sim = world(&rules);
    let first = build(&mut sim, &rules, "NUKES", 10);
    let second = build(&mut sim, &rules, "NUKES", 12);
    build(&mut sim, &rules, "NUKES", 14);
    let owner = sim.interner.get(OWNER).unwrap();
    let sw = rules.super_weapon("NukeSpecial").unwrap();
    let sw_type = sim.interner.get("NukeSpecial").unwrap();
    let silo_type = sim.interner.get("NUKES").unwrap();

    assert_eq!(super_of(&sim, "NukeSpecial").charge_owner(), Some(first));
    assert_eq!(
        super::nuke::find_charged_silo(
            &sim.substrate.entities,
            &sim.houses,
            &sim.super_weapons,
            sim.session.binary_frame(),
            owner,
            sw_type,
            silo_type
        ),
        Some(first)
    );

    super_of_mut(&mut sim, "NukeSpecial").set_is_ready_for_test(false);
    assert!(super_of_mut(&mut sim, "NukeSpecial").stop_preclick(sw, 100));
    assert_eq!(super_of(&sim, "NukeSpecial").charge_owner(), Some(second));

    assert_eq!(
        super::nuke::find_idle_silo(&sim.substrate.entities, &sim.houses, owner, silo_type),
        Some(first)
    );
    assert_eq!(
        super::nuke::find_charged_silo(
            &sim.substrate.entities,
            &sim.houses,
            &sim.super_weapons,
            sim.session.binary_frame(),
            owner,
            sw_type,
            silo_type
        ),
        Some(second)
    );
}

#[test]
fn a_silo_reports_its_line_on_every_tick() {
    let rules = rules();
    let mut sim = world(&rules);
    let silo = build(&mut sim, &rules, "NUKES", 10);
    for frame in 1..=900u32 {
        tick(&mut sim, &rules, frame);
        let lines = crate::sim::superweapon::building_super_charges(&sim, &rules, silo);
        assert_eq!(lines.len(), 1, "frame {frame}: {lines:?}");
        assert!(lines[0].left >= 0, "frame {frame}: {}", lines[0].left);
        assert!(lines[0].own, "frame {frame}: a silo charges its own shot");
    }
}

#[test]
fn an_enemy_draws_only_the_lines_its_timer_list_draws() {
    let rules = rules();
    let mut sim = world(&rules);

    let enemy = sim.interner.intern("SOVIETS");
    sim.houses
        .register(HouseState::new(enemy, 1, None, false, 2000, 10));
    construct_house_supers(
        &mut sim.interner,
        &mut sim.native_unique_ids,
        &mut sim.super_weapons,
        sim.session.binary_frame(),
        &rules,
        enemy,
        false,
    );

    let nuke = sim.interner.get("NukeSpecial").unwrap();
    sim.super_weapons
        .map_mut_for_test()
        .get_mut(&enemy)
        .unwrap()
        .get_mut(&nuke)
        .unwrap()
        .timer_place = Some(1);
    let player = sim.interner.get(OWNER).unwrap();
    sim.session.set_current_house_for_test(Some(player));
    let lines = |sim: &Simulation, id: u64| {
        crate::sim::superweapon::building_super_charges(sim, &rules, id)
    };

    let enemy_silo = sim
        .spawn_object_at_height("SILO", "SOVIETS", 14, 10, 0, 0, &rules)
        .unwrap();
    sim.recheck_house_tech_tree(enemy, &rules, &mut Default::default());
    assert!(lines(&sim, enemy_silo).is_empty());

    let enemy_nukes = sim
        .spawn_object_at_height("NUKES", "SOVIETS", 16, 10, 0, 0, &rules)
        .unwrap();
    sim.recheck_house_tech_tree(enemy, &rules, &mut Default::default());
    let nuke_lines = lines(&sim, enemy_nukes);
    assert_eq!(nuke_lines.len(), 1, "{nuke_lines:?}");
    assert_eq!(nuke_lines[0].super_id, nuke);

    let own_silo = build(&mut sim, &rules, "SILO", 10);
    assert_eq!(lines(&sim, own_silo).len(), 1);

    let friend = sim.interner.intern("ALLIES");
    sim.houses
        .register(HouseState::new(friend, 2, None, false, 2000, 10));
    construct_house_supers(
        &mut sim.interner,
        &mut sim.native_unique_ids,
        &mut sim.super_weapons,
        sim.session.binary_frame(),
        &rules,
        friend,
        false,
    );
    sim.house_alliances_mut_for_test()
        .entry(crate::map::houses::normalize_house_name("Americans"))
        .or_default()
        .insert(crate::map::houses::normalize_house_name("ALLIES"));
    let friend_silo = sim
        .spawn_object_at_height("SILO", "ALLIES", 18, 10, 0, 0, &rules)
        .unwrap();
    sim.recheck_house_tech_tree(friend, &rules, &mut Default::default());
    assert_eq!(lines(&sim, friend_silo).len(), 1);
}
