use super::*;
use crate::sim::components::FootPathQueue;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::movement::foot_speed::current_speed_for_test;
use crate::sim::movement::infantry_scatter::infantry_destination_inputs_available;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::teleport_movement::{TeleportPhase, TeleportState};
use crate::sim::movement::{DriveLocomotionRuntime, ShipLocomotionRuntime};
use crate::sim::timer::CdTimer;
use serde_json::{Value, json};

const ZERO: DriveCoord = DriveCoord { x: 0, y: 0, z: 0 };

fn coord(v: &Value) -> DriveCoord {
    DriveCoord {
        x: v[0].as_i64().unwrap() as i32,
        y: v[1].as_i64().unwrap() as i32,
        z: v[2].as_i64().unwrap() as i32,
    }
}

fn terrain(bridge: bool) -> ResolvedTerrainGrid {
    ResolvedTerrainGrid::from_cells(
        32,
        32,
        (0..32)
            .flat_map(|y| {
                (0..32).map(move |x| {
                    crate::sim::world::common_raw_test_terrain_cell(
                        x,
                        y,
                        0,
                        bridge && (x, y) == (11, 10),
                    )
                })
            })
            .collect(),
    )
}

fn actor(input: &Value) -> GameEntity {
    let mut e = GameEntity::test_default(1, "MOVER", "Americans", 10, 10);
    e.set_category_for_test(crate::map::entities::EntityCategory::Unit);
    e.position.set_sub_x_for_test(SimFixed::from_num(128));
    e.position.set_sub_y_for_test(SimFixed::from_num(128));
    let kind = if input["family"] == "drive" {
        LocomotorKind::Drive
    } else {
        LocomotorKind::Ship
    };
    e.locomotor = Some(LocomotorState::for_test_kind(kind));
    e.locomotor
        .as_mut()
        .unwrap()
        .set_powered_for_test(input["power_off"] != true);
    let head = input.get("head").map_or(
        DriveCoord {
            x: 2816,
            y: 2688,
            z: 123,
        },
        coord,
    );
    let head = (head != ZERO).then_some(head);
    let destination = Some(DriveCoord {
        x: 700,
        y: 800,
        z: 900,
    });
    if kind == LocomotorKind::Drive {
        assert!(
            e.locomotor
                .as_mut()
                .unwrap()
                .install_drive_state_for_test(Some(
                    DriveLocomotionRuntime::default()
                        .with_destination_for_test(destination)
                        .with_head_to_for_test(head)
                ))
        );
    } else {
        assert!(
            e.locomotor
                .as_mut()
                .unwrap()
                .install_ship_state_for_test(Some(
                    ShipLocomotionRuntime::default()
                        .with_destination_for_test(destination)
                        .with_head_to_for_test(head)
                ))
        );
    }
    e.navigation
        .set_nav_com_aux_for_test(Some(NavTargetRef::cell(0, 0)));
    e.navigation
        .set_nav_com_for_test((input["same_nav"] == true).then(|| NavTargetRef::cell(11, 10)));
    e.seldom
        .setter_force_reassign
        .set_for_test(input["force_reassign"] == true);
    e.navigation.set_nav_queue_for_test(vec![
        NavTargetRef::cell(11, 10);
        input["nav_queue"].as_u64().unwrap_or(0) as usize
    ]);
    e.navigation.path_replay = {
        let mut value = FootPathQueue::default();
        value.set_directions_for_test(vec![2, 3, 4, 5]);
        value.set_reference_cell_for_test(Some((9, 8)));
        value
    };
    let path_runtime = &mut e.navigation.path_runtime;
    path_runtime.set_movement_timer_for_test(CdTimer::started(50, 5));
    path_runtime.set_blocked_timer_for_test(CdTimer::started(40, 6));
    path_runtime.set_path_blocked_for_test(true);
    path_runtime.set_retries_left_for_test(7);

    if input["warp_out"] == true {
        e.set_temporal_for_test(crate::sim::temporal::TemporalState::warped_by_for_test(99));
    }
    if input["warp_in"] == true {
        e.install_teleport_state_for_test(Some(TeleportState::for_test(
            TeleportPhase::ChronoDelay,
            11,
            10,
            3,
        )));
    }
    e
}

fn destination_fixture(
    input: &Value,
) -> (
    crate::sim::world::Simulation,
    crate::rules::ruleset::RuleSet,
) {
    let mut entity = actor(input);
    entity.lifecycle.set_in_limbo_for_test(false);
    let mut sim = crate::sim::world::Simulation::new();
    *sim.interner = crate::sim::intern::test_interner();
    sim.session.set_binary_frame_for_test(100);
    sim.install_resolved_terrain_for_new_map(terrain(input["bridge"] == true));
    sim.install_fixture_path_grid(Some(&crate::sim::pathfinding::PathGrid::new(32, 32)));
    sim.substrate.entities.insert(entity);

    let mut rules = crate::rules::ruleset::RuleSet::from_ini(
        &crate::rules::ini_parser::IniFile::from_str("[VehicleTypes]\n0=MOVER\n[MOVER]\n"),
    )
    .unwrap();
    rules.general.blockage_path_delay_ticks = 22;
    (sim, rules)
}

fn compare(e: &GameEntity, row: &Value) {
    let (destination, head) = if row["input"]["family"] == "drive" {
        let d = e
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .unwrap();
        (d.destination(), d.head_to())
    } else {
        let d = e
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_ship_runtime())
            .and_then(|r| r.retained())
            .unwrap();
        (d.destination(), d.head_to())
    };
    assert_eq!(
        destination,
        (coord(&row["destination"]) != ZERO).then(|| coord(&row["destination"])),
        "{row}"
    );
    assert_eq!(head.unwrap_or(ZERO), coord(&row["head"]), "{row}");
    assert_eq!(
        u8::from(e.locomotor.as_ref().unwrap().is_powered()),
        row["power"].as_u64().unwrap() as u8,
        "{row}"
    );
    if row["input"]["family"] == "drive" {
        assert_eq!(
            super::super::track_head::motion_state(
                e,
                super::super::track_process::TrackFamily::Drive
            )
            .0,
            row["moving"].as_bool().unwrap(),
            "{row}"
        );
    }
    let p = &e.navigation.path_runtime;
    let nav = e.navigation.nav_com().map(|n| match n {
        NavTargetRef::Cell { rx, ry } => [rx, ry],
        _ => panic!("cell fixture"),
    });
    for (key, actual) in [
        ("nav", json!(nav)),
        ("aux", json!(e.navigation.nav_com_aux().is_some())),
        (
            "path",
            json!(
                e.navigation
                    .path_replay
                    .directions()
                    .iter()
                    .map(|&v| { if v == u8::MAX { -1 } else { i32::from(v) } })
                    .collect::<Vec<_>>()
            ),
        ),
        (
            "reference",
            json!(e.navigation.path_replay.reference_cell()),
        ),
        (
            "movement_timer",
            json!([
                p.movement_timer().start_frame(),
                p.movement_timer().duration()
            ]),
        ),
        (
            "blocked_timer",
            json!([
                p.blocked_timer().start_frame(),
                p.blocked_timer().duration()
            ]),
        ),
        ("blocked", json!(u8::from(p.path_blocked()))),
        ("retries", json!(p.retries_left())),
        (
            "force_reassign",
            json!(u8::from(e.seldom.setter_force_reassign.is_raised())),
        ),
    ] {
        assert_eq!(actual, row[key], "{key}: {row}");
    }
    if let Some(expected) = row.get("nav_queue") {
        assert_eq!(json!(e.navigation.nav_queue().len()), *expected, "{row}");
    }
}

#[test]
fn refused_track_request_does_not_allocate_payload_or_stamp_dummy() {
    for family in ["drive", "ship"] {
        let mut e = actor(&json!({"family":family,"warp_out":true}));
        if let Some(loco) = e.locomotor.as_mut() {
            let _ = loco.install_drive_state_for_test(None);
        };
        if let Some(loco) = e.locomotor.as_mut() {
            let _ = loco.install_ship_state_for_test(None);
        };
        let terrain = ResolvedTerrainGrid::from_cells(1, 1, Vec::new());
        terrain.stamp_dummy_cell_requested_coord(7, 8);
        let before = terrain.shared_cell_dummy().snapshot();
        let coord = DriveCoord {
            x: -4096,
            y: 800000,
            z: 17,
        };
        if family == "drive" {
            assert!(!drive_set_destination(&mut e, coord, Some(&terrain), 0));
        } else {
            ship_set_destination(&mut e, coord, Some(&terrain), 0);
        }
        assert!(
            e.locomotor
                .as_ref()
                .and_then(|l| l.selected_drive_runtime())
                .and_then(|r| r.retained())
                .is_none()
                && e.locomotor
                    .as_ref()
                    .and_then(|l| l.selected_ship_runtime())
                    .and_then(|r| r.retained())
                    .is_none()
        );
        assert_eq!(terrain.shared_cell_dummy().snapshot(), before);
    }
}

#[test]
fn live_drive_target_refresh_resumes_after_owner_warp_ends() {
    let mut e = actor(&json!({"family":"drive","warp_in":true}));
    let before = e
        .locomotor
        .as_ref()
        .and_then(|l| l.selected_drive_runtime())
        .and_then(|r| r.retained())
        .cloned();
    let terrain = terrain(false);
    let destination = DriveCoord {
        x: 2944,
        y: 2688,
        z: -123,
    };
    assert!(!refresh_drive_destination_coord(
        &mut e,
        destination,
        Some(&terrain),
        0
    ));
    assert_eq!(
        e.locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .cloned(),
        before
    );

    e.teleport_state_for_test_mut()
        .unwrap()
        .set_ticks_for_test(0);
    assert!(refresh_drive_destination_coord(
        &mut e,
        destination,
        Some(&terrain),
        0
    ));
    assert_eq!(
        e.locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .destination(),
        Some(destination)
    );
    assert_eq!(
        e.locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .head_to(),
        before.unwrap().head_to()
    );
}

#[cfg(test)]
fn anytown_destination_dependencies() -> Option<(
    crate::sim::world::Simulation,
    crate::rules::ruleset::RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
)> {
    use crate::rules::retail_ini_fixture::{
        retail_assets, retail_rules_owner, retail_scenario_assets,
    };

    let mut process = retail_rules_owner(&retail_assets()?.1);
    let (root, mut assets) = retail_scenario_assets()?;
    let modes = crate::skirmish_modes::skirmish_modes_from_assets(&assets)
        .expect("read retail mode roster");
    let mode = crate::skirmish_modes::mode_by_id(&modes, 1).expect("stock Battle mode");
    let map =
        crate::map::source::load_map_by_name_or_path_with_assets(&root, "XMP03T4.MAP", &assets)
            .expect("stock AnyTown map");
    let theater = crate::map::theater::load_theater(&mut assets, &map.map.header.theater)
        .expect("AnyTown theater");
    let mode = crate::rules::retail_sources::select_ini(&assets, &mode.override_file)
        .expect("stock Battle override");
    let (mut rules, processed, art, _) = process
        .load_scenario(
            crate::rules::process_owner::NativeScenarioRulesPrefix::NonCampaign(Some(&mode.ini)),
            &map.map.ini,
        )
        .expect("AnyTown/Battle production Rules layers")
        .into_parts();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    let overlays =
        crate::rules::overlay_types::OverlayTypeRegistry::from_ini(&processed, Some(&art));
    let terrain = ResolvedTerrainGrid::build(
        &map.map,
        Some(&theater),
        Some(&assets),
        Some(&rules.terrain_rules),
        Some(&overlays),
        true,
        rules.general.cliff_back_impassability,
    );
    let mut sim = crate::sim::world::Simulation::new();
    sim.install_playfield_from_map_header(&map.map.header);
    sim.install_resolved_terrain_for_new_map(terrain);
    Some((sim, rules, overlays))
}

fn destination_receipt_actor(
    sim: &mut crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    id: u64,
    family: &str,
    before: &Value,
) -> GameEntity {
    use crate::map::entities::EntityCategory;
    use crate::sim::combat::Health;
    use crate::sim::mission::state::MissionTestFixture;
    use crate::sim::mission::{MissionDispatchTimer, MissionId};

    let xyz = coord(&before["position"]);
    let object = rules.object(family).unwrap();
    let (rx, ry) = ((xyz.x / 256) as u16, (xyz.y / 256) as u16);
    let level = sim
        .resolved_terrain
        .as_ref()
        .unwrap()
        .cell(rx, ry)
        .unwrap()
        .level;
    let owner = sim.interner.intern("Americans");
    let mut actor = GameEntity::new_at_frame_zero_for_test(
        id,
        rx,
        ry,
        level,
        0,
        owner,
        Health::new(object.strength),
        sim.interner.intern(family),
        if family == "E1" {
            EntityCategory::Infantry
        } else {
            EntityCategory::Unit
        },
        0,
        0,
        family != "E1",
    );
    actor.lifecycle.set_in_limbo_for_test(false);
    actor
        .position
        .set_sub_x_for_test(SimFixed::from_num(xyz.x % 256));
    actor
        .position
        .set_sub_y_for_test(SimFixed::from_num(xyz.y % 256));
    actor.position.set_exact_z_leptons_for_test(Some(xyz.z));
    actor.set_on_bridge(before["on_bridge"].as_u64().unwrap() != 0);
    actor.locomotor = Some(LocomotorState::from_object_type(
        object,
        sim.session.binary_frame(),
    ));
    let destination = coord(&before["locomotor"]["destination"]);
    let head = coord(&before["locomotor"]["head"]);
    if family == "MTNK" {
        assert!(
            actor
                .locomotor
                .as_mut()
                .unwrap()
                .install_drive_state_for_test(Some(
                    DriveLocomotionRuntime::default()
                        .with_destination_for_test((destination != ZERO).then_some(destination))
                        .with_head_to_for_test((head != ZERO).then_some(head))
                ))
        );
    } else {
        actor
            .locomotor
            .as_mut()
            .unwrap()
            .set_step_head((head != ZERO).then_some(head));
        actor
            .locomotor
            .as_mut()
            .unwrap()
            .set_walk_destination((destination != ZERO).then_some(destination));
        actor
            .mission_leaf
            .set_infantry_doing_verified(before["doing"].as_i64().unwrap() as i32)
            .unwrap();
    }
    actor.mission.apply_test_fixture(MissionTestFixture {
        current: MissionId::from_raw(before["mission"].as_i64().unwrap() as i32),
        suspended: MissionId::NONE,
        queued: MissionId::from_raw(before["queued"].as_i64().unwrap() as i32),
        movement_bypass_latch: 0,
        handler_state: before["status"].as_u64().unwrap() as u32,
        mission_start_frame: 0,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::at_frame(0),
    });
    actor
}

#[test]
fn paralyzed_track_move_to_retains_destination_but_foot_publishes_navcom() {
    for (name, family) in [("drive", TrackFamily::Drive), ("ship", TrackFamily::Ship)] {
        let mut e = actor(&json!({"family":name}));
        let paralysis = CdTimer::started(100, 30);
        e.parasite.set_paralysis_for_test(paralysis);
        let loco = e.locomotor.as_ref().unwrap();
        let original_destination = loco.track_destination(family);
        let original_head = loco.track_head(family);
        let requested = DriveCoord {
            x: 2944,
            y: 2688,
            z: -123,
        };
        let target = NavTargetRef::cell(11, 10);
        let terrain = ResolvedTerrainGrid::from_cells(1, 1, Vec::new());
        terrain.stamp_dummy_cell_requested_coord(7, 8);
        let dummy = terrain.shared_cell_dummy().snapshot();

        set_destination_internal_coord(&mut e, target, requested, Some(&terrain), 129);
        assert_eq!(e.navigation.nav_com(), Some(target), "{name}");
        assert_eq!(e.navigation.nav_com_aux(), None, "{name}");
        assert_eq!(
            e.locomotor.as_ref().unwrap().track_destination(family),
            original_destination,
            "{name}"
        );
        assert_eq!(
            e.locomotor.as_ref().unwrap().track_head(family),
            original_head,
            "{name}"
        );
        assert_eq!(
            terrain.shared_cell_dummy().snapshot(),
            dummy,
            "no map lookup: {name}"
        );

        track_move_to(&mut e, ZERO, None, 129);
        assert_eq!(
            e.locomotor.as_ref().unwrap().track_destination(family),
            original_destination,
            "{name}"
        );
        assert!(track_stop_moving(&mut e));
        assert_eq!(
            e.locomotor.as_ref().unwrap().track_destination(family),
            None,
            "Stop: {name}"
        );
        assert_eq!(
            e.navigation.nav_com(),
            Some(target),
            "Stop retains NavCom: {name}"
        );
        assert_eq!(
            e.locomotor.as_ref().unwrap().track_head(family),
            original_head,
            "Stop retains committed head: {name}"
        );

        track_move_to(&mut e, requested, None, 130);
        assert_eq!(
            e.locomotor.as_ref().unwrap().track_destination(family),
            Some(requested),
            "expired: {name}"
        );
        assert_eq!(
            e.locomotor.as_ref().unwrap().track_head(family),
            original_head,
            "{name}"
        );
        assert_eq!(
            e.parasite.paralysis(),
            paralysis,
            "admission must not rewrite timer: {name}"
        );
    }
}

#[test]
fn paralyzed_live_drive_refresh_and_process_reissue_resume_at_timer_expiry() {
    let mut e = actor(&json!({"family":"drive", "same_nav":true}));
    let paralysis = CdTimer::started(100, 30);
    e.parasite.set_paralysis_for_test(paralysis);
    let before = e
        .locomotor
        .as_ref()
        .unwrap()
        .selected_drive_runtime()
        .unwrap()
        .retained()
        .cloned();
    let requested = DriveCoord {
        x: 2944,
        y: 2688,
        z: -123,
    };
    assert!(!refresh_drive_destination_coord(
        &mut e, requested, None, 129
    ));
    track_move_to(&mut e, requested, None, 129);
    assert_eq!(
        e.locomotor
            .as_ref()
            .unwrap()
            .selected_drive_runtime()
            .unwrap()
            .retained()
            .cloned(),
        before
    );
    assert!(refresh_drive_destination_coord(
        &mut e, requested, None, 130
    ));
    assert_eq!(
        e.locomotor
            .as_ref()
            .unwrap()
            .track_destination(TrackFamily::Drive),
        Some(requested)
    );
    assert_eq!(
        e.locomotor.as_ref().unwrap().track_head(TrackFamily::Drive),
        before.unwrap().head_to()
    );
    assert_eq!(e.navigation.nav_com(), Some(NavTargetRef::cell(11, 10)));
    assert_eq!(e.parasite.paralysis(), paralysis);
}
