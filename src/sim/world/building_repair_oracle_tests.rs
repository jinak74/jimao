use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::Health;
use crate::sim::components::BuildingUp;
use crate::sim::estimated_health::EstimatedHealth;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::{HouseDifficulty, HouseState};
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
use crate::sim::production::{self, RepairControl};
use crate::sim::rng::SimRng;
use crate::sim::timer::CdTimer;
use crate::sim::world::sim_navigation_rebuild::path_grid_snapshot;
use crate::sim::world::{SimSoundEvent, Simulation};
use serde_json::{Value, json};

const SOUNDS: [(i64, &str); 2] = [(42, "OracleClick"), (43, "OracleScold")];

fn rules_with_fixed_sounds(root: IniFile, sounds: IniFile) -> RuleSet {
    let mut owner = crate::rules::process_owner::NativeRulesProcessOwner::from_cold_start_sources(
        root,
        None,
        IniFile::empty(),
        std::sync::Arc::new(crate::rules::sound_ini::SoundRegistry::from_ini(&sounds)),
        Default::default(),
    )
    .unwrap();
    owner
        .load_scenario(
            crate::rules::process_owner::NativeScenarioRulesPrefix::NonCampaign(None),
            &IniFile::empty(),
        )
        .unwrap()
        .into_parts()
        .0
}

fn oracle_rules_with_sounds(root: IniFile) -> RuleSet {
    rules_with_fixed_sounds(
        root,
        IniFile::from_str("[SoundList]\n0=OracleClick\n1=OracleScold\n"),
    )
}

#[test]
#[ignore = "slow; CI runs it"]
fn repair_click_retains_the_retail_cue_after_an_unknown_map_override() {

    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(
        &IniFile::from_str("[AudioVisual]\nGenericClick=UnknownRepairClick\n"),
    ) else {
        return;
    };
    let rules = fixture.rules;
    let strength = rules.object("GAPOWR").unwrap().strength;
    let mut sim = Simulation::new();
    let owner = sim.interner.intern("Americans");
    sim.session.set_current_house_for_test(Some(owner));
    sim.houses
        .register(HouseState::new(owner, 0, None, true, 1000, 10));
    let kind = sim.interner.intern("GAPOWR");
    sim.substrate
        .entities
        .insert(GameEntity::new_at_frame_zero_for_test(
            1,
            12,
            12,
            0,
            0,
            owner,
            Health::new(strength / 2),
            kind,
            EntityCategory::Structure,
            0,
            5,
            false,
        ));
    for control in [RepairControl::Start, RepairControl::Stop] {
        sim.sound_events.clear_for_test();
        assert!(production::toggle_repair(
            &mut sim.substrate,
            &sim.interner,
            &sim.session,
            &mut sim.sound_events,
            &sim.houses,
            &rules,
            1,
            control
        ));
        let clicks: Vec<_> = sim
            .sound_events
            .iter()
            .filter_map(|event| match event {
                SimSoundEvent::VocAt {
                    sound_id,
                    audible_to,
                    rx,
                    ry,
                    ..
                } => {
                    assert_eq!(*audible_to, Some([owner, owner]));
                    assert_eq!((*rx, *ry), (12, 12));
                    Some(sound_id.name_in(&rules))
                }
                _ => None,
            })
            .collect();
        assert_eq!(clicks, ["MenuClick"]);
    }
}

fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

fn sounds(rules: &RuleSet, sim: &Simulation, owner: crate::sim::intern::InternedId) -> Vec<Value> {
    sim.sound_events
        .iter()
        .filter_map(|event| match event {
            SimSoundEvent::Repairing { owner: speaker, .. } => {
                assert_eq!(*speaker, owner);
                Some(json!(["eva", "EVA_Repairing", -1, -1]))
            }
            SimSoundEvent::VocAt {
                sound_id,
                audible_to,
                rx,
                ry,
                sub_x,
                sub_y,
                world_z_leptons,
            } => {
                assert_eq!(*audible_to, Some([owner, owner]), "the owner's player");
                let index = SOUNDS
                    .iter()
                    .find(|(_, name)| *name == sound_id.name_in(rules))
                    .map(|(index, _)| *index)
                    .unwrap_or_else(|| panic!("sound {}", sound_id.name_in(rules)));
                Some(json!([
                    "play_at",
                    index,
                    [
                        i32::from(*rx) * 256 + sub_x.to_num::<i32>(),
                        i32::from(*ry) * 256 + sub_y.to_num::<i32>(),
                        world_z_leptons
                    ],
                    0
                ]))
            }
            _ => None,
        })
        .collect()
}

fn native_sounds(row: &Value) -> Vec<Value> {
    row["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event[0] == "eva" || event[0] == "play_at")
        .cloned()
        .collect()
}

fn local_player(input: &Value) -> bool {
    if input["game_mode"].as_i64().unwrap_or(1) != 0 {
        input["player"] == true
    } else {
        input["human"] == true || input["player_control"] == true
    }
}

fn cursors(sim: &Simulation) -> Value {
    let view = sim.scenario_rng.logical_view();
    json!([view.index_a, view.index_b])
}

#[test]
fn the_repair_step_keeps_signed_adds_and_the_live_strength() {
    for (strength, actual, estimate, expected_actual, expected_estimate, repairing) in [
        (100_000, 70_000, -20, 70_004, -16, true),
        (
            i32::MAX,
            i32::MAX - 1,
            i32::MAX - 2,
            i32::MIN + 2,
            i32::MIN + 1,
            true,
        ),
        (-10, -20, -50, -16, -46, true),
        (-10, -12, -50, -10, -10, false),
        (100, 100, -50, 100, 100, false),
    ] {
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nRepairStep=4\n[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
             [BuildingTypes]\n0=GAPOWR\n[GAPOWR]\nStrength={strength}\nCost=800\n",
        )))
        .unwrap();
        let mut sim = Simulation::new();
        let owner = sim.interner.intern("Americans");
        sim.houses
            .register(HouseState::new(owner, 0, None, true, 1000, 10));
        let kind = sim.interner.intern("GAPOWR");
        let mut building = GameEntity::new_at_frame_zero_for_test(
            1,
            10,
            10,
            0,
            0,
            owner,
            Health::new(actual),
            kind,
            EntityCategory::Structure,
            0,
            5,
            false,
        );
        building.estimated_health = EstimatedHealth::from_raw(estimate);
        building.building.repairing.set_for_test(true);
        sim.substrate.entities.insert(building);
        production::update_repair_and_power(
            &mut sim,
            &rules,
            1,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let building = sim.substrate.entities.get(1).unwrap();
        assert_eq!(
            (
                building.health.current(),
                building.estimated_health.get(),
                building.building.repairing.is_on()
            ),
            (expected_actual, expected_estimate, repairing),
            "strength={strength} actual={actual}"
        );
    }
}

#[test]
fn a_sale_s_first_visit_stops_the_repair() {
    let overlay = crate::sim::tiberium::test_support::overlay_registry();
    for repairing in [true, false] {
        let mut s = super::refinery_dock_oracle_tests::scene(&json!({
            "mission": "guard",
            "balance": 100_000,
        }));
        s.rules.general.generic_click_sound = Some(SOUNDS[0].1.to_string());

        s.rules.set_buildup_control_for_test("GAREFN", [0, 3, 2]);
        let building = s.other;
        let strength = s
            .sim
            .object_type(
                s.sim.substrate.entities.get(building).unwrap().type_ref(),
                &s.rules,
            )
            .unwrap()
            .strength;
        let entity = s.sim.substrate.entities.get_mut(building).unwrap();
        entity.health.set_for_test(strength / 2);
        entity.building.repairing.set_for_test(repairing);
        let sale_order = crate::sim::command::CommandEnvelope::new(
            s.sim.substrate.entities.get(building).unwrap().owner(),
            s.sim.session.tick() + 1,
            crate::sim::command::Command::SellBuilding {
                entity_id: building,
            },
        );
        let mut frames = Vec::new();
        for index in 0..2 {
            s.sim.sound_events.clear_for_test();
            let grid = path_grid_snapshot(&s.sim.path_grid);
            let commands = if index == 0 {
                std::slice::from_ref(&sale_order)
            } else {
                &[]
            };
            let tick =
                s.sim
                    .advance_tick(commands, Some(&s.rules), grid.as_deref(), Some(overlay), 67);
            if index == 0 {
                assert_eq!(tick.executed_commands, 1);
            }
            let entity = s.sim.substrate.entities.get(building).unwrap();
            let clicks = s
                .sim
                .sound_events
                .iter()
                .filter(|event| {
                    matches!(event, SimSoundEvent::VocAt { sound_id, .. } if sound_id.name_in(&s.rules) == SOUNDS[0].1)
                })
                .count();
            frames.push((
                entity.mission.handler_state(),
                entity.building.repairing.is_on(),
                clicks,
            ));
        }
        let (order, visit) = (frames[0], frames[1]);
        assert_eq!(
            order,
            (0, repairing, 0),
            "repairing {repairing}: the order's frame"
        );
        assert_eq!(
            visit,
            (1, false, usize::from(repairing)),
            "repairing {repairing}: the first visit"
        );
    }
}

#[test]
fn ares_broke_human_repair_stays_on_without_repair_stop() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    for (human, repairing) in [(true, true), (false, false)] {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nRepairStep=4\nRepairStopOnInsufficientFunds=no\n[InfantryTypes]\n\
             [VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n0=GAPOWR\n\
             [GAPOWR]\nStrength=1000\nCost=800\n",
        ))
        .unwrap();
        let mut sim = Simulation::new();
        let owner = sim.interner.intern("Americans");
        sim.houses
            .register(HouseState::new(owner, 0, None, human, 0, 10));
        let kind = sim.interner.intern("GAPOWR");
        let mut building = GameEntity::new_at_frame_zero_for_test(
            1,
            10,
            10,
            0,
            0,
            owner,
            Health::new(500),
            kind,
            EntityCategory::Structure,
            0,
            5,
            false,
        );
        building.building.repairing.set_for_test(true);
        sim.substrate.entities.insert(building);
        production::update_repair_and_power(
            &mut sim,
            &rules,
            1,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let building = sim.substrate.entities.get(1).unwrap();
        assert_eq!(
            (
                building.health.current(),
                building.building.repairing.is_on()
            ),
            (500, repairing),
            "human={human}"
        );
    }
}

#[test]
fn buildings_wanting_repair_are_the_damaged_idle_ones_the_owner_can_pay_for() {
    let Some(fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = fixture.rules;
    let strength = rules.object("GAPOWR").unwrap().strength;
    let wanting = |credits: i32| {
        let mut sim = Simulation::new();
        let owner = sim.interner.intern("Americans");
        let other = sim.interner.intern("Russians");
        sim.houses
            .register(HouseState::new(owner, 0, None, true, credits, 10));
        sim.houses
            .register(HouseState::new(other, 0, None, true, 1000, 10));
        let kind = sim.interner.intern("GAPOWR");

        for (id, house, health) in [
            (1, owner, strength / 2),
            (2, owner, strength),
            (3, owner, strength / 2),
            (4, other, strength / 2),
        ] {
            sim.substrate
                .entities
                .insert(GameEntity::new_at_frame_zero_for_test(
                    id,
                    12 + id as u16 * 4,
                    12,
                    0,
                    0,
                    house,
                    Health::new(health),
                    kind,
                    EntityCategory::Structure,
                    0,
                    5,
                    false,
                ));
        }
        sim.substrate
            .entities
            .get_mut(3)
            .unwrap()
            .building
            .repairing
            .set_for_test(true);
        production::buildings_wanting_repair(
            &sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            &rules,
            owner,
        )
    };
    assert_eq!(wanting(1000), [1]);

    assert!(wanting(0).is_empty());

    let step = production::repair_step_cost(&rules, rules.object("GAPOWR").unwrap());
    assert!(wanting(2 * step - 1).is_empty());
    assert_eq!(wanting(2 * step), [1]);
}
