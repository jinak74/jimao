use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::sound_ini::SoundRegistry;
use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags};
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::pathfinding::PathGrid;
use crate::sim::rng::SimRng;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::path_grid_snapshot;
use crate::sim::world::selection_voice_request;
use crate::sim::world::techno_is_active;
use crate::sim::world::techno_player_controllable;

fn int(value: &serde_json::Value) -> i32 {
    value.as_i64().expect("integer") as i32
}

fn spark_rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[CombatDamage]\nDefaultSparkSystem=SparkSys\n[ParticleSystems]\n0=SparkSys\n\
         [SparkSys]\nBehavesLike=Spark\nHoldsWhat=Spark\nLifetime=5\n\
         [Particles]\n0=Spark\n[Spark]\nBehavesLike=Spark\n",
    ))
    .unwrap()
}

fn retail_rules() -> Option<RuleSet> {
    let rules_ini = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini")?;
    let sounds = SoundRegistry::from_ini(&crate::rules::retail_ini_fixture::retail_ini(
        "soundmd.ini",
    )?);
    let mut rules = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()?;
    rules.bind_type_sound_references(&rules_ini, &sounds);
    Some(rules)
}

#[test]
fn retail_rules_read_the_robot_keys() {
    let plain_ini = IniFile::from_str("[VehicleTypes]\n0=PLAIN\n[PLAIN]\nStrength=1\n");
    let mut plain = RuleSet::from_ini(&plain_ini).unwrap();
    plain.bind_type_sound_references(&plain_ini, &SoundRegistry::from_ini(&IniFile::from_str("")));
    let object = plain.object("PLAIN").unwrap();
    assert_eq!(object.powers_unit, None);
    assert!(!object.powered_unit);
    assert!(object.voice_select_deactivated.is_empty());
    assert_eq!(
        (&object.activate_sound, &object.deactivate_sound),
        (&None, &None)
    );

    let Some(rules) = retail_rules() else {
        return;
    };
    assert_eq!(
        rules.object("GAROBO").unwrap().powers_unit.as_deref(),
        Some("ROBO")
    );
    let robo = rules.object("ROBO").unwrap();
    assert!(robo.powered_unit);
    assert_eq!(
        robo.voice_select_deactivated,
        ["RobotTankSelectDeactivated"]
    );
    assert_eq!(robo.activate_sound.as_deref(), Some("RobotTankOnline"));
    assert_eq!(robo.deactivate_sound.as_deref(), Some("RobotTankOffline"));
    let named = |keep: fn(&crate::rules::object_type::ObjectType) -> bool| {
        rules
            .all_objects()
            .filter(|object| keep(object))
            .map(|object| object.id.as_str())
            .collect::<Vec<_>>()
    };
    assert_eq!(named(|object| object.powers_unit.is_some()), ["GAROBO"]);
    assert_eq!(named(|object| object.powered_unit), ["ROBO"]);
    assert_eq!(
        rules.combat_damage.default_spark_system.as_deref(),
        Some("SparkSys")
    );
}

fn arena(rules: &RuleSet) -> (Simulation, PathGrid) {
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x0050_E0E0);

    let (width, height) = {
        let terrain = sim.resolved_terrain.as_ref().expect("arena terrain");
        (terrain.width(), terrain.height())
    };
    *sim.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(width, height));
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.session
        .set_current_house_for_test(sim.interner.get("Americans"));
    let grid = path_grid_snapshot(&sim.path_grid)
        .map(|grid| (*grid).clone())
        .unwrap();
    (sim, grid)
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, rx: u16, ry: u16) -> u64 {
    sim.spawn_object_at_height(kind, owner, rx, ry, 0, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

fn run_until(
    sim: &mut Simulation,
    rules: &RuleSet,
    grid: &PathGrid,
    frames: u32,
    events: &mut Vec<SimSoundEvent>,
    mut done: impl FnMut(&Simulation) -> bool,
) -> bool {
    for _ in 0..frames {
        let commands = sim.take_due_commands();
        sim.advance_tick(&commands, Some(rules), Some(grid), None, 33);
        events.extend(sim.sound_events.take_for_test());
        if done(sim) {
            return true;
        }
    }
    false
}

fn offline(sim: &Simulation, id: u64) -> bool {
    sim.substrate
        .entities
        .get(id)
        .unwrap()
        .deactivated
        .is_offline()
}

fn sounds(rules: &RuleSet, events: &[SimSoundEvent], name: &str) -> usize {
    events
        .iter()
        .filter(|event| matches!(event, SimSoundEvent::VocAt { sound_id, .. } if sound_id.name_in(rules) == name))
        .count()
}

fn lines(events: &[SimSoundEvent], house: InternedId, line: &str) -> usize {
    events
        .iter()
        .filter(|event| {
            matches!(event, SimSoundEvent::HouseEva { owner, event } if *owner == house && *event == line)
        })
        .count()
}

fn destroy(sim: &mut Simulation, rules: &RuleSet, id: u64) {
    let health = sim.substrate.entities.get(id).unwrap().health.current();
    let c4 = sim.interner.intern(&rules.bridge_warheads.c4_name);
    let hit = EntityDamageEvent::direct_receiver(
        id,
        health,
        0,
        RAD_NO_ATTACKER,
        None,
        c4,
        ReceiverCallFlags {
            ignore_defenses: true,
            arg6: true,
        },
    );
    sim.commit_direct_damage_receiver(rules, None, hit, &mut FrameEffects::default());
    assert!(
        sim.substrate
            .entities
            .get(id)
            .is_none_or(|entity| entity.death.is_dying())
    );
}

fn cell(sim: &Simulation, id: u64) -> (u16, u16) {
    let entity = sim.substrate.entities.get(id).unwrap();
    (entity.position.rx(), entity.position.ry())
}

fn height(sim: &Simulation, id: u64) -> i32 {
    crate::sim::movement::air_movement::current_fly_height(
        sim.substrate.entities.get(id).unwrap(),
        sim.resolved_terrain.as_ref(),
    )
}

fn order_move(sim: &mut Simulation, id: u64, target: (u16, u16)) {
    let americans = sim.interner.get("Americans").unwrap();
    sim.queue_command(CommandEnvelope::new(
        americans,
        sim.session.tick() + 1,
        Command::Move {
            entity_id: id,
            target_rx: target.0,
            target_ry: target.1,
        },
    ));
}

#[test]
fn losing_and_regaining_the_last_powered_center_switches_robot_tanks() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let (mut sim, grid) = arena(&rules);
    let americans = sim.interner.get("Americans").unwrap();
    let russians = sim.interner.get("Russians").unwrap();
    let plant = spawn(&mut sim, &rules, "GAPOWR", "Americans", 3, 3);
    spawn(&mut sim, &rules, "GAROBO", "Americans", 8, 3);
    spawn(&mut sim, &rules, "GAPOWR", "Russians", 3, 26);
    spawn(&mut sim, &rules, "GAROBO", "Russians", 8, 26);
    let tanks = [
        spawn(&mut sim, &rules, "ROBO", "Americans", 12, 14),
        spawn(&mut sim, &rules, "ROBO", "Americans", 15, 14),
    ];
    let grizzly = spawn(&mut sim, &rules, "MTNK", "Americans", 18, 14);
    let rival = spawn(&mut sim, &rules, "ROBO", "Russians", 22, 24);
    let mut events = Vec::new();
    assert!(run_until(
        &mut sim,
        &rules,
        &grid,
        300,
        &mut events,
        |sim| {
            has_powered_center(&sim.houses, americans) && has_powered_center(&sim.houses, russians)
        }
    ));
    assert_eq!(lines(&events, americans, EVA_ROBOT_TANKS_BACK_ONLINE), 1);
    assert_eq!(lines(&events, russians, EVA_ROBOT_TANKS_BACK_ONLINE), 1);
    assert_eq!(sounds(&rules, &events, "RobotTankOnline"), 0);
    sim.substrate
        .entities
        .get_mut(tanks[0])
        .unwrap()
        .seldom
        .selection
        .set_selected_for_test(true);

    events.clear();
    destroy(&mut sim, &rules, plant);
    assert!(run_until(
        &mut sim,
        &rules,
        &grid,
        300,
        &mut events,
        |sim| { tanks.iter().all(|&id| offline(sim, id)) }
    ));
    assert!(!has_powered_center(&sim.houses, americans));
    assert_eq!(lines(&events, americans, EVA_ROBOT_TANKS_OFFLINE), 1);
    assert_eq!(sounds(&rules, &events, "RobotTankOffline"), 2);
    let guard = MissionId::from_known(MissionType::Guard);
    for id in tanks {
        let tank = sim.substrate.entities.get(id).unwrap();
        assert!(!tank.seldom.selection.is_selected());
        assert!([tank.mission.current(), tank.mission.queued()].contains(&guard));
        assert!(!techno_player_controllable(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            id,
            &rules
        ));
        assert!(!techno_is_active(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            id,
            &rules
        ));
    }
    assert!(!offline(&sim, grizzly) && !offline(&sim, rival));
    assert!(techno_player_controllable(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        grizzly,
        &rules
    ));
    assert!(techno_is_active(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        grizzly,
        &rules
    ));
    assert_eq!(
        selection_voice_request(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &mut sim.main_rng,
            &sim.houses,
            &rules,
            tanks[0],
            true
        ),
        Some("RobotTankSelectDeactivated")
    );

    let spark = rules.ps_type_id_by_name("SparkSys").unwrap();
    let mut sparks = std::collections::BTreeSet::new();
    run_until(&mut sim, &rules, &grid, 30, &mut events, |sim| {
        sparks.extend(
            sim.particle_systems()
                .iter()
                .filter(|(_, system)| system.type_id() == spark)
                .map(|(&id, _)| id),
        );
        false
    });
    assert_eq!(sparks.len(), 2, "one system per offline tank in 30 frames");

    events.clear();
    spawn(&mut sim, &rules, "GAPOWR", "Americans", 3, 8);
    assert!(run_until(
        &mut sim,
        &rules,
        &grid,
        300,
        &mut events,
        |sim| { tanks.iter().all(|&id| !offline(sim, id)) }
    ));
    assert!(has_powered_center(&sim.houses, americans));
    assert_eq!(lines(&events, americans, EVA_ROBOT_TANKS_BACK_ONLINE), 1);
    assert_eq!(sounds(&rules, &events, "RobotTankOnline"), 2);
    assert!(techno_player_controllable(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        tanks[0],
        &rules
    ));
}

#[test]
fn destroying_the_center_switches_its_robot_tanks_off() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let (mut sim, grid) = arena(&rules);
    let americans = sim.interner.get("Americans").unwrap();
    spawn(&mut sim, &rules, "GAPOWR", "Americans", 3, 3);
    let center = spawn(&mut sim, &rules, "GAROBO", "Americans", 8, 3);
    let tanks = [
        spawn(&mut sim, &rules, "ROBO", "Americans", 12, 14),
        spawn(&mut sim, &rules, "ROBO", "Americans", 15, 14),
    ];
    let mut events = Vec::new();
    assert!(run_until(
        &mut sim,
        &rules,
        &grid,
        300,
        &mut events,
        |sim| has_powered_center(&sim.houses, americans)
    ));

    events.clear();
    destroy(&mut sim, &rules, center);
    events.extend(sim.sound_events.take_for_test());
    assert!(tanks.iter().all(|&id| offline(&sim, id)));
    assert!(!has_powered_center(&sim.houses, americans));
    assert_eq!(lines(&events, americans, EVA_ROBOT_TANKS_OFFLINE), 1);
    assert_eq!(sounds(&rules, &events, "RobotTankOffline"), 2);
}

#[test]
fn a_captured_center_counts_for_its_captor_only_at_its_next_edge() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let (mut sim, grid) = arena(&rules);
    let americans = sim.interner.get("Americans").unwrap();
    let russians = sim.interner.get("Russians").unwrap();
    spawn(&mut sim, &rules, "GAPOWR", "Americans", 3, 3);
    let center = spawn(&mut sim, &rules, "GAROBO", "Americans", 8, 3);
    let tanks = [
        spawn(&mut sim, &rules, "ROBO", "Americans", 12, 14),
        spawn(&mut sim, &rules, "ROBO", "Americans", 15, 14),
    ];
    let plant = spawn(&mut sim, &rules, "GAPOWR", "Russians", 3, 26);
    let rival = spawn(&mut sim, &rules, "ROBO", "Russians", 22, 24);
    let mut events = Vec::new();
    assert!(run_until(
        &mut sim,
        &rules,
        &grid,
        300,
        &mut events,
        |sim| has_powered_center(&sim.houses, americans)
    ));

    events.clear();
    sim.change_owner_with_rules(center, russians, &rules, None, &mut FrameEffects::default());
    events.extend(sim.sound_events.take_for_test());
    assert!(tanks.iter().all(|&id| offline(&sim, id)));
    assert!(!has_powered_center(&sim.houses, americans));
    assert_eq!(lines(&events, americans, EVA_ROBOT_TANKS_OFFLINE), 1);
    assert_eq!(sounds(&rules, &events, "RobotTankOffline"), 2);

    run_until(&mut sim, &rules, &grid, 60, &mut events, |_| false);
    assert!(!has_powered_center(&sim.houses, russians));

    let working = |sim: &Simulation| {
        sim.substrate
            .entities
            .get(center)
            .unwrap()
            .building
            .building_last_operational
            .is_operational()
    };
    destroy(&mut sim, &rules, plant);
    assert!(run_until(
        &mut sim,
        &rules,
        &grid,
        300,
        &mut events,
        |sim| !working(sim)
    ));
    assert!(!has_powered_center(&sim.houses, russians));

    let rival_was_offline = offline(&sim, rival);
    events.clear();
    spawn(&mut sim, &rules, "GAPOWR", "Russians", 14, 26);
    assert!(run_until(
        &mut sim,
        &rules,
        &grid,
        300,
        &mut events,
        |sim| has_powered_center(&sim.houses, russians)
    ));
    assert!(working(&sim));
    assert_eq!(lines(&events, russians, EVA_ROBOT_TANKS_BACK_ONLINE), 1);
    assert_eq!(
        sounds(&rules, &events, "RobotTankOnline"),
        usize::from(rival_was_offline)
    );
    assert!(!offline(&sim, rival));
    assert!(tanks.iter().all(|&id| offline(&sim, id)));
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_robot_tank_without_a_powered_center_goes_offline_when_it_moves() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let (mut sim, grid) = arena(&rules);
    let americans = sim.interner.get("Americans").unwrap();

    spawn(&mut sim, &rules, "GAPOWR", "Americans", 3, 3);
    let tank = spawn(&mut sim, &rules, "ROBO", "Americans", 10, 16);
    let mut events = Vec::new();
    assert!(run_until(
        &mut sim,
        &rules,
        &grid,
        300,
        &mut events,
        |sim| height(sim, tank) >= rules.general.hover_height / 2
    ));
    let start_x = sim.substrate.entities.get(tank).unwrap().position.sub_x();
    order_move(&mut sim, tank, (16, 16));
    assert!(run_until(
        &mut sim,
        &rules,
        &grid,
        300,
        &mut events,
        |sim| offline(sim, tank)
    ));
    assert_eq!(cell(&sim, tank), (10, 16));
    assert!(height(&sim, tank) > 0);
    assert_eq!(sounds(&rules, &events, "RobotTankOffline"), 1);
    assert_eq!(lines(&events, americans, EVA_ROBOT_TANKS_OFFLINE), 0);
    run_until(&mut sim, &rules, &grid, 120, &mut events, |_| false);
    let rest = sim.substrate.entities.get(tank).unwrap().position;
    assert_eq!(height(&sim, tank), 0);
    assert_eq!(cell(&sim, tank), (10, 16));
    assert!(rest.sub_x() > start_x, "it drifted toward its head, east");
    run_until(&mut sim, &rules, &grid, 120, &mut events, |_| false);
    let now = sim.substrate.entities.get(tank).unwrap().position;
    assert_eq!(
        (now.rx(), now.ry(), now.sub_x(), now.sub_y()),
        (rest.rx(), rest.ry(), rest.sub_x(), rest.sub_y())
    );
    assert!(offline(&sim, tank));
    assert_eq!(sounds(&rules, &events, "RobotTankOffline"), 1);
}

#[test]
#[ignore = "slow; CI runs it"]
fn losing_robot_power_drops_water_hover_and_keeps_land_hover_alive() {
    let Some(mut rules) = retail_rules() else {
        return;
    };
    for lose_center in [false, true] {
        let wake = rules.general.wake.name.clone();
        rules.bind_anim_frame_count_for_test(&wake, 100);
        for splash in rules.combat_damage.splash_list.clone() {
            rules.bind_anim_frame_count_for_test(&splash, 100);
        }
        let (mut sim, grid) = arena(&rules);
        let americans = sim.interner.get("Americans").unwrap();
        let plant = spawn(&mut sim, &rules, "GAPOWR", "Americans", 3, 3);
        let center = spawn(&mut sim, &rules, "GAROBO", "Americans", 8, 3);

        spawn(&mut sim, &rules, "GAPILE", "Americans", 3, 8);
        let water_cell = (12, 14);
        let land_cell = (18, 14);
        let water_tank = spawn(
            &mut sim,
            &rules,
            "ROBO",
            "Americans",
            water_cell.0,
            water_cell.1,
        );
        let land_tank = spawn(
            &mut sim,
            &rules,
            "ROBO",
            "Americans",
            land_cell.0,
            land_cell.1,
        );
        let mut events = Vec::new();
        let established = run_until(&mut sim, &rules, &grid, 300, &mut events, |sim| {
            has_powered_center(&sim.houses, americans) && height(sim, water_tank) > 0
        });
        assert!(
            established,
            "center={} water_height={} land_height={} water_offline={} land_offline={}",
            has_powered_center(&sim.houses, americans),
            height(&sim, water_tank),
            height(&sim, land_tank),
            offline(&sim, water_tank),
            offline(&sim, land_tank)
        );

        let terrain_cell = sim
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(water_cell.0, water_cell.1)
            .unwrap();
        terrain_cell.land_type = 2;
        terrain_cell.base_land_type = 2;
        run_until(&mut sim, &rules, &grid, 60, &mut events, |sim| {
            let tank = sim
                .substrate
                .entities
                .get(water_tank)
                .expect("powered water hover remains alive");
            assert!(!tank.deactivated.is_offline() && !tank.was_dropped_as_bomb());
            assert!(tank.health.current() > 0);
            false
        });
        assert!(
            sim.substrate
                .occupancy
                .contains_entity(water_cell.0, water_cell.1, water_tank)
        );
        events.clear();
        destroy(&mut sim, &rules, if lose_center { center } else { plant });
        let mut saw_bomb = false;
        let splash = rules.combat_damage.splash_list.last();
        let mut saw_splash = false;
        assert!(
            run_until(&mut sim, &rules, &grid, 300, &mut events, |sim| {
                if let Some(tank) = sim.substrate.entities.get(water_tank) {
                    saw_bomb |= tank.was_dropped_as_bomb();
                }
                if let Some(splash) = splash {
                    saw_splash |= sim.substrate.anims.iter().any(|(_, anim)| {
                        sim.interner.resolve(anim.type_id()) == splash.as_str()
                            && anim.world_coord().to_cell_sub_z().0 == water_cell.0
                            && anim.world_coord().to_cell_sub_z().1 == water_cell.1
                    });
                }
                sim.substrate.entities.get(water_tank).is_none()
            }),
            "water hover must die after losing {}",
            if lose_center { "center" } else { "power" }
        );
        assert!(saw_bomb, "the production water gate admitted DropAsBomb");
        if splash.is_some() {
            assert!(
                saw_splash,
                "the native Unit water-death arm emitted the last SplashList animation"
            );
        }
        assert!(!has_powered_center(&sim.houses, americans));
        assert!(
            !sim.substrate
                .occupancy
                .contains_entity(water_cell.0, water_cell.1, water_tank)
        );
        assert_eq!(
            sim.substrate
                .raw_cell_occupation
                .ground_bits(water_cell.0, water_cell.1)
                & crate::sim::occupancy::VEHICLE_OCCUPATION_BIT,
            0
        );
        run_until(&mut sim, &rules, &grid, 120, &mut events, |_| false);
        let land_tank = sim
            .substrate
            .entities
            .get(land_tank)
            .expect("land hover stays represented");
        assert!(land_tank.deactivated.is_offline() && land_tank.health.current() > 0);
        assert!(!land_tank.was_dropped_as_bomb() && !land_tank.is_falling_down());
        assert_eq!(
            crate::sim::movement::air_movement::current_fly_height(
                land_tank,
                sim.resolved_terrain.as_ref()
            ),
            0
        );
    }
}

#[test]
fn robot_tank_state_is_saved_and_hashed() {
    use crate::sim::snapshot::GameSnapshot;

    let mut sim = Simulation::new();
    *sim.interner = crate::sim::intern::test_interner();

    *sim.scenario_rng = SimRng::new(0);
    let house = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(house, 0, None, true, 0, 10));
    let tank = sim.substrate.allocate_stable_id();
    sim.substrate
        .entities
        .insert(GameEntity::test_default(tank, "ROBO", "Americans", 5, 5));
    let center = sim.substrate.allocate_stable_id();
    sim.substrate
        .entities
        .insert(GameEntity::test_default_of_category(
            center,
            "GAROBO",
            "Americans",
            8,
            8,
            EntityCategory::Structure,
        ));
    let mut seen = vec![sim.state_hash()];
    sim.substrate
        .entities
        .get_mut(tank)
        .unwrap()
        .deactivated
        .set_for_test(true);
    seen.push(sim.state_hash());
    sim.substrate
        .entities
        .get_mut(center)
        .unwrap()
        .building
        .building_powered_center
        .set_for_test(true);
    seen.push(sim.state_hash());
    assert_eq!(sim.houses.get_mut(&house).unwrap().gain_powered_center(), 1);
    seen.push(sim.state_hash());
    let distinct: std::collections::BTreeSet<_> = seen.iter().collect();
    assert_eq!(distinct.len(), seen.len(), "each change moves the hash");

    let bytes = GameSnapshot::save(&sim, 0, 0, "robot tanks", 0);
    let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
    restored.restore_after_snapshot_load().unwrap();
    assert!(
        restored
            .substrate
            .entities
            .get(tank)
            .unwrap()
            .deactivated
            .is_offline()
    );
    assert!(
        restored
            .substrate
            .entities
            .get(center)
            .unwrap()
            .building
            .building_powered_center
            .is_counted()
    );
    assert!(restored.has_powered_center(house));
    assert_eq!(restored.state_hash(), sim.state_hash());
}

#[test]
fn ares_deactivated_infantry_only_counts_fear_down_and_never_scatters() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    use crate::sim::movement::ScatterFlags;
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[InfantryTypes]\n0=BRAVE\n[BRAVE]\nStrength=100\nSpeed=4\nFearless=yes\n",
    );
    let rules = RuleSet::from_ini(&ini).unwrap();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 5);
    intern_rule_type_ids(&mut sim.interner, &rules);
    let offline = sim
        .spawn_object("BRAVE", "Russians", 10, 10, 0, &rules)
        .unwrap();
    let online = sim
        .spawn_object("BRAVE", "Russians", 20, 20, 0, &rules)
        .unwrap();
    sim.resolve_type_handles(&rules);
    for id in [offline, online] {

        sim.substrate.entities.get_mut(id).unwrap().mission_leaf =
            crate::sim::mission::leaf::MissionLeafState::infantry_raw_for_test(0, 0);
    }
    let entity = sim.substrate.entities.get_mut(offline).unwrap();
    entity.infantry.as_mut().unwrap().set_fear_level_for_test(3);
    entity.deactivated.set_for_test(true);
    assert!(
        !sim.infantry_fear_turn(offline, &rules, None, &mut FrameEffects::default())
            .unwrap()
    );
    let fear = |sim: &Simulation| {
        sim.substrate
            .entities
            .get(offline)
            .unwrap()
            .infantry
            .as_ref()
            .unwrap()
            .fear_level()
    };
    assert_eq!(fear(&sim), 2);

    let draws = |sim: &mut Simulation, id| {
        let before = sim.scenario_rng.logical_state();
        sim.scatter(
            id,
            None,
            ScatterFlags::new(true, false),
            &rules,
            None,
            &mut FrameEffects::default(),
        )
        .unwrap();
        sim.scenario_rng.logical_state() != before
    };
    assert!(draws(&mut sim, online), "an active one scatters");
    assert!(!draws(&mut sim, offline));
}

#[test]
fn deactivate_sound_waits_for_the_ares_placement_mutex() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let (mut sim, _grid) = arena(&rules);
    let tanks = [
        spawn(&mut sim, &rules, "ROBO", "Americans", 12, 14),
        spawn(&mut sim, &rules, "ROBO", "Americans", 15, 14),
    ];
    sim.sound_events.take_for_test();
    sim.with_object_placement_scope(|sim| {
        sim.techno_deactivate(tanks[0], &rules, &mut FrameEffects::default())
    });
    sim.techno_deactivate(tanks[1], &rules, &mut FrameEffects::default());
    let events = sim.sound_events.take_for_test();
    assert!(tanks.iter().all(|&id| offline(&sim, id)));
    assert_eq!(
        sounds(&rules, &events, "RobotTankOffline"),
        if rules.ares() { 1 } else { 2 }
    );
}
