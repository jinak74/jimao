use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::capture_manager::MindControlLink;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::world::shroud_refresh::human_player_client_set;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_state_access::install_session_admission;
use crate::sim::world::world_commands::can_select_object;
use serde_json::Value;

const ACTOR: u64 = 70;

fn fixture(input: &Value) -> (Simulation, RuleSet) {
    let profile = match input["profile"].as_str().unwrap() {
        "factory" => "Factory=UnitType\n",
        "barracks" => "Factory=InfantryType\n",
        "repair" => "UnitRepair=yes\n",
        "cloning" => "Cloning=yes\n",
        "construction_yard" => "ConstructionYard=yes\n",
        "ordinary" => "",
        "aircraft_factory" => {
            assert_eq!(input["factory_value"], 3);
            "Factory=AircraftType\n"
        }
        other => panic!("unknown native building profile {other}"),
    };
    let undeploy = if input["undeploy"] == true {
        "UndeploysInto=VEHICLE\n"
    } else {
        ""
    };
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[BuildingTypes]\n0=BUILDING\n[VehicleTypes]\n0=VEHICLE\n\
         [BUILDING]\nStrength=1000\nSelectable=yes\n{profile}{undeploy}\
         [VEHICLE]\nStrength=100\nSpeed=4\n"
    )))
    .unwrap();
    let mut sim = Simulation::with_seed(31);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    let owner = sim.intern("Americans");
    let mut house = HouseState::new(
        owner,
        0,
        None,
        input["human"].as_bool().unwrap_or(true),
        0,
        1,
    );
    house.set_player_control_for_test(input["player_control"].as_bool().unwrap_or(false));
    sim.houses.register(house);
    sim.session.set_current_house_for_test(Some(owner));
    sim.session.set_game_mode(
        crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(
            input["session_mode"].as_u64().unwrap_or(0) != 0,
        ),
    );
    sim.session.game_options_mut_for_test().mcv_redeploy =
        input["mcv_redeploy"].as_bool().unwrap_or(false);
    let mut actor = GameEntity::test_default_of_category(
        ACTOR,
        "BUILDING",
        "Americans",
        10,
        20,
        EntityCategory::Structure,
    );
    actor.set_owner_for_test(owner);
    actor.set_type_ref_for_test(sim.intern("BUILDING"));

    actor
        .lifecycle
        .set_in_limbo_for_test(input["limbo"].as_bool().unwrap_or(false));
    if input["mind_controlled"] == true {

        actor.seldom.mind_control = MindControlLink::controlled_by_for_test(ACTOR + 1);
    }
    sim.substrate.entities.insert(actor);
    (sim, rules)
}

#[test]
fn native_player_identity_is_independent_of_the_discovery_policy() {
    use crate::sim::scenario_session::ScenarioGameMode::{Campaign, Skirmish};

    let mut sim = Simulation::new();
    let player = sim.intern("Americans");
    sim.houses
        .register(HouseState::new(player, 0, None, true, 0, 1));
    sim.session.set_current_house_for_test(Some(player));
    let scripted = sim.intern("Russians");
    let mut house = HouseState::new(scripted, 1, None, false, 0, 1);
    house.set_player_control_for_test(true);
    sim.houses.register(house);

    let campaign = Campaign
        .stock_rule_policy(None)
        .with_uses_campaign_discovery(false)
        .with_counts_player_control_as_human(false);
    install_session_admission(
        &mut sim.session,
        &mut sim.mapgen_rng,
        Campaign,
        None,
        campaign,
    );
    assert!(house_is_human_player(&sim.session, &sim.houses, scripted));
    assert_eq!(
        *human_player_client_set(&sim.session, &sim.houses, &sim.reveal_viewers, scripted),
        [player]
    );

    let skirmish = Skirmish
        .stock_rule_policy(None)
        .with_uses_campaign_discovery(true);
    install_session_admission(
        &mut sim.session,
        &mut sim.mapgen_rng,
        Skirmish,
        None,
        skirmish,
    );
    assert!(!house_is_human_player(&sim.session, &sim.houses, scripted));
    assert!(
        human_player_client_set(&sim.session, &sim.houses, &sim.reveal_viewers, scripted)
            .is_empty()
    );
}
