use super::Simulation;
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::Health;
use crate::sim::estimated_health::EstimatedHealth;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_eva::{self, EVA_LOW_POWER};
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
use crate::sim::power_system::{self, PowerState};
use crate::sim::production::{self, ProductionCategory};
use crate::sim::timer::CdTimer;
use crate::sim::world::SimSoundEvent;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::house_base::append_house_base_building_for_test;
use serde_json::{Value, json};

const PLANT: u64 = 1;
const DRAIN: u64 = 2;
const RADAR: u64 = 20;
const SECOND_RADAR: u64 = 10;
const PRODUCER: u64 = 30;

fn int(value: &Value) -> i32 {
    value.as_i64().expect("native signed scalar") as i32
}

fn flag(input: &Value, key: &str, default: bool) -> bool {
    input[key].as_bool().unwrap_or(default)
}

fn mission(entity: &mut GameEntity, current: i32, queued: i32) {
    entity.mission.apply_test_fixture(MissionTestFixture {
        current: MissionId::from_raw(current),
        suspended: MissionId::NONE,
        queued: MissionId::from_raw(queued),
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: 0,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::at_frame(0),
    });
}

fn building(sim: &mut Simulation, id: u64, owner: InternedId, kind: &str, health: i32) {
    let type_ref = sim.interner.intern(kind);
    let mut entity = GameEntity::new_at_frame_zero_for_test(
        id,
        id as u16,
        5,
        0,
        0,
        owner,
        Health::new(health),
        type_ref,
        EntityCategory::Structure,
        0,
        5,
        false,
    );
    entity.estimated_health = EstimatedHealth::from_raw(health);
    entity.lifecycle.set_object_alive_for_test(true);
    entity.lifecycle.set_in_limbo_for_test(false);
    entity.lifecycle.set_cell_marked_for_test(true);

    entity
        .seldom
        .discovery
        .set_discovered_by_current_house_for_test(true);
    entity.set_in_playfield(true);
    entity.building_art.set_actually_placed_for_test(true);
    entity.finish_building_construction_for_test();
    mission(&mut entity, MissionType::Guard as i32, -1);
    sim.substrate.entities.insert(entity);
    append_house_base_building_for_test(&sim.substrate, &mut sim.houses, id);
    Simulation::sample_building_health_for_house_update(
        &mut sim.substrate,
        &sim.houses,
        &mut sim.power_states,
        id,
    );
}

fn fixture(radar: bool) -> (Simulation, RuleSet, InternedId) {

    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[General]\nBuildSpeed=.7\nMultipleFactory=.8\nLowPowerPenaltyModifier=1\n\
         MinLowPowerProductionSpeed=.5\nMaxLowPowerProductionSpeed=.8\n\
         RepairStep=8\nRepairPercent=15%\nRepairRate=.016\n\
         SpeakDelayIsInAudioVisual=yes\n[AudioVisual]\nSpeakDelay=2\n\
         ConditionYellow=50%\nConditionRed=25%\n\
         [AI]\nCreditReserve=100\nBuildConst=GAPOWR,GAPOWR,GAPOWR\n\
         [IQ]\nRepairSell=1\nSellBack=2\n[Countries]\n0=Americans\n\
         [Americans]\nSide=GDI\n[VehicleTypes]\n0=PENDING\n\
         [PENDING]\nCost=600\nStrength=100\nTechLevel=1\n\
         Owner=Americans\nBuildTimeMultiplier=1\n\
         [BuildingTypes]\n0=GAPOWR\n1=DRAIN\n2=RADAR\n3=FACTORY\n\
         [GAPOWR]\nStrength=750\nCost=800\nPower=200\n\
         ClickRepairable=yes\nRepairable=yes\nFoundation=2x2\n\
         [DRAIN]\nStrength=500\nPower=-100\n\
         [RADAR]\nStrength=500\nPower=0\nRadar={}\n\
         [FACTORY]\nStrength=500\nPower=0\nFactory=UnitType\nOwner=Americans\n",
        if radar { "yes" } else { "no" },
    )))
    .unwrap();
    let mut sim = Simulation::with_seed(31);

    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_game_mode(1));

    *sim.main_rng = serde_json::from_value(json!({
        "disabled": 0, "index_a": 0, "index_b": 0, "state": vec![0u32; 250],
    }))
    .unwrap();
    let owner = sim.interner.intern("Americans");
    let mut house = HouseState::new(owner, 0, Some(owner), true, 5000, 10);
    house.set_current_iq_for_test(1);
    sim.houses.register(house);
    building(&mut sim, PLANT, owner, "GAPOWR", 374);
    building(&mut sim, DRAIN, owner, "DRAIN", 500);
    building(&mut sim, RADAR, owner, "RADAR", 500);
    building(&mut sim, PRODUCER, owner, "FACTORY", 500);

    let gapowr = sim.interner.intern("GAPOWR");
    let house = sim.houses.get_mut(&owner).unwrap();
    house
        .tracking_mut_for_test()
        .set_active_for_test(EntityCategory::Structure, gapowr, 1);
    *sim.substrate
        .entities
        .get_mut(PRODUCER)
        .unwrap()
        .tracking_facts_mut_for_test() = crate::sim::house_tracking::TrackingFacts::of(
        EntityCategory::Structure,
        rules.object("FACTORY"),
        &rules,
    );
    crate::sim::house_tracking::HouseTracking::register_factory(
        &mut sim.substrate,
        &mut sim.houses,
        PRODUCER,
    );
    (sim, rules, owner)
}

fn assert_rng(sim: &Simulation, native: &Value, boundary: &str) {
    assert_eq!(
        sim.main_rng.native_state_hex(),
        native["main"],
        "{boundary}: Main"
    );
    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        native["scenario"],
        "{boundary}: Scenario"
    );
}

fn assert_power(sim: &Simulation, owner: InternedId, native: &Value, boundary: &str) {
    let state = &sim.power_states[&owner];
    assert_eq!(
        state.total_output(),
        int(&native["output"]),
        "{boundary}: output"
    );
    assert_eq!(
        state.total_drain(),
        int(&native["drain"]),
        "{boundary}: drain"
    );

    let serialized = serde_json::to_value(state).unwrap();
    assert_eq!(
        serialized["power_dirty"],
        native["power_dirty"] == 1,
        "{boundary}: power dirty"
    );
    assert_eq!(
        serialized["radar_dirty"],
        native["radar_dirty"] == 1,
        "{boundary}: radar dirty"
    );
    assert_eq!(
        int(&serialized["blackout_timer"]["start_frame"]),
        int(&native["blackout_timer"][0]),
        "{boundary}: blackout start"
    );
    assert_eq!(
        int(&serialized["blackout_timer"]["duration"]),
        int(&native["blackout_timer"][2]),
        "{boundary}: blackout duration"
    );
}

fn assert_joined(sim: &Simulation, rules: &RuleSet, owner: InternedId, native: &Value) {
    let boundary = format!("{}@{}", native["phase"], native["frame"]);
    let plant = sim.substrate.entities.get(PLANT).unwrap();
    assert_eq!(plant.health.current(), int(&native["health"]), "{boundary}");
    assert_eq!(
        plant.building_power_health_sample(),
        Some(int(&native["sampled_health"])),
        "{boundary}"
    );
    assert_power(sim, owner, native, &boundary);
    assert_eq!(
        crate::sim::radar::has_radar_for_owner(sim, rules, "Americans"),
        native["radar_available"] == 1,
        "{boundary}: local derived radar projection"
    );
    assert_eq!(
        sim.houses[&owner].eva_low_power_guard(),
        native["eva_guard"] == 1,
        "{boundary}: local EVA guard"
    );
    let factory = sim.production.factories().iter_insertion_ordered()[0];
    let expected = &native["factory"];
    assert_eq!(
        i32::from(factory.progress()),
        int(&expected["stage"]),
        "{boundary}: stage"
    );
    assert_eq!(
        i32::from(factory.step_rate_frames()),
        int(&expected["rate"]),
        "{boundary}: rate"
    );
    assert_eq!(
        factory.step_timer().start_frame(),
        int(&expected["timer_start"]),
        "{boundary}: timer start"
    );
    assert_eq!(
        factory.step_timer().duration(),
        int(&expected["timer_duration"]),
        "{boundary}: armed duration"
    );
    assert_eq!(
        factory.balance(),
        int(&expected["balance"]),
        "{boundary}: balance"
    );
    assert_eq!(
        factory.on_hold(),
        expected["on_hold"] == true,
        "{boundary}: cash hold"
    );
    assert_eq!(
        factory.suspended(),
        expected["suspended"] == true,
        "{boundary}: suspended"
    );
    assert_eq!(
        sim.houses[&owner].economy().credits(),
        int(&expected["credits"]),
        "{boundary}: credits"
    );
    assert_eq!(
        sim.houses[&owner].economy().spent_credits(),
        int(&expected["spent"]),
        "{boundary}: spending"
    );
}
