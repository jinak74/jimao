use serde_json::Value;

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::test_flat_ground_grid;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::damage::DamageState;
use crate::sim::combat::world_receiver::{ReceiverRun, commit_entities};
use crate::sim::combat::{EntityDamageEvent, TargetKind};
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
use crate::sim::rng::SimRng;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::sim::world::techno_ai::building_retaliation::building_c4_alarm;
use crate::sim::world::techno_ai::building_retaliation::building_hit_response;
use crate::sim::world::{SimSoundEvent, Simulation};

const FRAME: u32 = 200;

const BUILDING: (u16, u16) = (5, 5);
const IN_RANGE: (u16, u16) = (8, 5);
const OUT_OF_RANGE: (u16, u16) = (15, 5);

fn rules(input: &Value) -> RuleSet {
    let flag = |key: &str| input[key].as_bool().unwrap_or(false);
    let number = |key: &str, default: i64| input[key].as_i64().unwrap_or(default);
    let weapon = if !input["armed"].as_bool().unwrap_or(true) {
        ""
    } else if flag("anti_air") {
        "Primary=Flak\n"
    } else {
        "Primary=Gun\n"
    };

    let foundation = if number("foundation", 3) == 0 {
        "1x1"
    } else {
        "2x2"
    };
    let undeploys = if flag("undeploys") {
        "UndeploysInto=TANK\n"
    } else {
        ""
    };

    let powered = if input["operational"] == false {
        "Powered=yes\nPower=-50\n"
    } else {
        ""
    };
    let yes = |set: bool| if set { "yes" } else { "no" };
    RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(&format!(
            "[General]\nGuardAreaTargetingDelay=36\n[CombatDamage]\nPlayerReturnFire={}\n\
         [BuildingTypes]\n0=DEF\n\
         [VehicleTypes]\n0=TANK\n\
         [AircraftTypes]\n0=JET\n\
         [DEF]\nStrength=1000\nArmor=concrete\nROT={}\n\
         Insignificant={}\n{weapon}{undeploys}{powered}\
         [TANK]\nStrength=300\nArmor=heavy\nSpeed=6\n\
         [JET]\nStrength=150\nArmor=light\nSpeed=12\n\
         [Gun]\nDamage=10\nROF=20\nRange=6\nProjectile=Shell\nWarhead=AP\n\
         [Flak]\nDamage=10\nROF=20\nRange=6\nProjectile=FlakShell\nWarhead=AP\n\
         [Shell]\nAG=yes\n\
         [FlakShell]\nAA=yes\nAG=no\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
            yes(number("player_return_fire", 0) != 0),
            number("rot", 10),
            yes(number("insignificant", 0) != 0),
        )),
        &IniFile::from_str(&format!("[DEF]\nFoundation={foundation}\n")),
    )
    .unwrap()
}

fn enemy(sim: &mut Simulation, kind: &str, category: EntityCategory, cell: (u16, u16)) -> u64 {
    let id = sim.substrate.allocate_stable_id();
    let mut entity = GameEntity::test_default(id, kind, "Russians", cell.0, cell.1);
    entity.set_owner_for_test(sim.intern("Russians"));
    entity.set_type_ref_for_test(sim.intern(kind));
    entity.set_category_for_test(category);
    sim.substrate.entities.insert(entity);
    id
}

fn mission(name: &str) -> MissionId {
    match name {
        "none" => MissionId::NONE,
        "guard" => MissionId::from_known(MissionType::Guard),
        "selling" => MissionId::from_known(MissionType::Selling),
        other => panic!("unexpected mission {other}"),
    }
}

fn fixture(rules: &RuleSet, input: &Value) -> (Simulation, u64, Option<u64>) {
    let mut sim = Simulation::new();
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.resolved_terrain,
        &mut sim.shared_cell_dummy,
        &mut sim.real_cell_bridge_flags_0x1180,
        &mut sim.dynamic_terrain_cells,
        &mut sim.ice_cracks,
        test_flat_ground_grid(24),
    );
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    for (house, human) in [
        ("Americans", input["human"].as_bool().unwrap_or(false)),

        ("Unused1", false),
        ("Unused2", false),
        ("Russians", false),
    ] {
        let id = sim.interner.intern(house);
        sim.houses
            .register(HouseState::new(id, 0, Some(id), human, 5000, 10));
    }
    if input["allied"].as_bool().unwrap_or(false) {
        sim.house_alliances_mut_for_test()
            .entry("AMERICANS".into())
            .or_default()
            .insert("RUSSIANS".into());
    }
    let building = sim
        .spawn_object("DEF", "Americans", BUILDING.0, BUILDING.1, 0, rules)
        .unwrap();
    let cell = if input["in_range"].as_bool().unwrap_or(true) {
        IN_RANGE
    } else {
        OUT_OF_RANGE
    };
    let source = match input.get("source") {
        Some(Value::Null) => None,
        Some(kind) if kind == "aircraft" => Some(("JET", EntityCategory::Aircraft)),
        _ => Some(("TANK", EntityCategory::Unit)),
    }
    .map(|(kind, category)| enemy(&mut sim, kind, category, cell));
    sim.session.set_binary_frame_for_test(FRAME);
    if input["operational"] == false {
        let owner = sim.interner.intern("Americans");
        let mut power_state = crate::sim::power_system::PowerState::default();
        power_state.set_total_drain_for_test(100);
        power_state.set_is_low_power_for_test(true);
        sim.power_states
            .map_mut_for_test()
            .insert(owner, power_state);
    }
    *sim.scenario_rng = SimRng::new(input["seed"].as_u64().unwrap_or(1));
    let entity = sim.substrate.entities.get_mut(building).unwrap();

    entity.initialize_building_loss_index(0x7777);
    entity.mission.apply_test_fixture(MissionTestFixture {
        current: mission(input["mission"].as_str().unwrap_or("guard")),
        suspended: MissionId::NONE,
        queued: mission(input["queued"].as_str().unwrap_or("none")),
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: FRAME,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::from_raw(FRAME as i32, 0),
    });
    if input["target"].as_bool().unwrap_or(false) {
        entity
            .attack_target
            .set_for_test(source.map(TargetKind::Entity));
    }
    let facing = &mut entity.body_facing;
    if let Some(desired) = input["initial_desired"].as_u64() {

        facing.snap(desired as u16, FRAME);
    }
    if input["rotating"].as_bool().unwrap_or(false) {
        facing.set(0x4000, FRAME);
        sim.session
            .set_binary_frame_for_test(FRAME + input["advance"].as_u64().unwrap_or(0) as u32);
    }
    (sim, building, source)
}

fn result(code: i64) -> DamageState {
    match code {
        0 => DamageState::Unaffected,
        1 => DamageState::Damaged,
        2 => DamageState::Yellow,
        3 => DamageState::Red,
        4 => DamageState::Dead,
        other => panic!("unexpected result {other}"),
    }
}

fn indices(rng: &SimRng) -> Value {
    let state = rng.logical_state();
    serde_json::json!([state.index_a, state.index_b])
}

fn production_rules(extra: &str) -> RuleSet {
    RuleSet::from_ini_with_fixed_art_for_test(&crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[General]\nGuardAreaTargetingDelay=36\n[BuildingTypes]\n0=DEF\n1=SHACK\n2=GUN\n3=MINER\n\
         [DEF]\nStrength=1000\nArmor=concrete\nPrimary=Gun\nTurret=yes\nROT=10\n\
         [SHACK]\nStrength=1000\nArmor=concrete\nPrimary=Gun\nROT=10\n\
         Insignificant=yes\n\
         [GUN]\nStrength=1000\nArmor=concrete\nPrimary=Gun\n\
         [MINER]\nStrength=1000\nArmor=concrete\nUndeploysInto=GUN\n\
         ResourceGatherer=yes\n\
         [Gun]\nDamage=10\nROF=20\nRange=6\nProjectile=Shell\nWarhead=AP\n\
         [Shell]\nAG=yes\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n{extra}"
    )), &IniFile::from_str("[DEF]\nFoundation=2x2\n[SHACK]\nFoundation=2x2\n[GUN]\nFoundation=1x1\n[MINER]\nFoundation=2x2\n"))
    .unwrap()
}

fn production_fixture(
    rules: &RuleSet,
    kind: &str,
    human: bool,
    cell: (u16, u16),
) -> (Simulation, u64, u64) {
    let mut sim = Simulation::new();
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.resolved_terrain,
        &mut sim.shared_cell_dummy,
        &mut sim.real_cell_bridge_flags_0x1180,
        &mut sim.dynamic_terrain_cells,
        &mut sim.ice_cracks,
        test_flat_ground_grid(24),
    );
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    for (house, human) in [("Americans", human), ("Russians", false)] {
        let id = sim.interner.intern(house);
        sim.houses
            .register(HouseState::new(id, 0, Some(id), human, 5000, 10));
    }
    let building = sim
        .spawn_object(kind, "Americans", BUILDING.0, BUILDING.1, 0, rules)
        .unwrap();
    let source = sim
        .spawn_object("GUN", "Russians", cell.0, cell.1, 0, rules)
        .unwrap();
    sim.session.set_binary_frame_for_test(FRAME);
    *sim.scenario_rng = SimRng::new(1);
    (sim, building, source)
}

fn hit(sim: &mut Simulation, rules: &RuleSet, building: u64, source: u64) -> usize {
    let sound_prefix = sim.sound_events.len();
    let house = sim.substrate.entities.get(source).unwrap().owner();
    let warhead = sim.interner.intern("AP");
    let event = EntityDamageEvent::area(building, 10, 0, source, Some(house), warhead);
    let mut pings = Vec::new();
    commit_entities(
        sim,
        &mut ReceiverRun::default(),
        &[event],
        None,
        rules,
        None,
        &mut pings,
    );
    assert!(pings.is_empty(), "building warnings are already submitted");
    sim.sound_events
        .iter()
        .skip(sound_prefix)
        .filter(|event| matches!(event, SimSoundEvent::UnderAttack { .. }))
        .count()
}

#[test]
fn a_deployed_slave_miner_pings_the_ore_miner_line() {
    let rules = production_rules("");
    let (mut sim, building, source) = production_fixture(&rules, "MINER", true, OUT_OF_RANGE);
    let house = sim.substrate.entities.get(source).unwrap().owner();
    let warhead = sim.interner.intern("AP");
    let event = EntityDamageEvent::area(building, 10, 0, source, Some(house), warhead);
    let mut pings = Vec::new();
    commit_entities(
        &mut sim,
        &mut ReceiverRun::default(),
        &[event],
        None,
        &rules,
        None,
        &mut pings,
    );
    assert!(pings.is_empty(), "building warning is already submitted");
    assert_eq!(
        sim.sound_events
            .iter()
            .filter_map(|event| match event {
                SimSoundEvent::UnderAttack { miner, .. } => Some(*miner),
                _ => None,
            })
            .collect::<Vec<_>>(),
        [true]
    );
}

#[test]
fn npatch_c4_demolition_alarm_reaches_the_owner() {
    let mut rules = production_rules("");
    rules.set_npatch_for_test(true);
    let (mut sim, building, _source) = production_fixture(&rules, "DEF", false, OUT_OF_RANGE);
    let mut effects = crate::sim::world::FrameEffects::default();
    building_c4_alarm(
        &sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &mut sim.sound_events,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        &sim.super_weapons,
        building,
        &rules,
        &mut effects,
    );
    sim.apply_call_follow_ups(&rules, &mut effects);
    assert_eq!(
        sim.sound_events
            .iter()
            .filter(|event| matches!(event, SimSoundEvent::UnderAttack { .. }))
            .count(),
        1
    );
}

#[test]
fn a_computer_defence_drops_its_out_of_range_target_when_hit_by_it() {
    let rules = production_rules("");
    let (mut sim, building, source) = production_fixture(&rules, "DEF", false, OUT_OF_RANGE);
    sim.substrate
        .entities
        .get_mut(building)
        .unwrap()
        .attack_target
        .set_for_test(Some(TargetKind::Entity(source)));
    assert_eq!(hit(&mut sim, &rules, building, source), 1);
    let entity = sim.substrate.entities.get(building).unwrap();
    assert!(entity.attack_target.target().is_none());
    assert_eq!(
        entity.seldom.suspended_attack_target.target(),
        Some(TargetKind::Entity(source)),
        "the Override archived it"
    );
    assert_eq!(
        entity.mission.current(),
        MissionId::from_known(MissionType::Attack)
    );
}
