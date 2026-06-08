use super::refinery_dock_oracle_tests::{
    RULES, Scene, cell, compare_delay, oracle_sends, scene_with, sends,
};
use super::techno_ai::ObjectAiCtx;
use crate::rules::ini_parser::IniFile;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::AnimWorldCoord;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::miner::{CargoBale, MinerState, ResourceType};
use crate::sim::movement::fresh_oracle_seam::{self, FreshCallRecord};
use crate::sim::movement::set_unit_null_destination;
use crate::sim::movement::teleport_movement::teleport_move_to;
use crate::sim::movement::teleport_movement::{TeleportPhase, TeleportState};
use crate::sim::radio;
use crate::sim::world::SimSoundEvent;
use serde_json::Value;

const UNREPRESENTED: [&str; 1] = ["lifted_2b0"];

pub(super) const CMIN: &str = "[CMIN]\nStrength=400\nSpeed=4\nROT=5\nHarvester=yes\nTeleporter=yes\n\
    Dock=GAREFN\nStorage=20\nMovementZone=Crusher\nUnloadingClass=CMON\n\
    ChronoInSound=CminIn\nChronoOutSound=CminOut\n\
    Locomotor={4A582747-9839-11D1-B709-00A024DDAFD1}\n\
    [CMON]\nStrength=400\nSpeed=4\nLocomotor={4A582747-9839-11D1-B709-00A024DDAFD1}\n\
    [CTNK]\nStrength=400\nSpeed=4\nROT=5\nTeleporter=yes\n\
    ChronoInSound=CminIn\nChronoOutSound=CminOut\n\
    Locomotor={4A582747-9839-11D1-B709-00A024DDAFD1}\n";

fn skipped(row: &Value) -> bool {
    UNREPRESENTED.contains(&row["input"]["name"].as_str().unwrap())
}

pub(super) fn cmin_rules(input: &Value) -> (RuleSet, IniFile) {
    let general = format!(
        "[General]\nChronoDelay=60\nChronoDistanceFactor=48\nChronoTrigger=yes\n\
         ChronoMinimumDelay=16\nChronoRangeMinimum={}\nWarpOut=WARPOUT\n",
        input["range_minimum"].as_i64().unwrap_or(0)
    );
    let mut text = RULES
        .replacen("1=MTNK\n", "1=MTNK\n2=CMIN\n3=CTNK\n", 1)
        .replace("ChronoHarvTooFarDistance=50", "ChronoHarvTooFarDistance=10")
        .replacen("[General]\n", &general, 1);
    text.push_str(CMIN);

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
    let ini = crate::rules::tiberium_type::with_tiberium_image_slots(&IniFile::from_str(&text));
    let art_ini = IniFile::from_str(
        "[GAREFN]\nFoundation=4x3\nQueueingCell=4,1\n[GAREFX]\nFoundation=4x3\nQueueingCell=4,1\n\
         [GAOREP]\nFoundation=2x2\n\
         [WARPOUT]\nFlat=yes\nTranslucent=yes\nRate=120\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art_ini).unwrap();
    let mut art = crate::rules::art_data::ArtRegistry::from_ini(&art_ini);
    art.bind_anim_frame_count_for_test("WARPOUT", 13);
    rules.install_art_data(art);
    (rules, ini)
}

fn place(s: &mut Scene, id: u64, to: (u16, u16)) {
    let entity = s.sim.substrate.entities.get_mut(id).unwrap();
    let from = (entity.position.rx(), entity.position.ry());
    entity.position.set_rx_for_test(to.0);
    entity.position.set_ry_for_test(to.1);
    let layer = s
        .sim
        .substrate
        .occupancy
        .listed_layer(from.0, from.1, id)
        .unwrap();
    s.sim.substrate.occupancy.move_entity(
        from.0,
        from.1,
        to.0,
        to.1,
        id,
        layer,
        None,
        crate::sim::occupancy::CellListInsertion::PrependNonBuilding,
    );
}

fn coord(v: &Value) -> DriveCoord {
    DriveCoord {
        x: v[0].as_i64().unwrap() as i32,
        y: v[1].as_i64().unwrap() as i32,
        z: v[2].as_i64().unwrap() as i32,
    }
}

pub(super) fn cmin_base_input(input: &Value) -> Value {
    let mut base = input.clone();
    let fields = base.as_object_mut().unwrap();
    fields.remove("nav");
    let miner_type = if input["harvester"] == false {
        "CTNK"
    } else {
        "CMIN"
    };
    fields.insert("miner_type".into(), miner_type.into());
    base
}

fn cmin_scene(input: &Value) -> Scene {
    let (rules, ini) = cmin_rules(input);
    let mut s = scene_with(&cmin_base_input(input), rules, &ini);
    dress_cmin(&mut s, input);
    s
}

pub(super) fn dress_cmin(s: &mut Scene, input: &Value) {
    let frame = s.sim.session.binary_frame();

    for reserved in input["reserved"].as_array().into_iter().flatten() {
        let (x, y) = cell(reserved);
        s.sim.substrate.raw_cell_occupation.mark_ground(x, y, 0x20);
    }
    if input["pad_unit"] == true {

        let tank = s
            .sim
            .spawn_object("MTNK", "Americans", 20, 4, 0, &s.rules)
            .expect("pad unit");
        place(s, tank, (9, 10));
    }
    if let Some(exact) = input.get("miner_coord") {
        let exact = coord(exact);
        let miner = s.miner;
        place(s, miner, ((exact.x >> 8) as u16, (exact.y >> 8) as u16));
        let position = &mut s.sim.substrate.entities.get_mut(miner).unwrap().position;
        position.set_sub_x_for_test(crate::util::fixed_math::SimFixed::from_num(exact.x & 0xFF));
        position.set_sub_y_for_test(crate::util::fixed_math::SimFixed::from_num(exact.y & 0xFF));
    }
    let nav = input.get("nav").filter(|n| !n.is_null()).map(cell);
    let terrain = s.sim.resolved_terrain.clone();
    let entity = s.sim.substrate.entities.get_mut(s.miner).unwrap();
    if input["loco"] == "drive_piggy" {
        assert!(crate::sim::movement::locomotor_owner::begin_drive_for_teleporter(entity, frame));
        if input["moving"] == true {
            let current = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
            let drive = entity.locomotor.as_mut().unwrap();
            assert!(drive.ensure_installed_track_state());
            assert!(drive.store_track_head(
                crate::sim::movement::track_process::TrackFamily::Drive,
                Some(current)
            ));
            assert!(drive.store_track_destination(
                crate::sim::movement::track_process::TrackFamily::Drive,
                nav.map(|(x, y)| {
                    crate::sim::movement::target_cell_coord(
                        x,
                        y,
                        terrain
                            .as_ref()
                            .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
                            .as_ref(),
                    )
                })
            ));
        }
    }
    entity
        .navigation
        .set_nav_com_for_test(nav.map(|(x, y)| NavTargetRef::cell(x, y)));
    entity
        .seldom
        .setter_force_reassign
        .set_for_test(input["force_reassign"] == true);
    entity
        .lift
        .set_swap_active_for_test(input["swap_6ad"] == true);
    if let Some(counter) = input["deploy_6d8"].as_i64() {
        entity.unit_death_counter.set_for_test(counter as i32);
    }
    if input["locked"] == true {
        entity
            .parasite
            .set_paralysis_for_test(crate::sim::timer::CdTimer::started(frame as i32, 30));
    }
    if input["warp_out"] == true {
        entity.set_temporal_for_test(crate::sim::temporal::TemporalState::warped_by_for_test(
            s.other,
        ));
    }
    if input["latch_27c"] == true {

        let owner = entity.owner();
        entity
            .seldom
            .drop_credit
            .set_warped_by_house_for_test(Some(owner));
        entity
            .locomotor
            .as_mut()
            .and_then(|locomotor| locomotor.teleport_runtime_mut())
            .expect("latched miner on its Teleport")
            .arm_chrono(crate::sim::movement::teleport_movement::ChronoWarp::new(
                DriveCoord { x: 0, y: 0, z: 0 },
                frame,
            ));
    }
    if input["warp_in"] == true {
        entity.install_teleport_state_for_test(Some(TeleportState::for_test(
            TeleportPhase::ChronoDelay,
            10,
            10,
            30,
        )));
    }
}

fn kind_name(kind: LocomotorKind) -> &'static str {
    match kind {
        LocomotorKind::Teleport => "teleport",
        LocomotorKind::Drive => "drive",
        other => panic!("unexpected locomotor {other:?}"),
    }
}

fn compare_cmin(s: &Scene, state: &Value, context: &str, mission_body_executed: bool) {
    let entity = s.sim.substrate.entities.get(s.miner).unwrap();
    let nav = match entity.navigation.nav_com() {
        Some(NavTargetRef::Cell { rx, ry }) => serde_json::json!([rx, ry]),
        None => Value::Null,
        other => panic!("{context}: non-cell NavCom {other:?}"),
    };
    assert_eq!(nav, state["nav"], "{context}: NavCom");
    assert_eq!(
        u64::from(entity.seldom.setter_force_reassign.is_raised()),
        state["force_reassign"].as_u64().unwrap(),
        "{context}: +0x1F8"
    );
    let locomotor = entity.locomotor.as_ref().unwrap();
    let expected = &state["locomotor"];
    assert_eq!(
        kind_name(locomotor.active_kind()),
        expected["kind"].as_str().unwrap(),
        "{context}: active locomotor"
    );
    assert_eq!(
        locomotor
            .piggyback()
            .as_ref()
            .map_or(Value::Null, |stash| kind_name(stash.active_kind()).into()),
        expected["stash"].clone(),
        "{context}: stash"
    );
    if locomotor.active_kind() == LocomotorKind::Drive {
        let destination = entity
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .and_then(|drive| drive.destination())
            .unwrap_or(DriveCoord { x: 0, y: 0, z: 0 });
        assert_eq!(
            destination,
            coord(&expected["destination"]),
            "{context}: Drive destination"
        );
    }
    let teleport = &state["teleport"];
    let armed = entity
        .teleport_state()
        .filter(|warp| warp.phase() == TeleportPhase::Relocate);
    assert_eq!(
        u64::from(armed.is_some()),
        teleport["moving"].as_u64().unwrap(),
        "{context}: Teleport request"
    );
    if let Some(warp) = armed {
        let destination = coord(&teleport["destination"]);
        assert_eq!(
            warp.target_cell().unwrap(),
            ((destination.x >> 8) as u16, (destination.y >> 8) as u16),
            "{context}: Teleport destination"
        );
    }
    if mission_body_executed {
        assert_eq!(
            entity.mission.current().raw() as i64,
            state["mission"].as_i64().unwrap(),
            "{context}: mission"
        );
        assert_eq!(
            entity.mission.queued().raw() as i64,
            state["queued"].as_i64().unwrap(),
            "{context}: queued mission"
        );
    }
    assert_eq!(
        entity
            .seldom
            .radio_contacts
            .slot(0)
            .map_or(Value::Null, |id| s.name(id)),
        state["miner_contact"],
        "{context}: miner contact"
    );
    assert_eq!(
        u64::from(entity.seldom.tether.partner().is_some()),
        state["miner_tether"].as_u64().unwrap(),
        "{context}: miner tether"
    );
    let location = coord(&state["location"]);
    assert_eq!(
        crate::sim::movement::ground_pose::position_world_coord(&entity.position),
        location,
        "{context}: location"
    );
    let desired = entity.body_facing.destination();
    assert_eq!(
        u64::from(desired),
        state["facing"]["desired"].as_u64().unwrap(),
        "{context}: facing destination"
    );
}

fn compare_swap(before: LocomotorKind, s: &Scene, events: &[Value], context: &str) {
    let after = s
        .sim
        .substrate
        .entities
        .get(s.miner)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap()
        .active_kind();
    let created = events.iter().any(|e| e[0] == "cocreate");
    let ended = events.iter().any(|e| e[0] == "end_piggyback");
    match (created, ended) {
        (false, false) => assert_eq!(after, before, "{context}: no swap"),
        (true, false) => assert_eq!(
            (before, after),
            (LocomotorKind::Teleport, LocomotorKind::Drive),
            "{context}: Drive created"
        ),
        (false, true) => assert_eq!(
            (before, after),
            (LocomotorKind::Drive, LocomotorKind::Teleport),
            "{context}: Drive ended"
        ),

        (true, true) => assert_eq!(
            (before, after),
            (LocomotorKind::Drive, LocomotorKind::Drive),
            "{context}: Drive replaced"
        ),
    }
}

fn active(s: &Scene) -> LocomotorKind {
    s.sim
        .substrate
        .entities
        .get(s.miner)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap()
        .active_kind()
}

fn occupy_bits(s: &Scene) -> Vec<(bool, bool)> {
    let raw = &s.sim.substrate.raw_cell_occupation;
    (0..32u16)
        .flat_map(|y| (0..32u16).map(move |x| (x, y)))
        .map(|(x, y)| {
            (
                raw.ground_bits(x, y) & 0x20 != 0,
                raw.deck_bits(x, y) & 0x20 != 0,
            )
        })
        .collect()
}

fn compare_resolver(s: &Scene, row: &Value, before: &[(bool, bool)], context: &str) {
    let state = &row["state"];
    let locomotor = s
        .sim
        .substrate
        .entities
        .get(s.miner)
        .unwrap()
        .locomotor
        .as_ref()
        .unwrap();
    let teleport = locomotor
        .teleport_runtime()
        .or_else(|| locomotor.piggyback().as_deref()?.teleport_runtime())
        .expect("the miner's Teleport");
    assert_eq!(
        teleport
            .resolved_destination()
            .unwrap_or(DriveCoord { x: 0, y: 0, z: 0 }),
        coord(&state["teleport"]["resolved"]),
        "{context}: Marked"
    );
    let listed = |key: &str| -> Vec<(u16, u16)> {
        state[key].as_array().unwrap().iter().map(cell).collect()
    };
    let (ground, deck) = (listed("reserved"), listed("reserved_deck"));
    let touched: Vec<(u16, u16)> = row["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e[0] == "reserve" || e[0] == "unreserve")
        .map(|e| cell(&e[1]))
        .chain(ground.iter().copied())
        .collect();
    for (index, bits) in occupy_bits(s).into_iter().enumerate() {
        let at = ((index % 32) as u16, (index / 32) as u16);
        let expected = if touched.contains(&at) {
            (ground.contains(&at), deck.contains(&at))
        } else {
            before[index]
        };
        assert_eq!(bits, expected, "{context}: occupy bit 0x20 at {at:?}");
    }
}

fn compare_nearby(s: &Scene, events: &[Value], records: &[FreshCallRecord], context: &str) {
    let native: Vec<&Value> = events
        .iter()
        .filter(|e| e[0] == "teleport_fnpc_args")
        .collect();
    let asked: Vec<&Value> = events
        .iter()
        .filter(|e| e[0] == "movement_zone_type")
        .collect();
    let calls: Vec<&FreshCallRecord> = records
        .iter()
        .filter(|r| matches!(r, FreshCallRecord::NearbyCell { .. }))
        .collect();
    assert_eq!(calls.len(), native.len(), "{context}: FNPC calls");
    assert_eq!(asked.len(), native.len(), "{context}: GetZoneID calls");
    for ((call, native), asked) in calls.into_iter().zip(native).zip(asked) {
        let &FreshCallRecord::NearbyCell {
            seed,
            speed_type,
            zone,
            movement_zone,
            bridge_aware_zone,
            footprint,
            allow_bridge_cells,
            check_height,
            check_occupancy,
            target_cell,
            reject_any_overlay,
        } = call
        else {
            unreachable!()
        };
        let (x, y) = cell(&native[1]);
        assert_eq!(seed, (i32::from(x), i32::from(y)), "{context}: FNPC seed");
        let arg = |index: usize| native[2][index].as_i64().unwrap();
        assert_eq!(
            [
                speed_type as i64,
                i64::from(movement_zone as i8),
                i64::from(bridge_aware_zone),
                i64::from(footprint.width),
                i64::from(footprint.height),
                i64::from(reject_any_overlay),
                i64::from(check_height),

                0,
                i64::from(allow_bridge_cells),
            ],
            [0, 2, 3, 4, 5, 6, 7, 8, 9].map(arg),
            "{context}: FNPC SpeedType, MovementZone, deck, footprint and gates"
        );

        assert_eq!((target_cell, check_occupancy), (None, false), "{context}");
        let zone_cell = cell(&asked[1]);
        assert_eq!(
            (i32::from(zone_cell.0), i32::from(zone_cell.1)),
            seed,
            "{context}: GetZoneID cell"
        );
        assert_eq!(
            [asked[2].as_i64().unwrap(), asked[3].as_i64().unwrap()],
            [i64::from(movement_zone as i8), i64::from(bridge_aware_zone)],
            "{context}: GetZoneID MovementZone and deck"
        );
        let scene_zone = s.sim.zone_grid.as_ref().unwrap().get_zone_id_native(
            s.sim.resolved_terrain.as_ref().unwrap(),
            zone_cell,
            movement_zone,
            bridge_aware_zone,
        );
        assert_eq!(zone, scene_zone, "{context}: GetZoneID answer passed on");
    }
}

#[test]
fn a_teleport_unit_retarget_releases_or_rearms_its_prior_marked() {
    let marked = |s: &Scene| {
        let entity = s.sim.substrate.entities.get(s.miner).unwrap();
        let teleport = entity.locomotor.as_ref().unwrap().teleport_runtime();
        teleport.unwrap().resolved_destination()
    };
    let armed = |s: &Scene| {
        let entity = s.sim.substrate.entities.get(s.miner).unwrap();
        let warp = entity.teleport_state();
        warp.filter(|warp| warp.phase() == TeleportPhase::Relocate)
            .and_then(|warp| warp.target_cell())
    };
    let reserved = |s: &Scene, (x, y): (u16, u16)| {
        s.sim.substrate.raw_cell_occupation.ground_bits(x, y) & 0x20 != 0
    };
    let order = |s: &mut Scene, (x, y): (u16, u16)| {
        s.sim.set_unit_destination(
            s.miner,
            NavTargetRef::cell(x, y),
            &s.rules,
            true,
            &mut crate::sim::world::FrameEffects::default(),
        );
    };
    let (pad, other) = ((9, 10), (14, 12));

    let mut s = cmin_scene(&serde_json::json!({ "name": "prior_marked" }));
    order(&mut s, pad);
    assert_eq!(marked(&s), Some(DriveCoord::cell(9, 10, 0)));
    order(&mut s, other);
    assert_eq!(marked(&s), Some(DriveCoord::cell(14, 12, 0)));
    assert!(!reserved(&s, pad), "the old Marked is released");
    assert!(reserved(&s, other));
    assert_eq!(armed(&s), Some(other));

    let mut s = cmin_scene(&serde_json::json!({ "name": "prior_marked_no_cell" }));
    order(&mut s, other);
    s.sim
        .substrate
        .raw_cell_occupation
        .mark_ground(pad.0, pad.1, 0x20);
    fresh_oracle_seam::install_nearby_only(vec![None]);
    order(&mut s, pad);
    let (_, unused) = fresh_oracle_seam::finish();
    assert_eq!(unused, 0, "the refused pad searched");
    assert_eq!(marked(&s), Some(DriveCoord::cell(14, 12, 0)));
    assert!(reserved(&s, other), "the kept Marked is PUT again");
    assert_eq!(armed(&s), Some(other), "the miner warps to its old Marked");
}

fn fill(s: &mut Scene, status: u64) {
    if status != 0 {
        let capacity = s
            .sim
            .substrate
            .miner(s.miner)
            .expect("miner component")
            .capacity_bales();
        s.sim.substrate.update_miner(s.miner, |record| {
            record.set_cargo_for_test(vec![
                CargoBale {
                    tiberium_type: crate::rules::tiberium_type::TiberiumTypeId(0),
                    resource_type: ResourceType::Ore,
                    value: 25,
                };
                usize::from(capacity)
            ]);
        });
    }
    let entity = s.sim.substrate.entities.get_mut(s.miner).unwrap();
    entity.mission.set_handler_state(match status {
        0 => MinerState::SearchOre.cursor(),
        3 => MinerState::Dock.cursor(),
        _ => MinerState::ReturnToRefinery.cursor(),
    });
}

#[path = "cmin_instance_tests.rs"]
mod instance_tests;
