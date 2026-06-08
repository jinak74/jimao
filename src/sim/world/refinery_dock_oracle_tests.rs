use super::lifecycle_tests::common_raw_terrain_cell;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ini_parser::IniFile;
use crate::rules::locomotor_type::MovementZone;
use crate::rules::ruleset::RuleSet;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::components::NavTargetRef;
use crate::sim::miner::{CargoBale, MinerState, ResourceType};
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::FacingClass;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::{PathGrid, zone_map::ZoneGrid};
use crate::sim::radio::{self, RadioMessage, RadioPayload};
use crate::sim::slave_manager::slave_deposit;
use crate::sim::world::Simulation;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::sim::world::sim_state_access::install_session_admission;
use serde_json::Value;
use std::sync::Arc;

pub(super) const RULES: &str = "[VehicleTypes]\n0=HARV\n1=MTNK\n\
    [HARV]\nStrength=1000\nSpeed=4\nROT=5\nHarvester=yes\nDock=GAREFN\nStorage=40\n\
    MovementZone=Crusher\nUnloadingClass=HORV\n\
    Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
    [HORV]\nStrength=1000\nSpeed=4\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
    [MTNK]\nStrength=300\nSpeed=6\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
    [BuildingTypes]\n0=GAREFN\n1=GAREFX\n2=GAOREP\n\
    [GAREFN]\nStrength=900\nRefinery=yes\nDockUnload=yes\nNumberOfDocks=1\n\
    NumberImpassableRows=3\n\
    [GAREFX]\nStrength=900\nRefinery=yes\nNumberOfDocks=1\nNumberImpassableRows=3\n\
    [GAOREP]\nStrength=1000\nOrePurifier=yes\n\
    [Tiberiums]\n0=Riparius\n1=Cruentus\n2=Vinifera\n3=Aboreus\n\
    [Riparius]\nImage=1\nValue=25\n[Cruentus]\nImage=2\nValue=50\n\
    [Vinifera]\nImage=3\nValue=25\n[Aboreus]\nImage=4\nValue=25\n[General]\nHarvesterTooFarDistance=5\nChronoHarvTooFarDistance=50\n\
    PurifierBonus=.25\nAIVirtualPurifiers=4,2,0\n\
    [AudioVisual]\nConditionYellow=50%\n\
    [Guard]\nRate=.030\n[Enter]\nRate=.016\n[Harvest]\nRate=.016\n[Unload]\nRate=.016\n";

const NW: (u16, u16) = (6, 9);
const OTHER_NW: (u16, u16) = (20, 20);

#[test]
fn virtual_purifiers_use_admitted_rules_and_the_raw_human_byte() {
    use crate::sim::house_state::HouseState;
    use crate::sim::miner::miner_system::effective_purifier_count;
    use crate::sim::scenario_session::ScenarioGameMode;

    let rules =
        RuleSet::from_ini(&IniFile::from_str("[General]\nAIVirtualPurifiers=3,3,3\n")).unwrap();
    let campaign = ScenarioGameMode::from_game_mode(0);
    let skirmish = ScenarioGameMode::from_game_mode(5);
    let campaign_rules = campaign.stock_rule_policy(None);
    let custom_rules = campaign_rules.with_uses_ai_economy(true);
    for (mode, policy, human, expected) in [
        (campaign, campaign_rules, false, 0),
        (skirmish, skirmish.stock_rule_policy(None), false, 3),
        (campaign, custom_rules, false, 3),
        (campaign, custom_rules, true, 0),
    ] {
        let mut sim = Simulation::new();
        install_session_admission(&mut sim.session, &mut sim.mapgen_rng, mode, None, policy);
        let owner = sim.intern("Americans");
        let mut house = HouseState::new(owner, 0, None, human, 0, 10);
        house.set_player_control_for_test(true);
        sim.houses.register(house);
        assert_eq!(
            effective_purifier_count(
                &sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.houses,
                &rules,
                owner
            ),
            expected
        );
    }
}

pub(super) struct Scene {
    pub(super) sim: Simulation,
    pub(super) rules: RuleSet,
    pub(super) miner: u64,
    pub(super) refinery: u64,
    pub(super) other: u64,
}

impl Scene {
    pub(super) fn name(&self, id: u64) -> Value {
        match id {
            id if id == self.miner => "miner".into(),
            id if id == self.refinery => "refinery".into(),
            id if id == self.other => "other".into(),
            _ => Value::Null,
        }
    }

    pub(super) fn id(&self, name: &str) -> u64 {
        match name {
            "miner" => self.miner,
            "refinery" => self.refinery,
            "other" => self.other,
            other => panic!("unknown object {other}"),
        }
    }
}

pub(super) fn mission(name: &str) -> MissionType {
    match name {
        "guard" => MissionType::Guard,
        "enter" => MissionType::Enter,
        "harvest" => MissionType::Harvest,
        "return" => MissionType::Return,
        "unload" => MissionType::Unload,
        "selling" => MissionType::Selling,
        other => panic!("unmapped mission {other}"),
    }
}

pub(super) fn cell(v: &Value) -> (u16, u16) {
    (v[0].as_u64().unwrap() as u16, v[1].as_u64().unwrap() as u16)
}

fn world(rules: &RuleSet, ini: &IniFile) -> Simulation {
    world_with(rules, ini, |_| {})
}

pub(super) fn world_with(
    rules: &RuleSet,
    ini: &IniFile,
    edit: impl FnOnce(&mut ResolvedTerrainGrid),
) -> Simulation {
    let mut terrain = ResolvedTerrainGrid::from_cells(
        33,
        33,
        (0..33)
            .flat_map(|y| (0..33).map(move |x| common_raw_terrain_cell(x, y, 0, false)))
            .collect(),
    );

    crate::map::resolved_terrain::install_clear_test_catalog(&mut terrain, 0);
    let terrain_rules = crate::rules::terrain_rules::TerrainRules::from_ini(ini);
    let costs = terrain_rules
        .semantics_for_land_type(0)
        .unwrap()
        .speed_costs;
    for y in 0..33 {
        for x in 0..33 {
            let c = terrain.cell_mut_for_test(x, y).unwrap();
            c.speed_costs = costs;
            c.base_speed_costs = costs;
        }
    }
    edit(&mut terrain);

    let bounds =
        crate::map::playfield::PlayfieldBounds::from_normalized_local_size(12, 0, 0, 32, 32);
    let bridges =
        BridgeRuntimeState::from_resolved_terrain_with_map_size(&terrain, true, 300, (32, 32));
    let path = PathGrid::from_resolved_terrain(&terrain);
    let zones = ZoneGrid::build_with_native_map_context(
        &path,
        &terrain,
        bridges.endpoint_records(),
        Some((32, 32)),
        Some(bounds),
    );
    assert!(zones.hierarchy_for(MovementZone::Normal).is_some());
    let mut sim = Simulation::with_seed(31);
    intern_rule_type_ids(&mut sim.interner, rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, rules);
    *sim.playfield_bounds = Some(bounds);
    *sim.playfield_size_height = Some(32);
    sim.session.set_map_width_for_test(33);
    sim.session.set_map_height_for_test(33);
    *sim.overlay_grid = Some(OverlayGrid::new(33, 33));
    *sim.bridge_state = Some(bridges);
    *sim.zone_grid = Some(zones.into());
    *sim.path_grid = Some(Arc::new(path));
    install_resolved_terrain_for_new_map(
        &mut sim.terrain_objects,
        &mut sim.houses,
        &mut sim.movement_pass_cache,
        &mut sim.resolved_terrain,
        &mut sim.shared_cell_dummy,
        &mut sim.real_cell_bridge_flags_0x1180,
        &mut sim.dynamic_terrain_cells,
        &mut sim.ice_cracks,
        terrain,
    );
    sim
}

pub(super) fn scene(input: &Value) -> Scene {
    let mut text = String::from(RULES);

    if input["harvester"] == false {
        text = text.replacen("Harvester=yes", "Harvester=no", 1);
    }
    if input["weeder"] == true {
        text = text.replacen("[HARV]\n", "[HARV]\nWeeder=yes\n", 1);
    }
    if input["refinery_flag"] == false {
        text = text.replacen(
            "Strength=900\nRefinery=yes\nDockUnload",
            "Strength=900\nDockUnload",
            1,
        );
    }
    if input["weeder_dock"] == true {
        text = text.replacen("[GAREFN]\n", "[GAREFN]\nWeeder=yes\n", 1);
    }

    let wheel = if input["passable"] == serde_json::json!([null]) {
        0
    } else {
        100
    };
    for land in crate::rules::terrain_rules::LandType::ALL.iter().take(9) {
        text.push_str(&format!(
            "[{}]\nFoot=100%\nTrack=100%\nWheel={wheel}%\nBuildable=yes\n",
            land.section_name()
        ));
    }
    if let Some(mult) = input["income_mult"].as_f64() {
        text.push_str(&format!(
            "[Countries]\n0=Americans\n[Americans]\nIncomeMult={mult}\n"
        ));
    }
    let ini = crate::rules::tiberium_type::with_tiberium_image_slots(&IniFile::from_str(&text));
    let art = IniFile::from_str(
        "[GAREFN]\nFoundation=4x3\nQueueingCell=4,1\n[GAREFX]\nFoundation=4x3\nQueueingCell=4,1\n[GAOREP]\nFoundation=2x2\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    scene_with(input, rules, &ini)
}

pub(super) fn scene_with(input: &Value, rules: RuleSet, ini: &IniFile) -> Scene {
    let mut sim = world(&rules, ini);
    let owner = sim.interner.intern("Americans");
    let mut house = crate::sim::house_state::HouseState::new(owner, 0, None, true, 0, 10);
    house.set_is_human_for_test(input["human"].as_bool().unwrap_or(true));
    house.set_player_control_for_test(house.is_human());
    house.set_difficulty_for_test(match input["difficulty"].as_u64().unwrap_or(0) {
        0 => crate::sim::house_state::HouseDifficulty::Hard,
        1 => crate::sim::house_state::HouseDifficulty::Normal,
        _ => crate::sim::house_state::HouseDifficulty::Easy,
    });
    house
        .economy_mut()
        .set_credits_for_test(input["balance"].as_i64().unwrap_or(0) as i32);
    if input["income_mult"].is_number() {
        house.set_country_for_test(Some(owner));
    }
    sim.houses.register(house);
    sim.session.set_game_mode(
        crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(
            input["game_mode"].as_u64().unwrap_or(1) != 0,
        ),
    );
    sim.session
        .set_binary_frame_for_test(input["frame"].as_u64().unwrap_or(200) as u32);
    let dock_type = if input["dock_unload"] == false {
        "GAREFX"
    } else {
        "GAREFN"
    };
    let refinery = sim
        .spawn_object(dock_type, "Americans", NW.0, NW.1, 0, &rules)
        .expect("refinery");
    let other = sim
        .spawn_object("GAREFN", "Americans", OTHER_NW.0, OTHER_NW.1, 0, &rules)
        .expect("other refinery");
    for index in 0..input["purifiers"].as_u64().unwrap_or(0) {
        sim.spawn_object("GAOREP", "Americans", 22 + 3 * index as u16, 3, 0, &rules)
            .expect("purifier");
    }

    let miner_type = input["miner_type"].as_str().unwrap_or("HARV");
    let (x, y) = input.get("miner_cell").map_or((10, 10), cell);
    let relocate = input["unlimbo_at_cell"] != true;
    let (spawn_x, spawn_y) = if relocate { (16, 16) } else { (x, y) };

    let spawn_speed_costs = {
        let cell = sim
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(spawn_x, spawn_y)
            .unwrap();
        let prior = cell.speed_costs;
        cell.speed_costs.wheel = Some(crate::util::native_x87::NativeF32Bits::ONE);
        prior
    };
    let miner = sim
        .spawn_object(miner_type, "Americans", spawn_x, spawn_y, 0, &rules)
        .expect("miner");
    sim.resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(spawn_x, spawn_y)
        .unwrap()
        .speed_costs = spawn_speed_costs;
    if relocate {
        let entity = sim.substrate.entities.get_mut(miner).unwrap();
        entity.position.set_rx_for_test(x);
        entity.position.set_ry_for_test(y);
        let layer = sim
            .substrate
            .occupancy
            .listed_layer(spawn_x, spawn_y, miner)
            .unwrap();
        sim.substrate.occupancy.move_entity(
            spawn_x,
            spawn_y,
            x,
            y,
            miner,
            layer,
            None,
            crate::sim::occupancy::CellListInsertion::PrependNonBuilding,
        );
    }
    let scene = Scene {
        sim,
        rules,
        miner,
        refinery,
        other,
    };
    dress(scene, input)
}

fn dress(mut s: Scene, input: &Value) -> Scene {
    let frame = s.sim.session.binary_frame();
    let (miner, refinery, other) = (s.miner, s.refinery, s.other);

    let current = mission(input["mission"].as_str().unwrap_or("enter"));
    s.sim
        .substrate
        .mission_assign_exact(miner, MissionId::from_known(current), frame)
        .unwrap();
    if let Some(queued) = input["queued"].as_str() {
        mission_queue_exact(
            &s.sim.substrate.occupancy,
            &mut s.sim.substrate.entities,
            &s.sim.interner,
            &s.sim.houses,
            s.sim.resolved_terrain.as_ref(),
            s.sim.session.binary_frame(),
            miner,
            MissionId::from_known(mission(queued)),
            0,
            frame,
            &LiveReadyInputProvider {
                rules: crate::rules::ruleset::RuleSet::empty_for_test(),
            },
        )
        .unwrap();
    }
    let status = input["status"].as_u64().unwrap_or(0) as u32;
    let building_mission = mission(input["refinery_mission"].as_str().unwrap_or("guard"));
    s.sim
        .substrate
        .mission_assign_exact(refinery, MissionId::from_known(building_mission), frame)
        .unwrap();

    let linked = input["linked"].as_bool().unwrap_or(true);
    let (miner_contact, refinery_contact) = if linked {
        (Some(refinery), Some(miner))
    } else {
        (
            input["miner_contact"].as_str().map(|n| s.id(n)),
            input["refinery_contact"].as_str().map(|n| s.id(n)),
        )
    };
    let other_contact = input["other_contact"].as_str().map(|n| s.id(n));
    for (id, contact) in [
        (miner, miner_contact),
        (refinery, refinery_contact),
        (other, other_contact),
    ] {
        let entity = s.sim.substrate.entities.get_mut(id).unwrap();
        entity.seldom.radio_contacts.clear_all();
        if let Some(contact) = contact {
            entity.seldom.radio_contacts.set_slot(0, contact);
        }
    }

    {
        let building = s.sim.substrate.entities.get_mut(refinery).unwrap();
        building
            .health
            .set_for_test(input["refinery_health"].as_i64().unwrap_or(900) as i32);
        if input["online"] == false {
            building.set_temporal_for_test(
                crate::sim::temporal::TemporalState::warped_by_for_test(other),
            );
        }
        if input["refinery_tether"] == true {
            building.seldom.tether.set_for_test(Some(miner));
        }

        if input["production_anim"].as_u64().is_some_and(|a| a != 0) {
            building.building_art.anim_slots_mut_for_test()[8] = Some(u64::MAX - 8);
        }
        if input["special_anim"].as_u64().is_some_and(|a| a != 0) {
            building.building_art.anim_slots_mut_for_test()[10] = Some(u64::MAX - 10);
        }
    }
    if input["west_building"] == false {
        for y in NW.1..NW.1 + 3 {
            for x in NW.0..NW.0 + 4 {
                s.sim.substrate.occupancy.remove(x, y, refinery);
            }
        }
    }

    {
        let entity = s.sim.substrate.entities.get_mut(miner).unwrap();
        entity.mission.set_handler_state(status);
        if input["ready"]
            .as_array()
            .is_some_and(|r| r.first() == Some(&0.into()))
        {

            entity.mission_leaf.set_unit_tracker_byte_18(1);
        }
        if input["miner_tether"] == true {
            entity.seldom.tether.set_for_test(Some(refinery));
        }
        entity
            .turret_rotation_latch
            .set_for_test(input["turret_latch"] == true);
        let raw = input["facing"].as_u64().unwrap_or(0xC000) as u16;
        let mut body = FacingClass::new(raw, 5);
        body.set(raw, frame);
        entity.body_facing = body;

        let raw_stage = input["stage"].as_array().map_or([0, -1, 0, 0], |stage| {
            [
                stage[0].as_i64().unwrap() as i32,
                stage[2].as_i64().unwrap() as i32,
                stage[3].as_i64().unwrap() as i32,
                stage[4].as_i64().unwrap() as i32,
            ]
        });
        entity.install_native_stage_fixture(crate::sim::stage::StageClass::from_native_fixture(
            raw_stage[0],
            0,
            crate::sim::timer::CdTimer::from_raw(raw_stage[1], raw_stage[2]),
            raw_stage[3],
            1,
        ));
    }
    s.sim.substrate.update_miner(miner, |miner_state| {
        miner_state.set_unload_active_for_test(input["unloading"] == true);
        if let Some(storage) = input["storage"].as_array() {
            miner_state.set_cargo_for_test(
                storage
                    .iter()
                    .enumerate()
                    .flat_map(|(slot, amount)| {
                        let tiberium_type = crate::rules::tiberium_type::TiberiumTypeId(slot as u8);
                        let ty = s.rules.tiberium_types.get(tiberium_type).unwrap();
                        std::iter::repeat_n(
                            CargoBale {
                                tiberium_type,
                                resource_type:
                                    crate::sim::tiberium::resource_type_for_tiberium_slot(ty.id),
                                value: ty.value as u16,
                            },
                            amount.as_f64().unwrap() as usize,
                        )
                    })
                    .collect(),
            );
        }
    });
    if let Some(nav) = input.get("nav").filter(|n| !n.is_null()) {
        let nav = cell(nav);
        assert!(s.sim.set_unit_destination(
            miner,
            crate::sim::components::NavTargetRef::cell(nav.0, nav.1),
            &s.rules,
            true,
            &mut crate::sim::world::FrameEffects::default()
        ));
        if input["moving"] != true {
            let entity = s.sim.substrate.entities.get_mut(miner).unwrap();
            crate::sim::movement::track_stop_moving(entity);
        }
    }
    s
}

pub(super) fn sends(s: &Scene) -> Vec<Value> {
    radio::take_transmit_log()
        .into_iter()
        .map(|r| {
            serde_json::json!([
                "send",
                s.name(r.sender_sid),
                r.msg,
                s.name(r.target_sid),
                r.reply
            ])
        })
        .collect()
}

pub(super) fn oracle_sends(row: &Value) -> Vec<Value> {
    row["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e[0] == "send")
        .cloned()
        .collect()
}

pub(super) fn legacy_harvest_sends(s: &Scene) -> Vec<Value> {
    sends(s)
        .into_iter()
        .filter(|event| event[2] != 15)
        .collect()
}

fn compare_state(s: &Scene, row: &Value, context: &str) {
    let expected = &row["state"];
    let miner = s.sim.substrate.entities.get(s.miner).unwrap();
    let refinery = s.sim.substrate.entities.get(s.refinery).unwrap();
    let other = s.sim.substrate.entities.get(s.other).unwrap();
    let idle = row["events"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e[0] == "enter_idle_mode");
    if !idle {

        assert_eq!(
            miner.mission.current().raw() as i64,
            expected["miner_mission"].as_i64().unwrap(),
            "{context}: current mission"
        );
        assert_eq!(
            miner.mission.queued().raw() as i64,
            expected["miner_queued"].as_i64().unwrap(),
            "{context}: queued mission"
        );
    }
    let nav = match miner.navigation.nav_com() {
        Some(NavTargetRef::Cell { rx, ry }) => serde_json::json!([rx, ry]),
        None => Value::Null,
        other => panic!("{context}: non-cell NavCom {other:?}"),
    };
    assert_eq!(nav, expected["miner_nav"], "{context}: NavCom");
    assert_eq!(
        miner
            .seldom
            .radio_contacts
            .slot(0)
            .map_or(Value::Null, |id| s.name(id)),
        expected["miner_contact"],
        "{context}: miner contact"
    );
    assert_eq!(
        refinery
            .seldom
            .radio_contacts
            .slot(0)
            .map_or(Value::Null, |id| s.name(id)),
        expected["refinery_contact"],
        "{context}: refinery contact"
    );
    assert_eq!(
        other
            .seldom
            .radio_contacts
            .slot(0)
            .map_or(Value::Null, |id| s.name(id)),
        expected["other_contact"],
        "{context}: other contact"
    );
    assert_eq!(
        u64::from(miner.seldom.tether.partner().is_some()),
        expected["miner_tether"].as_u64().unwrap(),
        "{context}: miner tether"
    );
    assert_eq!(
        u64::from(refinery.seldom.tether.partner().is_some()),
        expected["refinery_tether"].as_u64().unwrap(),
        "{context}: refinery tether"
    );
    let desired = miner.body_facing.destination();
    assert_eq!(
        u64::from(desired),
        expected["facing"]["desired"].as_u64().unwrap(),
        "{context}: facing destination"
    );
}

fn compare_unload(s: &Scene, row: &Value, context: &str) {
    let expected = &row["state"];
    let miner = s.sim.substrate.entities.get(s.miner).unwrap();
    let state = miner.miner().unwrap();
    if miner.mission.current() == MissionId::from_known(MissionType::Unload) {
        assert_eq!(
            miner.mission.handler_state() as i64,
            expected["miner_status"].as_i64().unwrap(),
            "{context}: Unload status"
        );
    }
    assert_eq!(
        u64::from(state.unload_active()),
        expected["unloading"].as_u64().unwrap(),
        "{context}: +0x6D1"
    );
    assert_eq!(
        i64::from(miner.native_stage().value()),
        expected["stage"][0].as_i64().unwrap(),
        "{context}: stage value"
    );
    for slot in 0..4 {
        let amount = state
            .cargo()
            .iter()
            .filter(|bale| usize::from(bale.tiberium_type.0) == slot)
            .count() as f64;
        assert_eq!(
            amount,
            expected["storage"][slot].as_f64().unwrap(),
            "{context}: native slot{slot}"
        );
    }
    let house = s
        .sim
        .houses
        .get(&s.sim.interner.get("Americans").unwrap())
        .unwrap();
    let (balance, score) = (
        i64::from(house.economy().credits()),
        i64::from(house.economy().score()),
    );
    assert_eq!(
        balance,
        expected["balance"].as_i64().unwrap(),
        "{context}: balance"
    );

    if !s.rules.ares() {
        assert_eq!(
            score,
            expected["score"].as_i64().unwrap(),
            "{context}: score"
        );
    }
}

pub(super) fn compare_delay(
    s: &Scene,
    row: &Value,
    delay: i32,
    stream: &mut crate::sim::rng::SimRng,
    context: &str,
) {
    let idle = row["events"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e[0] == "enter_idle_mode");
    let draws: Vec<&Value> = row["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e[0] == "random")
        .collect();
    let native = row["delay"].as_i64().unwrap() as i32;
    match draws.as_slice() {
        [] => assert_eq!(delay, native, "{context}: delay without a draw"),
        [draw] => {
            assert_eq!((draw[1].as_i64(), draw[2].as_i64()), (Some(0), Some(2)));
            let base = if idle {
                let current = s
                    .sim
                    .substrate
                    .entities
                    .get(s.miner)
                    .unwrap()
                    .mission
                    .current();
                s.rules
                    .mission_control
                    .rate_frames(current.known().unwrap())
            } else {
                native - draw[3].as_i64().unwrap() as i32
            };
            let rust_draw = stream.next_range_u32_inclusive(0, 2) as i32;
            assert_eq!(delay, base + rust_draw, "{context}: Rate base + one draw");
        }
        _ => panic!("{context}: more than one draw"),
    }
}
