use super::*;
use crate::map::playfield::PlayfieldBounds;
use crate::map::resolved_terrain::test_grid;
use crate::rules::ini_parser::IniFile;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::production::ProductionCategory;
use crate::sim::superweapon::SuperWeaponInstance;
use crate::sim::superweapon::cell_receiver_tests::{test_playfield_bounds, test_terrain_cell};
use crate::sim::superweapon::lightning_storm::LightningStorm;
use crate::sim::world::entity_display_layer;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::map_cell_in_bounds;
use crate::util::lepton::lepton_to_cell_packed;
use serde_json::{Value, json};

const COMPUTER: &str = "Computer";
const ENEMY: &str = "Enemy";
const ALLY: &str = "Ally";

const TYPE_NAMES: [&str; 12] = [
    "MultiMissile",
    "IronCurtain",
    "LightningStorm",
    "ChronoSphere",
    "ChronoWarp",
    "ParaDrop",
    "AmerParaDrop",
    "PsychicDominator",
    "SpyPlane",
    "GeneticConverter",
    "ForceShield",
    "PsychicReveal",
];

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn flag(value: &Value) -> bool {
    value.as_bool().unwrap()
}

fn cell(value: &Value) -> (i16, i16) {
    (
        i16::try_from(int(&value[0])).unwrap(),
        i16::try_from(int(&value[1])).unwrap(),
    )
}

fn wide(cell: (i16, i16)) -> (u16, u16) {
    (cell.0 as u16, cell.1 as u16)
}

fn category(what: &str) -> EntityCategory {
    match what {
        "unit" => EntityCategory::Unit,
        "infantry" => EntityCategory::Infantry,
        "aircraft" => EntityCategory::Aircraft,
        "building" => EntityCategory::Structure,
        other => panic!("{other}"),
    }
}

#[test]
fn ares_a_cloaked_rally_target_is_skipped_without_a_draw() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let entry = |cell, value, cloaked| RallyEntry {
        candidate: true,
        value,
        cell,
        in_playfield: true,
        cloaked,
    };
    let entries = [entry((5, 5), 900, true), entry((9, 9), 1, false)];
    let mut rng = SimRng::new(0x50CFAA);
    assert_eq!(
        pick_best_rally_target(&entries, &mut rng, true, false),
        (9, 9)
    );
    assert_eq!(rng.logical_state(), SimRng::new(0x50CFAA).logical_state());
}

fn air_movement_high(
    entity: &crate::sim::game_entity::GameEntity,
    sim: &Simulation,
    rules: &RuleSet,
) -> bool {
    crate::sim::movement::air_movement::is_high_flying(
        entity,
        sim.resolved_terrain.as_ref(),
        Some((rules, &sim.interner)),
    )
}

#[test]
fn retail_ai_fire_rules() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
        return;
    };
    let values = &rules.general.ai_ion_cannon_values;
    let hundred = vec![100, 100, 100];
    let one = vec![1, 1, 1];
    assert_eq!(values.con_yard, hundred);
    assert_eq!(values.war_factory, hundred);
    assert_eq!(values.power, vec![60, 100, 100]);
    assert_eq!(values.tech_center, hundred);
    for list in [
        &values.engineer,
        &values.thief,
        &values.harvester,
        &values.mcv,
        &values.apc,
    ] {
        assert_eq!(list, &one);
    }
    assert_eq!(values.base_defense, vec![35, 35, 35]);
    assert!(values.plug.is_empty() && values.helipad.is_empty() && values.temple.is_empty());
    assert_eq!(rules.general.ai_super_defense_frames, 50);
    assert_eq!(rules.general.iq_super_weapons, 4);
    assert!(
        rules
            .all_objects()
            .all(|ty| !ty.hover_pad && !ty.is_temple && !ty.is_plug)
    );
}

fn retail_skirmish() -> Option<(RuleSet, Simulation, InternedId, InternedId)> {
    let mut rules = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()?;
    for name in ["PSIWARN", "NUKETO"] {
        rules.bind_anim_frame_count_for_test(name, 20);
    }
    let mut sim = Simulation::with_seed(11);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let americans = sim.interner.intern("Americans");
    let russians = sim.interner.intern("Russians");
    for (id, side, human) in [(russians, 1, true), (americans, 0, false)] {
        sim.houses
            .register(HouseState::new(id, side, None, human, 0, 10));
    }
    let house = sim.houses.get_mut(&americans).unwrap();
    house.set_difficulty_for_test(HouseDifficulty::Hard);
    house.set_enemy_house_for_test(Some(russians));
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.session.game_options_mut_for_test().super_weapons = true;
    *sim.resolved_terrain = Some(test_grid(64, 64, test_terrain_cell));
    sim.set_playfield_bounds_for_test(Some(test_playfield_bounds()));
    crate::sim::arena_fixture::supply_native_map_keyed(&mut sim, "ai fire flat 64");
    Some((rules, sim, americans, russians))
}

#[test]
fn retail_walk_reads_each_object() {
    let Some((rules, mut sim, americans, russians)) = retail_skirmish() else {
        return;
    };
    let spawn = |sim: &mut Simulation, kind, owner, at: (u16, u16), z| {
        sim.spawn_object_at_height(kind, owner, at.0, at.1, 0, z, &rules)
            .unwrap_or_else(|| panic!("{kind} stands"))
    };
    let yard = spawn(&mut sim, "NACNST", "Russians", (40, 40), 0);
    let tank = spawn(&mut sim, "HTNK", "Russians", (30, 50), 0);
    let parked = spawn(&mut sim, "HTNK", "Russians", (31, 50), 0);
    sim.techno_limbo(parked);
    let dead = spawn(&mut sim, "HTNK", "Russians", (32, 50), 0);
    sim.substrate
        .entities
        .get_mut(dead)
        .unwrap()
        .lifecycle
        .set_object_alive_for_test(false);
    let flying = spawn(&mut sim, "ORCA", "Russians", (20, 50), 0);
    sim.set_object_height(
        flying,
        600,
        &rules,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert_ne!(
        entity_display_layer(
            &sim.substrate.entities,
            &sim.interner,
            sim.resolved_terrain.as_ref(),
            flying,
            &rules
        ),
        Some(crate::sim::world::display_layers::DisplayLayer::GROUND)
    );
    let own = spawn(&mut sim, "NAPOWR", "Americans", (20, 10), 0);
    let mut cloak = crate::sim::cloak_disguise::CloakRuntime::new(0);
    cloak.set_state_for_test(2);
    sim.substrate
        .entities
        .get_mut(own)
        .unwrap()
        .install_cloak(Some(Box::new(cloak)));
    let built = spawn(&mut sim, "HTNK", "Russians", (33, 50), 0);
    sim.techno_limbo(built);

    let entry = |sim: &Simulation, id| {
        rally_entry(
            sim.playfield_bounds(),
            &sim.substrate.entities,
            &sim.interner,
            &sim.production,
            sim.resolved_terrain.as_ref(),
            &rules,
            &sim.houses[&americans],
            Some(russians),
            sim.substrate.entities.get(id).unwrap(),
            RallyLadder::BestRally,
        )
    };

    assert_eq!(
        entry(&sim, yard),
        RallyEntry {
            candidate: true,
            value: 100,
            cell: (42, 42),
            in_playfield: true,
            cloaked: false,
        }
    );
    let fact = |sim: &Simulation, id| {
        let entry = entry(sim, id);
        (entry.candidate, entry.value, entry.cloaked)
    };
    assert_eq!(fact(&sim, tank), (true, 2, false));
    assert_eq!(fact(&sim, parked), (false, 2, false));
    assert_eq!(fact(&sim, dead), (false, 2, false));
    assert_eq!(fact(&sim, flying), (false, 1, false));
    assert_eq!(fact(&sim, own), (false, 0, true));

    let htnk = sim.interner.intern("HTNK");
    let factories = sim.production.factories_mut();
    assert!(factories.test_enqueue_kernel(russians, ProductionCategory::Vehicle, htnk, 1, 900));
    let factory = factories
        .test_factory_mut(russians, ProductionCategory::Vehicle)
        .unwrap();
    factory.object_mut_for_test().as_mut().unwrap().entity_id = Some(built);
    assert_eq!(fact(&sim, built), (false, 2, false), "no rate yet");
    let set = |sim: &mut Simulation, rate, suspended, progress| {
        let factory = sim
            .production
            .factories_mut()
            .test_factory_mut(russians, ProductionCategory::Vehicle)
            .unwrap();
        factory.set_step_rate_frames_for_test(rate);
        factory.set_suspended_for_test(suspended);
        factory.set_progress_for_test(progress);
    };
    set(&mut sim, 5, false, 0);
    assert_eq!(fact(&sim, built), (true, 2, false));
    sim.houses
        .get_mut(&americans)
        .unwrap()
        .set_difficulty_for_test(HouseDifficulty::Normal);
    assert_eq!(fact(&sim, built), (false, 2, false), "Normal");
    sim.houses
        .get_mut(&americans)
        .unwrap()
        .set_difficulty_for_test(HouseDifficulty::Hard);
    set(&mut sim, 5, true, crate::sim::production::PRODUCTION_STEPS);
    assert_eq!(fact(&sim, built), (false, 2, false), "completed");
    set(&mut sim, 5, true, 1);
    assert_eq!(fact(&sim, built), (false, 2, false), "held");
}

#[test]
fn retail_computer_house_nukes_the_enemy_construction_yard() {
    let Some((rules, mut sim, americans, _)) = retail_skirmish() else {
        return;
    };

    sim.session.set_map_width_for_test(64);
    sim.session.set_map_height_for_test(64);
    sim.install_playfield_from_map_header(&crate::map::map_file::MapHeader {
        theater: "TEMPERATE".into(),
        fill: "Clear".into(),
        level: 0,
        width: 32,
        height: 64,
        local_left: 2,
        local_top: 2,
        local_width: 28,
        local_height: 56,
    });
    assert!(sim.rebuild_dynamic_navigation(&rules));
    for cell in [
        (30, 30),
        (20, 20),
        (24, 20),
        (40, 40),
        (50, 40),
        (30, 50),
        (42, 42),
    ] {
        assert!(
            map_cell_in_bounds(sim.playfield_bounds(), sim.playfield_size_height(), cell),
            "launch scene cell {cell:?}"
        );
        assert!(crate::sim::cell_rect::cell_is_in_playfield_height_aware(
            (i32::from(cell.0), i32::from(cell.1)),
            sim.playfield_bounds(),
            sim.resolved_terrain.as_ref(),
        ));
    }
    let silo = sim
        .spawn_object_at_height("NAMISL", "Americans", 30, 30, 0, 0, &rules)
        .expect("the silo stands");
    for at in [(20, 20), (24, 20)] {
        sim.spawn_object_at_height("NAPOWR", "Americans", at.0, at.1, 0, 0, &rules)
            .expect("the power plant stands");
    }
    for (kind, at) in [
        ("NACNST", (40, 40)),
        ("NAPOWR", (50, 40)),
        ("HTNK", (30, 50)),
    ] {
        sim.spawn_object_at_height(kind, "Russians", at.0, at.1, 0, 0, &rules)
            .unwrap_or_else(|| panic!("{kind} stands"));
    }
    let sw_type = sim.interner.intern("NukeSpecial");
    let mut instance = SuperWeaponInstance::new(sw_type, americans, 0);
    instance.is_active = true;
    instance.charge_start_tick = (sim.session.binary_frame()) as i32;
    instance.charge_duration = 9000;
    instance.is_ready = true;
    sim.super_weapons
        .map_mut_for_test()
        .entry(americans)
        .or_default()
        .insert(sw_type, instance);

    let mut carrier = false;
    for _ in 0..30 {
        let commands = sim.take_due_commands();
        sim.advance_tick(&commands, Some(&rules), None, None, 33);
        if sim.projectiles.iter().any(|(_, bullet)| {
            bullet
                .payload()
                .installed_weapon()
                .is_some_and(|id| sim.interner.resolve(id) == "NukeCarrier")
        }) {
            carrier = true;
            break;
        }
    }
    assert!(
        carrier,
        "the missile flies: target={:?}, super={:?}, silo={:?}, power={:?}, house={:?}",
        sim.houses[&americans].nuke_target(),
        sim.super_weapons
            .get(&americans)
            .and_then(|supers| supers.get(&sw_type)),
        sim.substrate.entities.get(silo).map(|entity| (
            &entity.mission,
            entity.building_online(),
            entity.building_up(),
            entity.health.current()
        )),
        sim.power_states.get(&americans),
        (
            sim.houses[&americans].is_defeated(),
            sim.houses[&americans].enemy_house(),
            sim.houses[&americans].strategy_timer()
        )
    );

    assert_eq!(sim.houses[&americans].nuke_target(), (42, 42));
    let instance = &sim.super_weapons[&americans][&sw_type];
    assert!(!instance.is_ready);
    assert!(sim.sound_events.iter().any(|event| matches!(
        event,
        crate::sim::world::SimSoundEvent::SuperWeaponLaunched { owner, world, .. }
            if *owner == americans && world.to_cell_sub_z().0 == 42 && world.to_cell_sub_z().1 == 42
    )));
}

#[test]
fn npatch_rally_target_skips_fully_cloaked_entries() {
    let real = RallyEntry {
        candidate: true,
        value: 4,
        cell: (5, 6),
        in_playfield: true,
        cloaked: false,
    };
    let cloaked_high = RallyEntry {
        candidate: true,
        value: 9,
        cell: (7, 8),
        in_playfield: true,
        cloaked: true,
    };
    let cloaked_only = RallyEntry {
        candidate: true,
        value: 9,
        cell: (7, 8),
        in_playfield: true,
        cloaked: true,
    };
    for seed in [1u64, 0x5EED, 0xDEAD_BEEF] {
        let mut rng = SimRng::new(seed);
        assert_eq!(
            pick_best_rally_target(&[real, cloaked_high], &mut rng, false, true),
            (5, 6),
            "seed {seed}"
        );
    }
    let mut rng = SimRng::new(7);
    let before = rng.native_state_hex();
    assert_eq!(
        pick_best_rally_target(&[cloaked_only], &mut rng, false, true),
        NO_CELL
    );
    assert_eq!(
        rng.native_state_hex(),
        before,
        "a skipped entry draws nothing"
    );
}
