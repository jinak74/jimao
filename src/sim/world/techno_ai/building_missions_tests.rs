use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::*;
use crate::map::resolved_terrain::test_flat_ground_grid;
use crate::rules::ini_parser::IniFile;
use crate::sim::combat::TargetKind;
use crate::sim::combat::receiver_fixture::with_building_fire_stub;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::game_entity::GameEntity;
use crate::sim::mission::MissionDispatchTimer;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::rng::SimRng;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::sim::world::world_spawn::building_enter_idle_mode;

#[path = "building_wall_target_tests.rs"]
mod wall_targets;

pub(super) const FRAME: u32 = 200;

pub(super) const CODES: [FireError; 12] = [
    FireError::Ok,
    FireError::Ammo,
    FireError::Facing,
    FireError::Rearm,
    FireError::Rotating,
    FireError::Illegal,
    FireError::Cant,
    FireError::Moving,
    FireError::Range,
    FireError::Cloaked,
    FireError::Busy,
    FireError::MustDeploy,
];

fn rules(guard_aa_rate: &str, rof: u32) -> RuleSet {
    rules_with_turret(guard_aa_rate, rof, false)
}

fn rules_with_turret(guard_aa_rate: &str, rof: u32, has_turret: bool) -> RuleSet {
    RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[Guard]\nRate=.030\nAARate={guard_aa_rate}\n\
         [Sticky]\nRate=.016\nAARate=.016\n\
         [Attack]\nRate=.016\nAARate=.016\n\
         [BuildingTypes]\n0=DEF\n1=TDEF\n2=EMPDEF\n3=AADEF\n4=PDEF\n5=HUT\n6=DEPOT\n\
         7=FACTORY\n8=SHED\n\
         [DEF]\nStrength=1000\nArmor=concrete\nFoundation=1x1\nPrimary=Gun\n\
         CanPassiveAquire=no\nTurret={has_turret}\n\
         [TDEF]\nImage=TDEFART\nStrength=1000\nArmor=concrete\nFoundation=1x1\nPrimary=Gun\n\
         Turret=yes\nROT=5\n\
         [EMPDEF]\nStrength=1000\nArmor=concrete\nFoundation=1x1\nPrimary=Gun\nEMPulseCannon=yes\n\
         [AADEF]\nStrength=1000\nArmor=concrete\nFoundation=1x1\nPrimary=Flak\n\
         [PDEF]\nStrength=1000\nArmor=concrete\nFoundation=1x1\nPrimary=Gun\nPowered=yes\n\
         Power=-50\n\
         [HUT]\nStrength=1000\nArmor=wood\nFoundation=2x2\nHasStupidGuardMode=no\n\
         [DEPOT]\nStrength=1000\nArmor=wood\nFoundation=2x2\nUnitRepair=yes\n\
         HasStupidGuardMode=no\n\
         [FACTORY]\nStrength=1000\nArmor=wood\nFoundation=2x2\nWeaponsFactory=yes\n\
         HasStupidGuardMode=no\n\
         [SHED]\nStrength=1000\nArmor=wood\nFoundation=1x1\n\
         [Gun]\nDamage=10\nROF={rof}\nRange=6\nProjectile=Shell\nWarhead=AP\n\
         [Flak]\nDamage=10\nROF={rof}\nRange=6\nProjectile=FlakShell\nWarhead=AP\n\
         [Shell]\nAG=yes\n\
         [FlakShell]\nAA=yes\nAG=no\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
    )))
    .unwrap()
}

fn with_delayed_fire(mut rules: RuleSet, delay: i64) -> RuleSet {
    let art = crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str(&format!(
        "[TDEFART]\nIsAnimDelayedFire=yes\nDelayedFireDelay={delay}\n"
    )));
    rules.install_art_data(art);
    rules
}

pub(super) fn fixture(
    rules: &RuleSet,
    kind: &str,
    target_cell: (u16, u16),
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
        test_flat_ground_grid(16),
    );
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    let building = sim.spawn_object(kind, "Americans", 5, 5, 0, rules).unwrap();
    let target = sim
        .spawn_object("SHED", "Russians", target_cell.0, target_cell.1, 0, rules)
        .unwrap();
    sim.session.set_binary_frame_for_test(FRAME);
    (sim, building, target)
}

pub(super) fn mission_of(name: &str) -> MissionId {
    match name {
        "none" => MissionId::NONE,
        "attack" => MissionId::from_known(MissionType::Attack),
        "guard" => MissionId::from_known(MissionType::Guard),
        "sticky" => MissionId::from_known(MissionType::Sticky),
        "selling" => MissionId::from_known(MissionType::Selling),
        "area_guard" => MissionId::from_known(MissionType::AreaGuard),
        "construction" => MissionId::from_known(MissionType::Construction),
        "wait" => MissionId::from_known(MissionType::Deliberate),
        other => panic!("unexpected mission {other}"),
    }
}

fn set_mission(sim: &mut Simulation, id: u64, mission: MissionId, status: u32) {
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    entity.mission.apply_test_fixture(MissionTestFixture {
        current: mission,
        suspended: MissionId::NONE,
        queued: MissionId::NONE,
        movement_bypass_latch: 0,
        handler_state: status,
        mission_start_frame: FRAME,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::from_raw(FRAME as i32, 0),
    });
    entity.mission_leaf.set_building_ready_latch(0);
}

pub(super) fn aim_at(sim: &mut Simulation, id: u64, target: u64) {
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .attack_target
        .set_for_test(Some(TargetKind::Entity(target)));
}

fn ready_latch(sim: &Simulation, id: u64) -> u8 {
    sim.substrate
        .entities
        .get(id)
        .unwrap()
        .mission_leaf
        .as_building()
        .unwrap()
        .ready_latch()
}

fn with_draws(sim: &mut Simulation, row: &Value, call: impl FnOnce(&mut Simulation) -> i32) -> i32 {
    let name = &row["input"]["name"];

    let advance = |before: [i64; 2], after: [i64; 2]| {
        [0, 1].map(|index| (after[index] - before[index]).rem_euclid(250))
    };
    let native = |key: &str| {
        let pair = &row["random_indices"][key];
        [0, 1].map(|index| pair[index].as_i64().unwrap())
    };
    let indices = |sim: &Simulation| {
        let state = sim.scenario_rng.logical_state();
        [i64::from(state.index_a), i64::from(state.index_b)]
    };
    let before = indices(sim);
    let mut expected = sim.scenario_rng.clone();
    for draw in row["draws"].as_array().unwrap() {
        assert_eq!(draw, &serde_json::json!(["random_ranged", 0, 2]));
        expected.next_range_u32_inclusive(0, 2);
    }
    let returns = call(sim);
    assert_eq!(
        sim.scenario_rng.logical_state(),
        expected.logical_state(),
        "{name} draws"
    );
    assert_eq!(
        advance(before, indices(sim)),
        advance(native("before"), native("after")),
        "{name} raw draws"
    );
    returns
}

fn assert_state(sim: &Simulation, id: u64, target: u64, row: &Value) {
    let name = &row["input"]["name"];
    let entity = sim.substrate.entities.get(id).unwrap();
    assert_eq!(
        entity.mission.current(),
        mission_of(row["mission"].as_str().unwrap()),
        "{name} mission"
    );
    assert_eq!(row["queued"], "none", "{name}");
    assert_eq!(entity.mission.queued(), MissionId::NONE, "{name} queue");
    assert_eq!(
        u64::from(entity.mission.handler_state()),
        row["status"].as_u64().unwrap(),
        "{name} status"
    );
    assert_eq!(
        u64::from(ready_latch(sim, id)),
        row["ready"].as_u64().unwrap(),
        "{name} +0x6DD"
    );
    assert_eq!(
        entity.attack_target.target(),
        row["target"].as_str().map(|_| TargetKind::Entity(target)),
        "{name} target"
    );
    assert_eq!(
        u64::from(entity.mission.ai_counter()),
        row["counter"].as_u64().unwrap(),
        "{name} +0xC4"
    );
    assert_eq!(
        u64::from(entity.mission.mission_start_frame()),
        row["mission_start"].as_u64().unwrap(),
        "{name} mission start"
    );
}

fn called(row: &Value, name: &str) -> bool {
    row["calls"]
        .as_array()
        .unwrap()
        .iter()
        .any(|call| call[0] == name)
}

fn object_ai_visit(sim: &mut Simulation, id: u64, rules: &RuleSet) {
    sim.object_ai_visit_one(id, Some(rules), &mut ObjectAiCtx::default());
}

fn assert_hidden_startup_state(sim: &Simulation, id: u64, expected: &Value, context: &str) {
    let entity = sim.substrate.entities.get(id).unwrap();
    assert_eq!(
        entity.mission.current(),
        mission_of(expected["mission"].as_str().unwrap()),
        "{context} mission"
    );
    assert_eq!(
        entity.mission.queued(),
        mission_of(expected["queued"].as_str().unwrap()),
        "{context} queued mission"
    );
    for (key, actual) in [
        ("ready", i64::from(ready_latch(sim, id))),
        ("status", i64::from(entity.mission.handler_state())),
        ("counter", i64::from(entity.mission.ai_counter())),
        (
            "mission_start",
            i64::from(entity.mission.mission_start_frame()),
        ),
        ("bstate", i64::from(entity.building_body_state().unwrap())),
        (
            "queued_bstate",
            i64::from(entity.queued_building_body_state().unwrap()),
        ),
    ] {
        assert_eq!(actual, expected[key].as_i64().unwrap(), "{context} {key}");
    }
    let timer = entity.mission.dispatch_timer();
    assert_eq!(
        serde_json::json!([timer.start_frame(), timer.delay()]),
        expected["timer"],
        "{context} mission timer"
    );
    assert!(expected["target"].is_null());
    assert_eq!(entity.attack_target.target(), None, "{context} target");
}

fn hidden_startup_rng(sim: &Simulation) -> Value {
    serde_json::json!({
        "main": sim.main_rng.native_state_hex(),
        "scenario": sim.scenario_rng.native_state_hex(),
        "mapgen": sim.mapgen_rng.native_state_hex(),
    })
}

#[test]
fn the_update_tail_drops_a_target_out_of_range() {
    let rules = rules(".016", 20);
    let (mut sim, building, target) = fixture(&rules, "DEF", (15, 5));
    aim_at(&mut sim, building, target);
    range_drop(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &sim.power_states,
        building,
        &rules,
    );
    sim.apply_call_follow_ups_for_test(&rules);
    assert!(
        sim.substrate
            .entities
            .get(building)
            .unwrap()
            .attack_target
            .target()
            .is_none()
    );

    let (mut sim, building, target) = fixture(&rules, "DEF", (8, 5));
    aim_at(&mut sim, building, target);
    range_drop(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &sim.power_states,
        building,
        &rules,
    );
    sim.apply_call_follow_ups_for_test(&rules);
    assert!(
        sim.substrate
            .entities
            .get(building)
            .unwrap()
            .attack_target
            .target()
            .is_some()
    );
}

enum Event {
    Acquire,
    Lose,
    Order,
}

#[test]
fn retail_building_mission_inputs() {
    let Some((rules_ini, _)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
        return;
    };
    let rules = RuleSet::from_ini(&rules_ini).unwrap();
    let buildings: Vec<&crate::rules::object_type::ObjectType> = rules
        .building_ids
        .iter()
        .filter_map(|id| rules.object(id))
        .collect();
    let entities = crate::sim::entity_store::EntityStore::new();
    let interner = crate::sim::intern::test_interner();
    let armed = |obj: &crate::rules::object_type::ObjectType| {
        let entity = GameEntity::test_default_of_category(
            1,
            &obj.id,
            "Americans",
            1,
            1,
            EntityCategory::Structure,
        );
        combat_weapon::is_armed(&entity, obj, &entities, &rules, &interner)
    };
    let cleared: BTreeSet<&str> = buildings
        .iter()
        .filter(|obj| !obj.has_stupid_guard_mode)
        .map(|obj| obj.id.as_str())
        .collect();
    assert_eq!(
        cleared,
        BTreeSet::from([
            "AMRADR", "ATESLA", "GAAIRC", "GADEPT", "GAPILL", "NADEPT", "NAFLAK", "NALASR",
            "NAMISL", "NASAM", "NATBNK", "TESLA", "YADEPT", "YAGGUN",
        ])
    );
    let unarmed: BTreeSet<&str> = buildings
        .iter()
        .filter(|obj| !obj.has_stupid_guard_mode && !armed(obj))
        .map(|obj| obj.id.as_str())
        .collect();
    assert_eq!(
        unarmed,
        BTreeSet::from([
            "AMRADR", "GAAIRC", "GADEPT", "NADEPT", "NAMISL", "NATBNK", "YADEPT"
        ])
    );

    for id in &unarmed {
        assert!(!rules.object(id).unwrap().has_turret, "{id}");
    }

    let garrisons: Vec<_> = buildings.iter().filter(|obj| obj.can_be_occupied).collect();
    assert!(!garrisons.is_empty());
    for obj in garrisons {
        assert!(
            !(obj.absorbs_passengers() || obj.weapons_factory || obj.gap_generator),
            "{}",
            obj.id
        );
    }
    for obj in &buildings {
        let id = obj.id.as_str();
        assert!(!(obj.weapons_factory && !obj.has_stupid_guard_mode), "{id}");
        assert!(!obj.tick_tank && !obj.artillary, "{id}");
        assert!(!(armed(obj) && obj.super_weapon.is_some()), "{id}");
        let sam = rules_ini.section_or_empty(id).read_bool("SAM", false);
        assert!(!sam, "{id}");
    }
}

#[test]
fn retail_bunker_and_airfield_guard_answer_a_contact_without_a_draw() {
    let Some((rules_ini, _)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
        return;
    };
    let rules = RuleSet::from_ini(&rules_ini).unwrap();
    for (kind, unit_kind, owner) in [
        ("NATBNK", "HTNK", "Russians"),
        ("GAAIRC", "ORCA", "Americans"),
    ] {
        for in_enter in [true, false] {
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
                test_flat_ground_grid(16),
            );
            crate::sim::arena_fixture::supply_native_map(&mut sim);
            let building = sim.spawn_object(kind, owner, 5, 5, 0, &rules).unwrap();
            let unit = sim
                .spawn_object(unit_kind, owner, 10, 10, 0, &rules)
                .unwrap();
            sim.session.set_binary_frame_for_test(FRAME);
            set_mission(
                &mut sim,
                building,
                MissionId::from_known(MissionType::Guard),
                1,
            );
            let centre = crate::sim::movement::ground_pose::object_get_coords(
                sim.substrate.entities.get(building).unwrap(),
                sim.resolved_terrain.as_ref(),
            );
            let mission = if in_enter {
                MissionType::Enter
            } else {
                MissionType::Guard
            };
            let entity = sim.substrate.entities.get_mut(unit).unwrap();
            entity.position.set_rx_for_test((centre.x / 256) as u16);
            entity.position.set_ry_for_test((centre.y / 256) as u16);
            entity
                .position
                .set_sub_x_for_test(crate::util::fixed_math::SimFixed::from_num(centre.x % 256));
            entity
                .position
                .set_sub_y_for_test(crate::util::fixed_math::SimFixed::from_num(centre.y % 256));
            entity.position.set_exact_z_leptons_for_test(Some(centre.z));
            entity.mission.apply_test_fixture(MissionTestFixture {
                current: MissionId::from_known(mission),
                suspended: MissionId::NONE,
                queued: MissionId::NONE,
                movement_bypass_latch: 0,
                handler_state: 0,
                mission_start_frame: FRAME,
                ai_counter: 0,
                dispatch_timer: MissionDispatchTimer::from_raw(FRAME as i32, 0),
            });
            entity.seldom.radio_contacts.insert(building).unwrap();
            sim.substrate
                .entities
                .get_mut(building)
                .unwrap()
                .seldom
                .radio_contacts
                .insert(unit)
                .unwrap();
            let mut expected = sim.scenario_rng.clone();
            let returns = mission_guard(
                &mut sim,
                building,
                &rules,
                &mut crate::sim::world::ObjectAiCtx::default(),
            );
            let queued = sim
                .substrate
                .entities
                .get(building)
                .unwrap()
                .mission
                .queued();
            if in_enter {
                assert_eq!(returns, 1, "{kind}");
                assert_eq!(queued, MissionId::from_known(MissionType::Repair), "{kind}");
            } else {
                let jitter = expected.next_range_u32_inclusive(0, 2) as i32;
                let rate = rules.mission_control.rate_frames(MissionType::Guard);
                assert_eq!(returns, rate * 3 + jitter, "{kind}");
                assert_eq!(queued, MissionId::NONE, "{kind}");
            }
            assert_eq!(
                sim.scenario_rng.logical_state(),
                expected.logical_state(),
                "{kind} in Enter {in_enter}"
            );
        }
    }
}

#[test]
fn retail_airfield_alternates_guard_and_repair_for_a_stopped_contact_in_enter() {
    let Some((rules_ini, _)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
        return;
    };
    let rules = RuleSet::from_ini(&rules_ini).unwrap();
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
        test_flat_ground_grid(16),
    );
    crate::sim::arena_fixture::supply_native_map(&mut sim);
    let airfield = sim
        .spawn_object("GAAIRC", "Americans", 5, 5, 0, &rules)
        .unwrap();
    let harrier = sim
        .spawn_object("ORCA", "Americans", 10, 10, 0, &rules)
        .unwrap();
    for _ in 0..5 {
        sim.advance_tick(&[], Some(&rules), None, None, 67);
    }
    let now = sim.session.binary_frame();
    let entity = sim.substrate.entities.get_mut(harrier).unwrap();

    entity.mission.apply_test_fixture(MissionTestFixture {
        current: MissionId::from_known(MissionType::Enter),
        suspended: MissionId::NONE,
        queued: MissionId::NONE,
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: now,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::from_raw(now as i32, 100_000),
    });
    entity.ammo_mut().unwrap().set_current_for_test(0);
    entity.seldom.radio_contacts.insert(airfield).unwrap();
    sim.substrate
        .entities
        .get_mut(airfield)
        .unwrap()
        .seldom
        .radio_contacts
        .insert(harrier)
        .unwrap();
    let mut expected = sim.scenario_rng.clone();
    let mut visits = Vec::new();
    for _ in 0..200 {
        let now = sim.session.binary_frame();
        let building = sim.substrate.entities.get(airfield).unwrap();
        let visit = building
            .mission_handler_due(now)
            .then(|| building.mission.current().known())
            .flatten();
        if visit == Some(MissionType::Guard) {
            expected.next_range_u32_inclusive(0, 2);
        }
        if visit.is_some() || !visits.is_empty() {
            visits.push(visit);
        }
        sim.advance_tick(&[], Some(&rules), None, None, 67);
        assert_eq!(
            sim.scenario_rng.logical_state(),
            expected.logical_state(),
            "frame {now}"
        );
        if visits.len() == 7 {
            break;
        }
    }
    let (guard, repair) = (Some(MissionType::Guard), Some(MissionType::Repair));
    assert_eq!(visits, [guard, repair, guard, repair, guard, repair, guard]);
    let building = sim.substrate.entities.get(airfield).unwrap();
    assert_eq!(building.mission.current().known(), repair);
    let entity = sim.substrate.entities.get(harrier).unwrap();
    assert_eq!(entity.mission.current().known(), Some(MissionType::Enter));
    assert!(building.seldom.radio_contacts.contains(harrier));
}

fn retail_dustbowl_scenario() -> crate::headless_scenario::HeadlessScenario {
    let dir = std::env::var("RA2_DIR")
        .ok()
        .filter(|path| !path.trim().is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            crate::test_fixture::game_config()
                .expect("set RA2_DIR or provide config.toml for this ignored test")
                .paths
                .ra2_dir
        });
    let mut scenario =
        crate::headless_scenario::load(&dir, "Dustbowl.mmx", 0x00C0_FFEE).expect("Dustbowl loads");
    let crate::sim::runtime::SimRuntime {
        simulation: sim, ..
    } = &mut scenario.runtime;
    for (name, side) in [("Americans", 0), ("Russians", 1)] {
        let house = sim.interner.intern(name);
        sim.houses.get_or_register_for_test(house, || {
            let mut state =
                crate::sim::house_state::HouseState::new(house, side, None, true, 10_000, 10);
            state.initialize_scenario_name(name);
            state
        });
    }
    scenario
}

pub(super) fn retail_dustbowl_defence(
    kind: &str,
    owner: &str,
    enemy: &str,
    mcv: &str,
    west: u16,
) -> (
    crate::headless_scenario::HeadlessScenario,
    u64,
    u64,
    (u16, u16),
) {
    let mut scenario = retail_dustbowl_scenario();
    let crate::sim::runtime::SimRuntime {
        simulation: sim,
        resources,
    } = &mut scenario.runtime;
    let rules = &resources.rules;
    let (defence, truck, x, y) = (40..100_u16)
        .flat_map(|y| (40..100_u16).map(move |x| (x, y)))
        .find_map(|(x, y)| {
            let grid = sim.path_grid()?;
            let terrain = sim.resolved_terrain.as_ref()?;
            let level = terrain.cell(x, y)?.level;
            let open = (x - west..=x + 20).all(|cx| {
                (y - 1..=y + 1).all(|cy| {

                    terrain.cell(cx, cy).is_some_and(|cell| cell.level == level)
                        && grid.cell(cx, cy).is_some_and(|cell| cell.ground_walkable)
                        && sim
                            .overlay_grid
                            .as_ref()
                            .is_some_and(|grid| grid.cell(cx, cy).overlay_id.is_none())
                })
            });
            if !open {
                return None;
            }
            let truck = sim.spawn_object_with_overlay_registry(
                mcv,
                enemy,
                x + 5,
                y,
                0,
                rules,
                resources.rules.overlay_registry(),
            )?;
            let defence = sim
                .spawn_object_with_overlay_registry(
                    kind,
                    owner,
                    x,
                    y,
                    0,
                    rules,
                    resources.rules.overlay_registry(),
                )
                .expect("the defence stands where the MCV does");
            Some((defence, truck, x, y))
        })
        .expect("open level ground for the fight");
    for (plant, house) in [("GAPOWR", "Americans"), ("NAPOWR", "Russians")] {
        (20..120_u16)
            .flat_map(|py| (20..120_u16).map(move |px| (px, py)))
            .filter(|&(px, py)| px.abs_diff(x).max(py.abs_diff(y)) >= 24)
            .find_map(|(px, py)| {
                sim.spawn_object_with_overlay_registry(
                    plant,
                    house,
                    px,
                    py,
                    0,
                    rules,
                    resources.rules.overlay_registry(),
                )
            })
            .unwrap_or_else(|| panic!("room for {plant}"));
    }
    for (house, ally) in [
        ("AMERICANS", "PLAYER"),
        ("PLAYER", "AMERICANS"),
        ("RUSSIANS", "PLAYER"),
        ("PLAYER", "RUSSIANS"),
    ] {
        sim.house_alliances_mut_for_test()
            .entry(house.to_string())
            .or_default()
            .insert(ally.to_string());
    }
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, rules);
    (scenario, defence, truck, (x, y))
}

pub(super) fn retail_frame(
    scenario: &mut crate::headless_scenario::HeadlessScenario,
    orders: Vec<CommandEnvelope>,
) -> crate::sim::world::SimFrameOutput {
    scenario
        .runtime
        .advance_frame(
            &orders,
            crate::headless_scenario::SIM_TICK_MS,
            crate::sim::world::TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("retail frame")
}

fn retail_spawn(
    scenario: &mut crate::headless_scenario::HeadlessScenario,
    kind: &str,
    owner: &str,
    cell: (u16, u16),
) -> u64 {
    let crate::sim::runtime::SimRuntime {
        simulation: sim,
        resources,
    } = &mut scenario.runtime;

    let id = sim
        .spawn_object_with_overlay_registry(
            kind,
            owner,
            cell.0,
            cell.1,
            0,
            &resources.rules,
            resources.rules.overlay_registry(),
        )
        .expect("spawns");
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &resources.rules);
    id
}

pub(super) fn retail_distance(
    scenario: &crate::headless_scenario::HeadlessScenario,
    a: u64,
    b: u64,
) -> i32 {
    let entities = &scenario.sim().substrate.entities;
    let [a, b] = [a, b].map(|id| {
        let coord = crate::sim::movement::ground_pose::position_world_coord(
            &entities.get(id).expect("object lives").position,
        );
        [coord.x, coord.y, coord.z]
    });
    crate::util::native_x87::distance_3d_leptons(a, b)
}

fn retail_defence_guards_attacks_and_returns(
    kind: &str,
    owner: &str,
    enemy: &str,
    mcv: &str,
    infantry: &str,
) {
    let (mut scenario, defence, truck, (x, y)) =
        retail_dustbowl_defence(kind, owner, enemy, mcv, 2);
    let weapon = {
        let rules = &scenario.runtime.resources.rules;
        let weapon = rules
            .object(kind)
            .and_then(|obj| obj.primary().map(str::to_owned))
            .unwrap();
        let spec = rules.weapon(&weapon).unwrap();
        assert_eq!((spec.rof, spec.range_leptons), (26, 1408), "{weapon}");
        weapon
    };
    let mission = |scenario: &crate::headless_scenario::HeadlessScenario| {
        let entity = scenario.sim().substrate.entities.get(defence).unwrap();
        (
            entity.mission.current().known(),
            entity.attack_target.target(),
        )
    };
    {

        let placed = scenario.sim().substrate.entities.get(defence).unwrap();
        assert_eq!(
            placed.mission.current(),
            MissionId::from_known(MissionType::Guard)
        );
        assert_eq!(placed.mission.queued(), MissionId::NONE);
    }
    retail_frame(&mut scenario, Vec::new());
    assert_eq!(mission(&scenario).0, Some(MissionType::Guard));

    let mut shots = Vec::new();
    for frame in 0..900_u32 {
        let output = retail_frame(&mut scenario, Vec::new());
        for event in output
            .fire_events
            .iter()
            .filter(|event| event.attacker_id == defence)
        {
            assert_eq!(scenario.sim().interner.resolve(event.weapon_id), weapon);
            assert_eq!(event.target, TargetKind::Entity(truck));
            assert_eq!(
                mission(&scenario),
                (Some(MissionType::Attack), Some(TargetKind::Entity(truck))),
                "a shot only on Attack"
            );
            shots.push(frame);
        }
        if shots.len() == 12 {
            break;
        }
    }
    let intervals: Vec<u32> = shots.windows(2).map(|pair| pair[1] - pair[0]).collect();
    println!("{kind}: shots at {shots:?}, intervals {intervals:?}");
    assert_eq!(shots.len(), 12, "{kind} acquires the MCV and fires");
    assert!(
        intervals.iter().all(|gap| [27, 29].contains(gap)),
        "{kind} fires every 27 or 29 frames: {intervals:?}"
    );

    let enemy_house = scenario.sim().interner.get(enemy).unwrap();
    let tick = scenario.sim().session.tick();
    retail_frame(
        &mut scenario,
        vec![CommandEnvelope::new(
            enemy_house,
            tick + 1,
            Command::Move {
                entity_id: truck,
                target_rx: x + 17,
                target_ry: y,
            },
        )],
    );
    let mut dropped = None;
    for frame in 0..600_u32 {
        let output = retail_frame(&mut scenario, Vec::new());
        let reach = retail_distance(&scenario, defence, truck);

        if output
            .fire_events
            .iter()
            .any(|event| event.attacker_id == defence)
        {
            assert!(reach <= 1408 + 64, "{kind} fired at {reach} leptons");
        }
        if mission(&scenario).1.is_none() {
            dropped = Some((frame, reach));
            break;
        }
    }
    let (frame, reach) = dropped.expect("the defence drops the MCV");
    println!("{kind}: dropped the MCV {frame} frames after the order, {reach} leptons out");
    assert!(reach > 1408, "{kind} dropped the MCV in range: {reach}");
    for _ in 0..2 {
        retail_frame(&mut scenario, Vec::new());
    }
    assert_eq!(mission(&scenario), (Some(MissionType::Guard), None));

    let grunt = retail_spawn(&mut scenario, infantry, enemy, (x + 3, y));
    let killed = (0..900_u32).find(|_| {
        retail_frame(&mut scenario, Vec::new());
        scenario
            .sim()
            .substrate
            .entities
            .get(grunt)
            .is_none_or(|entity| entity.health.current() == 0)
    });
    assert!(killed.is_some(), "{kind} kills the {infantry}");
    for _ in 0..3 {
        retail_frame(&mut scenario, Vec::new());
    }
    assert_eq!(mission(&scenario), (Some(MissionType::Guard), None));
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn retail_dustbowl_pillbox_guards_attacks_and_returns_to_guard() {
    retail_defence_guards_attacks_and_returns("GAPILL", "Americans", "Russians", "SMCV", "E2");
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn retail_dustbowl_sentry_gun_guards_attacks_and_returns_to_guard() {
    retail_defence_guards_attacks_and_returns("NALASR", "Russians", "Americans", "AMCV", "E1");
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn retail_dustbowl_tesla_coil_charges_before_each_shot() {
    let (mut scenario, coil, truck, _) =
        retail_dustbowl_defence("TESLA", "Russians", "Americans", "AMCV", 2);
    let slots = |scenario: &crate::headless_scenario::HeadlessScenario| {
        let sim = scenario.sim();
        let entity = sim.substrate.entities.get(coil).unwrap();
        let name = |slot: usize| {
            entity.building_art.anim_slots()[slot].map(|anim| {
                sim.interner
                    .resolve(sim.anim(anim).unwrap().type_id())
                    .to_string()
            })
        };
        (name(3), name(10))
    };
    let armed = |scenario: &crate::headless_scenario::HeadlessScenario| {
        let entity = scenario.sim().substrate.entities.get(coil).unwrap();
        entity.building.pending_building_fire.pending().is_some()
    };

    retail_frame(&mut scenario, Vec::new());
    assert_eq!(
        slots(&scenario),
        (None, None),
        "unpowered on its first Update"
    );
    retail_frame(&mut scenario, Vec::new());
    assert_eq!(
        slots(&scenario),
        (Some("NATSLA_A".to_string()), None),
        "the idle anim plays before the first shot"
    );

    let (mut arms, mut shots) = (Vec::new(), Vec::new());
    for frame in 0..400_u32 {
        let was_armed = armed(&scenario);
        let output = retail_frame(&mut scenario, Vec::new());
        if !was_armed && armed(&scenario) {
            assert_eq!(
                slots(&scenario),
                (None, Some("NATSLA_B".to_string())),
                "the charge replaces the idle anim"
            );
            arms.push(frame);
        }
        for event in output
            .fire_events
            .iter()
            .filter(|event| event.attacker_id == coil)
        {
            assert_eq!(event.target, TargetKind::Entity(truck));
            shots.push(frame);
        }
        if shots.len() == 3 {
            break;
        }
    }
    println!("TESLA: armed at {arms:?}, shots at {shots:?}");
    assert_eq!(shots.len(), 3, "the coil acquires the MCV and fires");
    assert_eq!(arms.len(), 3);
    assert!(
        arms.iter().zip(&shots).all(|(arm, shot)| shot - arm == 27),
        "each shot 27 frames after its arming"
    );
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]

fn retail_dustbowl_prism_towers_forward_their_charge() {
    use crate::sim::world::DelayedFire;
    let (mut scenario, master, mcv, (x, y)) =
        retail_dustbowl_defence("ATESLA", "Americans", "Russians", "SMCV", 6);
    let near = retail_spawn(&mut scenario, "ATESLA", "Americans", (x - 4, y));
    let far = retail_spawn(&mut scenario, "ATESLA", "Americans", (x - 6, y));

    {
        let crate::sim::runtime::SimRuntime {
            simulation: sim,
            resources,
        } = &mut scenario.runtime;
        (20..120_u16)
            .flat_map(|py| (20..120_u16).map(move |px| (px, py)))
            .filter(|&(px, py)| px.abs_diff(x).max(py.abs_diff(y)) >= 30)
            .find_map(|(px, py)| {
                sim.spawn_object_with_overlay_registry(
                    "GAPOWR",
                    "Americans",
                    px,
                    py,
                    0,
                    &resources.rules,
                    resources.rules.overlay_registry(),
                )
            })
            .expect("room for a second GAPOWR");
        resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &resources.rules);
    }
    assert!(retail_distance(&scenario, near, mcv) > 2048);
    assert!(retail_distance(&scenario, far, mcv) > 2048);
    {
        let sim = scenario.sim();
        let rules = &scenario.runtime.resources.rules;
        assert_eq!(
            rules.general.prism_support,
            crate::rules::ruleset::PrismSupportRules {
                modifier: 150,
                npatch_modifier: 150,
                max: 8,
                delay: 45,
                duration: 15,
            }
        );
        let americans = sim.interner.get("Americans").expect("interned");
        let list = sim.houses[&americans].base_projection().buildings();
        let order: Vec<u64> = list
            .iter()
            .copied()
            .filter(|id| [master, near, far].contains(id))
            .collect();
        assert_eq!(order, [master, near, far], "House+68 keeps Unlimbo order");
    }

    let fire = |scenario: &crate::headless_scenario::HeadlessScenario, id: u64| {
        scenario
            .sim()
            .substrate
            .entities
            .get(id)
            .unwrap()
            .building
            .pending_building_fire
            .pending()
            .map(|pending| pending.fire)
    };
    let special = |scenario: &crate::headless_scenario::HeadlessScenario, id: u64| {
        let sim = scenario.sim();
        let entity = sim.substrate.entities.get(id).unwrap();
        let name = |slot: usize| {
            entity.building_art.anim_slots()[slot].map(|anim| {
                sim.interner
                    .resolve(sim.anim(anim).unwrap().type_id())
                    .to_string()
            })
        };
        (name(3), name(10))
    };
    let (mut recruits, mut beams, mut arm, mut shot) = (Vec::new(), Vec::new(), None, None);
    for frame in 0..300_u32 {
        let before = [master, near, far].map(|id| fire(&scenario, id));
        let health = scenario
            .sim()
            .substrate
            .entities
            .get(mcv)
            .unwrap()
            .health
            .current();
        let binary_frame = scenario.sim().session.binary_frame() as i32;
        let output = retail_frame(&mut scenario, Vec::new());
        let after = [master, near, far].map(|id| fire(&scenario, id));
        for (index, id) in [master, near, far].into_iter().enumerate() {
            match (before[index], after[index]) {
                (None, Some(DelayedFire::SupportBeam { .. })) => {
                    assert_eq!(special(&scenario, id), (None, Some("GAPRIS_A".into())));
                    recruits.push((frame, id));
                }
                (None, Some(DelayedFire::Weapon(slot))) => {
                    assert_eq!(id, master);
                    assert_eq!(slot, WeaponSlot::Primary);
                    assert_eq!(special(&scenario, id), (None, Some("GAPRIS_A".into())));
                    arm = Some(frame);
                }
                (Some(DelayedFire::SupportBeam { .. }), None) => {
                    let entity = scenario.sim().substrate.entities.get(id).unwrap();
                    assert_eq!(
                        entity.seldom.rearm_timer.timer(),
                        crate::sim::timer::CdTimer::started(binary_frame, 45),
                        "the downtime starts on the beam's frame"
                    );
                    assert_eq!(entity.building.prism_support_count.count(), 0);
                    beams.push((frame, id));
                }
                _ => {}
            }
        }
        for supporter in [near, far] {
            let entity = scenario.sim().substrate.entities.get(supporter).unwrap();
            assert_ne!(
                entity.mission.effective(),
                MissionId::from_known(MissionType::Attack),
                "a supporter stays recruitable"
            );
        }
        if output
            .fire_events
            .iter()
            .any(|event| event.attacker_id == master)
        {
            let after = scenario
                .sim()
                .substrate
                .entities
                .get(mcv)
                .unwrap()
                .health
                .current();
            shot = Some((frame, health - after));
            let entity = scenario.sim().substrate.entities.get(master).unwrap();
            assert_eq!(
                entity.building.prism_support_count.count(),
                0,
                "the bonus restarts the count"
            );
            break;
        }
    }
    println!("PRISM: recruits {recruits:?}, arm {arm:?}, beams {beams:?}, shot {shot:?}");
    let [(first, first_id), (second, second_id)] = recruits[..] else {
        panic!("two recruits, got {recruits:?}");
    };
    assert_eq!((first_id, second_id), (near, far), "nearest first");
    assert_eq!(second, first + 1, "one recruit per visit");
    assert_eq!(
        arm,
        Some(second + 1),
        "the master arms once no tower is left"
    );
    assert_eq!(
        beams,
        [(first + 27, near), (second + 27, far)],
        "a supporter after its master beams 27 frames after its recruitment"
    );
    assert_eq!(shot, Some((second + 1 + 27, 480)));
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn retail_dustbowl_ore_cell_spawn_admission_matches_native_gates() {
    let mut scenario = retail_dustbowl_scenario();
    let crate::sim::runtime::SimRuntime {
        simulation: sim,
        resources,
    } = &mut scenario.runtime;
    let rules = &resources.rules;
    let ore = sim
        .overlay_grid
        .as_ref()
        .expect("retail load resolves overlays");
    for (x, y) in [(69u16, 40u16), (69, 41)] {
        assert!(
            ore.cell(x, y).overlay_id.is_some(),
            "({x},{y}) carries the ore overlay the trace pinned"
        );
    }
    assert!(
        ore.cell(76, 40).overlay_id.is_none(),
        "the open ground east of the field carries no overlay"
    );

    assert!(
        sim.spawn_object_with_map_overlays("GAPILL", "Americans", 69, 40, 0, rules)
            .is_none(),
        "Is_Clear_To_Build refuses a building on an ore overlay"
    );

    let engineer = sim
        .spawn_object_with_map_overlays("E2", "Americans", 69, 40, 0, rules)
        .expect("ore admits infantry through the live overlay table");
    let placed = sim.substrate.entities.get(engineer).unwrap();
    assert_eq!((placed.position.rx(), placed.position.ry()), (69, 40));
    assert!(
        sim.spawn_object_with_map_overlays("SMCV", "Russians", 69, 41, 0, rules)
            .is_some(),
        "ore admits vehicles through the live overlay table"
    );

    assert!(
        sim.spawn_object_with_map_overlays("GAPILL", "Americans", 76, 40, 0, rules)
            .is_some(),
        "overlay-free Rough ground admits a building"
    );
}

#[test]
fn turret_building_opens_slot_9_and_holds_the_frame_of_its_heading() {
    let (mut sim, rules, id) =
        crate::sim::building_art::slot_test_fixture_with("Turret=yes\nTurretAnim=N\n");
    sim.grand_opening(id, false, true, &rules, None, &mut Default::default());
    let turret = sim.entities().get(id).unwrap().building_art.anim_slots()[9].unwrap();
    let held = |sim: &Simulation| {
        let runtime = sim.anim(turret).unwrap().runtime();
        (runtime.current_frame, runtime.frame_step)
    };

    assert_eq!(held(&sim), (28, 0));
    let frame = sim.session.binary_frame();
    sim.substrate
        .entities
        .get_mut(id)
        .unwrap()
        .body_facing
        .snap(0x4000, frame);
    update_animation(&mut sim, id, &rules);
    assert_eq!(held(&sim), (20, 0));
}
