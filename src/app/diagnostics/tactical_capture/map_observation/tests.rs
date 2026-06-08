use super::*;

#[test]
fn scene_without_voxels_reports_an_empty_unit_atlas() {
    assert_eq!(
        serde_json::to_value(unit_atlas_statistics(None).unwrap()).unwrap(),
        json!({"resident_sprite_count": 0, "last_build_rasterized_sprite_count": 0,
            "pages": [], "total_texel_payload_bytes": 0})
    );
}

fn initialized_map() -> MapObservation {
    MapObservation {
        initial: Some(json!({"tick": 0})),
        ..Default::default()
    }
}

fn times(ms: u64) -> GameRenderTimes {
    GameRenderTimes {
        radar_ms: ms,
        tooltip_ms: ms,
        message_ms: Some(ms),
    }
}

#[test]
fn crate_observation_preserves_occupied_slot_identity_without_mutating_simulation() {
    let mut sim = crate::sim::world::Simulation::new();
    *sim.crate_authority_mut_for_test().slot_mut_for_test(3) = crate::sim::crates::CrateSlot {
        start_frame: 50,
        aux: 777,
        duration: 100,
        cell_x: 10,
        cell_y: 12,
    };
    *sim.crate_authority_mut_for_test().slot_mut_for_test(7) = crate::sim::crates::CrateSlot {
        cell_x: -1,
        cell_y: 4,
        ..Default::default()
    };
    let before = sim.state_hash();
    let rows = MapCrateSlotObservation::capture(&sim);
    assert_eq!(rows.len(), 2);
    assert_eq!((rows[0].slot, rows[0].cell), (3, [10, 12]));
    assert_eq!(
        (rows[0].start_frame, rows[0].aux, rows[0].duration),
        (50, 777, 100)
    );
    assert_eq!((rows[1].slot, rows[1].cell), (7, [-1, 4]));
    assert!(rows.iter().all(|row| row.overlay.is_none()));
    assert_eq!(sim.state_hash(), before);
}

#[test]
fn capture_retains_only_actual_draws_in_committed_order() {
    let mut zero = initialized_map();
    zero.observe_draw(0, 0, times(0)).unwrap();
    assert!(zero.observe_draw(0, 0, times(0)).is_err());
    let mut map = initialized_map();
    assert!(map.observe_draw(3, 0, times(0)).is_err());
    map.observe_draw(3, 1, times(22)).unwrap();
    assert!(map.observe_draw(3, 1, times(22)).is_err());
    assert!(map.observe_draw(3, 3, times(66)).is_err());
    map.observe_draw(3, 2, times(44)).unwrap();
    map.observe_draw(3, 3, times(66)).unwrap();
    let evidence = serde_json::to_value(&map.draws).unwrap();
    assert_eq!(evidence[0]["completed_steps"], 1);
    assert_eq!(evidence[2]["radar_ms"], 66);
    assert_eq!(map.draws.len(), 3);
    assert!(map.observe_draw(3, 4, times(88)).is_err());
}

#[test]
fn quickload_rewind_retains_actual_clock_without_repeating_capture_step_numbers() {
    let mut map = initialized_map();
    map.allow_load_segments = true;
    map.observe_draw(4, 1, times(22)).unwrap();
    map.observe_draw(4, 2, times(44)).unwrap();
    map.load_segments.push(MapLoadSegment {
        after_step: 2,
        gesture_ordinal: 1,
        before: MapClock {
            simulation_tick: 2,
            binary_frame: 2,
            total_simulation_ms: 44,
        },
        after: MapClock {
            simulation_tick: 1,
            binary_frame: 1,
            total_simulation_ms: 22,
        },
        restored_audio_state: None,
    });
    assert_eq!(map.expected_clock(2, false), (2, 2));
    assert_eq!(map.expected_clock(2, true), (1, 1));
    assert!(
        map.observe_draw(4, 3, times(66)).is_err(),
        "cannot conceal a load by using capture count as native time"
    );
    map.observe_draw(4, 3, times(44)).unwrap();
    map.observe_draw(4, 4, times(66)).unwrap();
    let rows = serde_json::to_value(&map.draws).unwrap();
    assert_eq!(rows[2]["completed_steps"], 3);
    assert_eq!(rows[2]["simulation_tick"], 2);
    assert_eq!(rows[3]["radar_ms"], 66);
}

#[test]
fn audio_frames_and_immediate_restore_charge_actors_and_both_rng_cursors() {
    let audio = json!({"main_rng_cursor": [0, 103], "scenario_rng_cursor": [0, 103],
        "actors": [{"stable_id": 7, "body_counter": 1, "active": true, "countdown": 2,
            "gattling_stage": 1, "gattling_value": 201}]});
    assert_eq!(sound_state_sample_count(&audio), 3);
    let mut historical = audio.clone();
    let row = historical["actors"][0].as_object_mut().unwrap();
    row.remove("gattling_stage");
    row.remove("gattling_value");
    assert_eq!(sound_state_sample_count(&historical), 3);
    let mut retained_requests = audio.clone();
    retained_requests["coordinate_requests"] = json!([{}, {}]);
    assert_eq!(sound_state_sample_count(&retained_requests), 5);
    for available in [2, 3] {
        let mut frames = MapObservation {
            sample_count: MAX_OBSERVATION_SAMPLES - available,
            ..Default::default()
        };
        let frame = frames.observe_frame(
            MapFrameObservation {
                completed_steps: 0,
                simulation_tick: 0,
                binary_frame: 0,
                total_simulation_ms: 0,
                actors: vec![],
                houses: vec![],
                missing_actor_ids: vec![],
                terrain: vec![],
                effects: None,
                input: None,
                lasers: None,
                electric_bolts: None,
                radiation_beams: None,
                bombs: None,
                crates: None,
                audio_state: Some(audio.clone()),
            },
            BTreeSet::new(),
        );
        let mut restored = MapObservation {
            sample_count: MAX_OBSERVATION_SAMPLES - available,
            ..Default::default()
        };
        let segment = restored.observe_load_segment(MapLoadSegment {
            after_step: 6,
            gesture_ordinal: 1,
            before: MapClock {
                simulation_tick: 6,
                binary_frame: 6,
                total_simulation_ms: 132,
            },
            after: MapClock {
                simulation_tick: 4,
                binary_frame: 4,
                total_simulation_ms: 88,
            },
            restored_audio_state: Some(audio.clone()),
        });
        assert_eq!(frame.is_ok(), available == 3);
        assert_eq!(segment.is_ok(), available == 3);
        let accepted = usize::from(available == 3);
        assert_eq!(frames.frames.len(), accepted);
        assert_eq!(restored.load_segments.len(), accepted);
        assert_eq!(
            frames.sample_count,
            MAX_OBSERVATION_SAMPLES - available + accepted * 3
        );
        assert_eq!(restored.sample_count, frames.sample_count);
    }
}

#[test]
fn coordinate_sound_scope_keeps_legacy_all_and_selects_only_watched_ids() {
    let config = json!({"sound_ids": ["RadarOn"], "max_events": 4,
        "max_samples_per_event": 262144, "completion_tail_ms": 4000});
    let mut audio: MapAudioProfile = serde_json::from_value(config.clone()).unwrap();
    assert_eq!(serde_json::to_value(&audio).unwrap(), config);
    let rows = vec![
        json!({"request_id": 1, "sound_id": "rAdArOn"}),
        json!({"request_id": 2, "sound_id": "Ambient"}),
        json!({"request_id": 3, "sound_id": null}),
    ];
    let mut retained = rows.clone();
    audio.retain_coordinate_requests(&mut retained);
    assert_eq!(retained, rows);
    audio.coordinate_request_scope = Some(MapCoordinateRequestScope::All);
    audio.retain_coordinate_requests(&mut retained);
    assert_eq!(retained, rows);
    audio.coordinate_request_scope = Some(MapCoordinateRequestScope::Watched);
    audio.retain_coordinate_requests(&mut retained);
    assert_eq!(retained, rows[..1]);
    for invalid in [Value::Null, json!(false), json!("unknown")] {
        let mut config = config.clone();
        config["coordinate_request_scope"] = invalid;
        assert!(serde_json::from_value::<MapAudioProfile>(config).is_err());
    }
}

#[test]
fn capture_rejects_missing_hud_update_or_any_wall_clock_sample() {
    assert!(
        MapObservation::default()
            .observe_draw(1, 1, times(22))
            .is_err()
    );
    let mut map = initialized_map();
    for sample in [
        GameRenderTimes {
            radar_ms: 9_876,
            ..times(22)
        },
        GameRenderTimes {
            tooltip_ms: 9_876,
            ..times(22)
        },
        GameRenderTimes {
            message_ms: Some(0),
            ..times(22)
        },
        GameRenderTimes {
            message_ms: None,
            ..times(22)
        },
    ] {
        assert!(map.observe_draw(1, 1, sample).is_err());
        assert!(
            map.draws.is_empty(),
            "rejected observation must not advance schedule"
        );
    }
    map.observe_draw(1, 1, times(22)).unwrap();
}

#[test]
fn bomb_and_fire_snapshots_read_retained_owners_without_advancing_state() {
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
    use crate::sim::{timer::CdTimer, world::Simulation};

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nIvanTimedDelay=450\n[InfantryTypes]\n0=IVAN\n\
         [VehicleTypes]\n0=HTNK\n[IVAN]\nStrength=125\n[HTNK]\nStrength=400\n",
    ))
    .unwrap();
    let mut sim = Simulation::new();
    let planter = sim
        .spawn_object_at_height("IVAN", "Player", 10, 10, 0, 0, &rules)
        .unwrap();
    let carrier = sim
        .spawn_object_at_height("HTNK", "Computer1", 11, 10, 0, 0, &rules)
        .unwrap();
    sim.session_mut_for_test().set_binary_frame_for_test(17);
    sim.bomb_attach_for_test(planter, Some(carrier), &rules);
    let entity = sim.entity_mut_for_test(planter).unwrap();
    entity.last_fire_frame.set_for_test(16);
    entity.body_frame_counter.set_for_test(u32::MAX);
    entity
        .seldom
        .rearm_timer
        .set_for_test(CdTimer::from_raw(16, 50));
    let hash = sim.state_hash();
    let rng = sim.rng_state();
    let snapshot = sim.bomb_observation(MAX_OBSERVATION_SAMPLES + 1);
    assert_eq!(snapshot.carriers, vec![carrier]);
    assert_eq!(snapshot.records.len(), 1);
    assert_eq!(snapshot.records[0].carrier_id, carrier);
    assert_eq!(snapshot.records[0].planter_id, Some(planter));
    assert_eq!(snapshot.records[0].planter_house, "Player");
    assert_eq!(snapshot.records[0].start_frame, 17);
    assert_eq!(snapshot.records[0].end_frame, 467);
    assert_eq!(bomb_sample_count(&snapshot), 3);
    assert_eq!(
        fire_observation(sim.entities().get(planter).unwrap(), 17),
        json!({"last_fire_frame": 16, "body_counter": u32::MAX, "stage_value": 0,
            "rearm": {"start_frame": 16, "duration": 50, "remaining": 49}})
    );
    assert_eq!(sim.state_hash(), hash);
    assert_eq!(sim.rng_state(), rng);
    sim.bomb_defuse_for_test(carrier);
    let retired = sim.bomb_observation(MAX_OBSERVATION_SAMPLES + 1);
    assert!(retired.carriers.is_empty());
    assert!(retired.records.is_empty());
}

#[test]
fn radiation_observer_preserves_composite_progress_geometry_hash_and_rng() {
    use crate::app::presentation::radiation_beams::RadiationBeams;
    use crate::render::surface_line::{SurfaceDraw, SurfaceLineBlend, SurfaceLineViewport};
    use crate::sim::{
        combat::radiation_beam::RadiationBeamBirth, projectile::ProjectileCoord, world::Simulation,
    };
    use crate::util::native_x87::NativeF64Bits;

    let sim = Simulation::new();
    let hash = sim.state_hash();
    let rng = sim.rng_state();
    let main = crate::sim::rng::MainRng::new(1).draws();
    let mut beams = RadiationBeams::default();
    beams.create(
        RadiationBeamBirth {
            frame: 7,
            from: ProjectileCoord::new(256, 256, 0),
            to: ProjectileCoord::new(768, 256, 0),
            z_adjust: -32,
            color: [0, 255, 0],
            house: None,
            house_color: crate::sim::combat::radiation_beam::BeamHouseColor::None,
            duration: 15,
            amplitude: NativeF64Bits::from_bits(40.0_f64.to_bits()),
            eruption: false,
        },
        |_, _| [0; 3],
    );
    let initial =
        serde_json::to_value(MapRadiationBeamObservation::capture(&beams).unwrap()).unwrap();
    assert_eq!(initial["live"][0]["progress"], 0);
    assert!(initial["live"][0]["length_bits"].is_null());
    let viewport = SurfaceLineViewport {
        camera: [0, 0],
        clip: [0, 0, 2048, 2048],
        z_origin_y: 0,
        zoom: 1.0,
    };

    for _ in 0..14 {
        beams.composite(60, viewport, &main, |_| true);
    }
    let draws = beams.draws().to_vec();
    assert!(!draws.is_empty());
    let retained = serde_json::to_value(beams.observation()).unwrap();
    let snapshot =
        serde_json::to_value(MapRadiationBeamObservation::capture(&beams).unwrap()).unwrap();
    assert_eq!(snapshot["live"][0]["progress"], 14);
    assert_eq!(snapshot["composites"][0]["progress_after"], 14);
    let SurfaceDraw::Line(line) = draws[0] else {
        panic!("expected actual beam line")
    };
    let SurfaceLineBlend::Replace(word) = line.blend else {
        panic!("expected packed beam color")
    };
    assert_eq!(
        snapshot["segments"][0],
        json!({
        "from": line.from, "to": line.to, "z_adjust": line.z_adjust, "rgb565": word})
    );
    assert_eq!(
        serde_json::to_value(MapRadiationBeamObservation::capture(&beams).unwrap()).unwrap(),
        snapshot
    );
    assert_eq!(serde_json::to_value(beams.observation()).unwrap(), retained);
    assert_eq!(beams.draws(), draws.as_slice());
    beams.composite(60, viewport, &main, |_| true);
    let expired =
        serde_json::to_value(MapRadiationBeamObservation::capture(&beams).unwrap()).unwrap();
    assert!(expired["live"].as_array().unwrap().is_empty());
    assert_eq!(expired["composites"][0]["progress_before"], 14);
    assert_eq!(expired["composites"][0]["progress_after"], 15);
    assert_eq!(expired["composites"][0]["expired"], true);
    assert!(!expired["segments"].as_array().unwrap().is_empty());
    assert_eq!(sim.state_hash(), hash);
    assert_eq!(sim.rng_state(), rng);
}

#[test]
#[ignore = "slow; CI runs it"]
fn cloak_runtime_snapshot_reads_timers_and_membership_without_advancing_state() {
    use crate::rules::retail_ini_fixture::retail_battle_rules;
    use crate::sim::cloak_disguise::CloakTickFacts;

    let Some(retail) = retail_battle_rules() else {
        return;
    };
    let mut sim = crate::sim::arena_fixture::rival_water_arena(&retail.rules, 0xC10A_0028, 64);
    let sub = sim
        .spawn_object("SUB", "Americans", 24, 24, 64, &retail.rules)
        .unwrap();

    let mut rng = sim.scenario_rng_mut_for_test().clone();
    let cloak = sim
        .entity_mut_for_test(sub)
        .unwrap()
        .cloak_mut_for_test()
        .unwrap();
    cloak.tick(
        CloakTickFacts::new(17, true, true, false, true, 5, 18, 9, false, true, false),
        &mut rng,
    );
    *sim.scenario_rng_mut_for_test() = rng;
    let hash = sim.state_hash();
    let rng = sim.rng_state();
    let actor = sim.entities().get(sub).unwrap();
    let cloak = actor.cloak().unwrap();
    let retained = *cloak;
    assert!(actor.in_playfield());
    assert_eq!(
        cloak_runtime_observation(cloak, actor.in_playfield(), 18),
        json!({"in_playfield": true, "step_delta_i32": 1, "step_speed_i32": 5,
            "step_timer": {"start_frame": 17, "duration": 5, "remaining": 4},
            "recloak_delay": {"start_frame": 0, "duration": 0, "remaining": 0}})
    );
    assert_eq!(*cloak, retained);
    assert_eq!(sim.state_hash(), hash);
    assert_eq!(sim.rng_state(), rng);
}

#[test]
#[ignore = "slow; CI runs it"]
fn temporal_snapshots_read_public_owners_without_advancing_state() {
    use crate::rules::retail_ini_fixture::retail_battle_rules;
    use crate::sim::{temporal::TemporalState, world::Simulation};

    let Some(retail) = retail_battle_rules() else {
        return;
    };
    let mut sim = Simulation::new();
    let fv = sim
        .spawn_object_at_height("FV", "Player", 10, 10, 0, 0, &retail.rules)
        .unwrap();
    let cleg = sim
        .spawn_object_at_height("CLEG", "Player", 10, 9, 0, 0, &retail.rules)
        .unwrap();
    let other = sim
        .spawn_object_at_height("E1", "Player", 9, 10, 0, 0, &retail.rules)
        .unwrap();
    let victim = sim
        .spawn_object_at_height("HTNK", "Computer1", 11, 10, 0, 0, &retail.rules)
        .unwrap();

    let cargo = sim
        .entity_mut_for_test(fv)
        .unwrap()
        .passenger_role_mut_for_test()
        .cargo_mut()
        .unwrap();
    cargo.board_forced_chain(&[(cleg, 1.0)]);
    cargo.board_forced_chain(&[(other, 1.0)]);
    sim.entity_mut_for_test(victim)
        .unwrap()
        .set_temporal_for_test(TemporalState::warped_by_for_test(cleg));
    let hash = sim.state_hash();
    let rng = sim.rng_state();
    let snapshot = temporal_observation(sim.entities().get(fv).unwrap());
    assert_eq!(
        snapshot,
        json!({"has_link": false, "warp_target": null, "chain_head": null,
            "inside_transport": null,
            "cargo": {"count": 2, "passengers": [other, cleg]}})
    );
    assert_eq!(temporal_sample_count(&snapshot), 3);
    assert_eq!(temporal_sample_count(&Value::Null), 0);
    assert_eq!(
        temporal_observation(sim.entities().get(cleg).unwrap()),
        json!({"has_link": true, "warp_target": null, "chain_head": null,
            "inside_transport": null, "cargo": null})
    );
    let target = temporal_observation(sim.entities().get(victim).unwrap());
    assert_eq!(target["has_link"], false);
    assert_eq!(target["chain_head"], cleg);
    assert_eq!(sim.state_hash(), hash);
    assert_eq!(sim.rng_state(), rng);
}

#[test]
fn spawn_snapshots_preserve_current_type_and_ordered_pool_without_advancing_state() {
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
    use crate::sim::{
        combat::{Health, TargetKind},
        game_entity::GameEntity,
        spawn_manager::{SpawnManagerState, SpawnSlot, SpawnSlotState},
        timer::CdTimer,
        world::Simulation,
    };

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=CARRIER\n[CARRIER]\nStrength=800\nSpawnsNumber=3\n",
    ))
    .unwrap();
    let mut sim = Simulation::new();
    let owner = sim.intern("Player");
    let carrier_type = sim.intern("CARRIER");
    let hornet_type = sim.intern("HORNET");
    let mut entity = GameEntity::new_at_frame_zero_for_test(
        1,
        10,
        10,
        0,
        0,
        owner,
        Health::new(800),
        carrier_type,
        crate::map::entities::EntityCategory::Unit,
        0,
        5,
        true,
    );
    assert_eq!(
        spawn_observation(&sim, &entity, &rules).unwrap(),
        Value::Null
    );
    assert_eq!(spawn_sample_count(&Value::Null), 0);
    let states = [
        SpawnSlotState::ReadyDocked,
        SpawnSlotState::Reloading,
        SpawnSlotState::InFlight,
        SpawnSlotState::KamikazeWait,
        SpawnSlotState::Attacking,
        SpawnSlotState::ComingHome,
        SpawnSlotState::Regenerating,
    ];

    let slots = states
        .iter()
        .enumerate()
        .map(|(index, &state)| {
            SpawnSlot::for_test(
                (state != SpawnSlotState::Regenerating).then_some(100 - index as u64),
                state,
                CdTimer::from_raw(-1, index as i32),
                state == SpawnSlotState::KamikazeWait,
            )
        })
        .collect();
    let mut manager = SpawnManagerState::for_test(hornet_type, slots);
    manager.set_rates_for_test(600, 150);
    manager.set_update_timer_for_test(CdTimer::from_raw(i32::MIN, 10));
    manager.set_target(Some(TargetKind::Entity(42)));
    entity.set_spawn_manager_for_test(Box::new(manager.clone()));
    let hash = sim.state_hash();
    let rng = sim.rng_state();
    let snapshot = spawn_observation(&sim, &entity, &rules).unwrap();
    assert_eq!(snapshot["type_spawns_number"], 3);
    assert_eq!(snapshot["spawn_type"], "HORNET");
    assert_eq!(snapshot["mode"], "Idle");
    assert_eq!(snapshot["count_docked"], 2);
    assert_eq!(snapshot["count_alive"], 6);
    assert_eq!(snapshot["regen_rate"], 600);
    assert_eq!(snapshot["reload_rate"], 150);
    assert_eq!(snapshot["current_target"], Value::Null);
    assert_eq!(snapshot["queued_target"], json!({"Entity": 42}));
    assert_eq!(
        snapshot["update_timer"],
        json!({"start_frame": i32::MIN, "duration": 10})
    );
    assert_eq!(
        snapshot["spawn_timer"],
        json!({"start_frame": -1, "duration": 0})
    );
    assert_eq!(snapshot["slots"][0]["child"], 100);
    assert_eq!(snapshot["slots"][1]["child"], 99);
    assert_eq!(snapshot["slots"][6]["child"], Value::Null);
    for (index, state) in states.into_iter().enumerate() {
        assert_eq!(snapshot["slots"][index]["state"], json!(state));
        assert_eq!(
            snapshot["slots"][index]["timer"],
            json!({"start_frame": -1, "duration": index})
        );
        assert_eq!(snapshot["slots"][index]["is_missile"], index == 3);
    }
    assert_eq!(spawn_sample_count(&snapshot), 8);
    assert_eq!(entity.spawn_manager(), Some(&manager));
    assert_eq!(sim.state_hash(), hash);
    assert_eq!(sim.rng_state(), rng);
}

#[test]
fn spawn_snapshots_charge_manager_and_slots_and_commit_only_within_budget() {
    for available in [4, 5] {
        let mut map = MapObservation {
            sample_count: MAX_OBSERVATION_SAMPLES - available,
            ..Default::default()
        };
        let result = map.observe_frame(
            MapFrameObservation {
                completed_steps: 0,
                simulation_tick: 0,
                binary_frame: 0,
                total_simulation_ms: 0,
                actors: vec![json!({"spawns": {"slots": [{}, {}, {}]}})],
                houses: vec![],
                missing_actor_ids: vec![],
                terrain: vec![],
                effects: None,
                lasers: None,
                electric_bolts: None,
                radiation_beams: None,
                bombs: None,
                crates: None,
                input: None,
                audio_state: None,
            },
            BTreeSet::new(),
        );
        assert_eq!(result.is_ok(), available == 5);
        assert_eq!(map.frames.len(), usize::from(available == 5));
        assert_eq!(
            map.sample_count,
            if available == 5 {
                MAX_OBSERVATION_SAMPLES
            } else {
                MAX_OBSERVATION_SAMPLES - available
            }
        );
    }
}

#[test]
fn building_placement_projection_reads_actual_issuer_and_independent_saved_target() {

    let mut input = crate::app::input::state::MatchInputState::new(
        crate::app::input::hotkeys::HotkeyBindings::default(),
    );
    let mut interner = crate::sim::intern::StringInterner::new();
    interner.intern("UnrelatedFirstEntry");
    let issuer = interner.intern("ActualIssuer");
    let empty = json!({
        "current": null, "saved_retry": null,
        "current_preview_present": false, "saved_preview_present": false
    });
    let observed = MapBuildingPlacementObservation::capture(&input, &interner);
    assert_eq!(observed.sample_count(), 1);
    assert_eq!(serde_json::to_value(observed).unwrap(), empty);

    assert!(input.begin_building_placement("GAPOWR", 20, issuer));
    input.submit_building_placement(&mut crate::app::sidebar_projection::SidebarModel::default());
    assert!(input.begin_building_placement("GAPILL", 40, issuer));
    let observed = MapBuildingPlacementObservation::capture(&input, &interner);
    assert_eq!(observed.sample_count(), 3);
    let expected = json!({
        "current": {"type_id": "GAPILL", "product_id": 40, "issuer": "ActualIssuer"},
        "saved_retry": {"type_id": "GAPOWR", "product_id": 20, "issuer": "ActualIssuer"},
        "current_preview_present": false, "saved_preview_present": false
    });
    assert_eq!(serde_json::to_value(observed).unwrap(), expected);
    assert_eq!(
        serde_json::to_value(MapBuildingPlacementObservation::capture(&input, &interner)).unwrap(),
        expected,
        "observing does not consume the saved retry"
    );

    input.building_placement_preview = Some(crate::sim::production::BuildingPlacementPreview {
        rx: 106,
        ry: 34,
        width: 1,
        height: 1,
        valid: false,
        in_build_area: true,
        foundation_visible: true,
        reason: Some(crate::sim::production::BuildingPlacementError::BlockedTerrain),
        cells: vec![crate::sim::production::BuildingPlacementCell {
            coord: (106, 34),
            valid: false,
            level: -128,
            slope: 1,
        }],
        wall_autofill_cells: vec![],
    });
    let observed = MapBuildingPlacementObservation::capture(&input, &interner);
    assert_eq!(
        observed.sample_count(),
        5,
        "preview and cell consume bounded observation samples"
    );
    let value = serde_json::to_value(observed).unwrap();
    assert_eq!(
        value["current_preview"]["cells"],
        json!([{ "coord": [106,34], "valid": false, "level": -128, "slope": 1 }])
    );
    assert_eq!(value["current_preview"]["in_build_area"], true);
    assert_eq!(value["current_preview"]["foundation_visible"], true);
    assert!(
        input.building_placement_preview.is_some(),
        "observation retains the actual preview"
    );
    input.building_placement_preview = None;

    input.building_placement_pointer_expired(40);
    let orphan = MapBuildingPlacementObservation::capture(&input, &interner);
    assert_eq!(orphan.current.as_ref().unwrap().product_id, None);
    assert_eq!(orphan.current.as_ref().unwrap().type_id, "GAPILL");
    assert_eq!(orphan.saved_retry.as_ref().unwrap().product_id, Some(20));

    input.reset_targeting_for_new_world();
    let reset = MapBuildingPlacementObservation::capture(&input, &interner);
    assert_eq!(reset.sample_count(), 1);
    assert_eq!(serde_json::to_value(reset).unwrap(), empty);
}

#[test]
fn selection_scope_projection_and_hud_rows_serialize_and_charge_samples() {
    let mut scope = crate::app::types::TypeSelectInputState::default();
    let navigation =
        crate::app::input::dispatch::selection_navigation::CategoryNavigation::default();
    assert_eq!(
        serde_json::to_value(MapSelectionScopeObservation::capture(&scope, &navigation)).unwrap(),
        json!({"mode": "ordinary", "across_map": false, "last_outcome_key": null,
            "retained_navigation": [], "health_category": -1, "veterancy_category": -1})
    );
    scope.finish_tap(crate::app::types::TypeSelectOutcome::Map, true);
    let mut observed_scope = MapSelectionScopeObservation::capture(&scope, &navigation);

    observed_scope.retained_navigation = vec![7, 9, 7];
    let input = MapInputObservation {
        selected_ids: vec![7, 9],
        selection_pending: true,
        target_line_remaining: 0,
        target_line_active: false,
        planning_active: false,
        planning_paths: Vec::new(),
        local_input: Some(MapLocalInputObservation {
            camera_top_left: [0.0, 0.0],
            camera_zoom: 1.0,
            follow_target: None,
            repair_mode: false,
            sell_mode: false,
            targeting: None,
            building_placement: None,
            main_rng_cursor: [0, 103],
            selection_voice_enabled: true,
            selection_voice_requests: vec![MapSelectionVoiceRequest {
                speaker_id: 7,
                sound_id: "SelectVoice".into(),
            }],
            selection_scope: observed_scope,
            hud_messages: vec![
                "Units selected across SCREEN.".into(),
                "Units selected across MAP.".into(),
            ],
        }),
    };
    assert_eq!(
        input.sample_count(),
        9,
        "two selections, one voice, one scope, three retained entries and two HUD rows"
    );
    let observed = serde_json::to_value(&input).unwrap();
    assert!(observed["local_input"].get("building_placement").is_none());
    assert_eq!(
        observed["local_input"]["selection_scope"],
        json!({"mode": "type", "across_map": true, "last_outcome_key": "MSG:SelAcrossMap",
            "retained_navigation": [7, 9, 7], "health_category": -1, "veterancy_category": -1})
    );
    assert_eq!(
        observed["local_input"]["hud_messages"],
        json!([
            "Units selected across SCREEN.",
            "Units selected across MAP."
        ])
    );
    assert_eq!(
        scope.selection_scope_view(),
        ("type", true, Some("MSG:SelAcrossMap")),
        "read-only observation preserves the shared owner"
    );
}

#[test]
fn sidebar_target_resolution_reads_current_visible_slots_and_rejects_absent_controls() {
    let mut view = MapSidebarObservation {
        active_tab: "building",
        scroll_rows: 0,
        max_scroll_rows: 0,
        tabs: vec![MapSidebarTab {
            tab: "building",
            rect: [660.0, 170.0, 30.0, 20.0],
            active: true,
            disabled: false,
        }],
        items: vec![MapSidebarItem {
            slot: 3,
            type_id: "GAPOWR".to_owned(),
            super_weapon_section: None,
            display_name: "Grizzly Battle Tank".into(),
            rect: [720.0, 220.0, 60.0, 48.0],
            cost: Some(800),
            queue_category: "Building".to_owned(),
            enabled: false,
            progress: 0.0,
            queued_count: 0,
            is_building_this_type: false,
            is_ready: false,
            is_on_hold: false,
            is_armed: false,
            is_superweapon: false,
        }],
        scroll_up: MapSidebarControl {
            rect: [660.0, 570.0, 20.0, 20.0],
            disabled: true,
        },
        scroll_down: MapSidebarControl {
            rect: [690.0, 570.0, 20.0, 20.0],
            disabled: true,
        },
        mode_buttons: [
            MapSidebarToggle {
                rect: [660.0, 158.0, 20.0, 20.0],
                disabled: false,
                active: false,
            },
            MapSidebarToggle {
                rect: [700.0, 158.0, 20.0, 20.0],
                disabled: false,
                active: false,
            },
        ],
    };
    let target = MapSidebarTarget::Cameo {
        type_id: "GAPOWR".to_owned(),
    };

    assert_eq!(view.resolve(&target, [800, 600]).unwrap(), ([750, 244], 3));
    view.items[0].slot = 1;
    view.items[0].rect[1] = 180.0;
    assert_eq!(view.resolve(&target, [800, 600]).unwrap(), ([750, 204], 1));
    view.items[0].type_id = "GAPILE".to_owned();
    assert!(view.resolve(&target, [800, 600]).is_err());
    assert!(
        view.resolve(&MapSidebarTarget::ScrollDown {}, [800, 600])
            .is_err()
    );
    view.scroll_down.disabled = false;
    assert_eq!(
        view.resolve(&MapSidebarTarget::ScrollDown {}, [800, 600])
            .unwrap()
            .0,
        [700, 580]
    );
    assert!(
        view.resolve(&MapSidebarTarget::ScrollDown {}, [640, 480])
            .is_err()
    );
    assert_eq!(
        view.resolve(&MapSidebarTarget::Repair {}, [800, 600])
            .unwrap()
            .0,
        [670, 168]
    );
    assert_eq!(
        view.resolve(&MapSidebarTarget::Sell {}, [800, 600])
            .unwrap()
            .0,
        [710, 168]
    );
    view.mode_buttons[1].disabled = true;
    assert!(
        view.resolve(&MapSidebarTarget::Sell {}, [800, 600])
            .is_err()
    );
}

fn command_bar_fixture() -> (
    crate::ui::sidebar::command_bar::CommandBarLayout,
    Vec<Option<usize>>,
    jimao_gui::Gui,
    [jimao_gui::NodeId; 12],
) {
    use jimao_gui::{Prop, Rect, Value};
    let layout = crate::ui::sidebar::command_bar::CommandBarLayout::new(
        [800, 600],
        168,
        [28, 32],
        [52, 32],
        [28, 32],
        true,
    )
    .unwrap();

    let index = command_bar_index("Guard").unwrap();
    let slots = vec![None, Some(index)];
    let rect = layout.slot(1).unwrap();
    let (mut gui, nodes) = crate::app::input::chrome_input::test_layer();
    let bar = nodes.command_bar;
    for (i, node) in bar.iter().enumerate() {
        let placed = if i == index {
            Some(rect)
        } else if i == 11 {
            Some(layout.left_cap)
        } else {
            None
        };
        if let Some(rect) = placed {
            let rect = Rect::new(rect.x as i32, rect.y as i32, rect.w as i32, rect.h as i32);
            gui.set(*node, Prop::HitRect, Value::Rect(rect)).unwrap();
        }
        gui.set(*node, Prop::Enabled, Value::Bool(placed.is_some()))
            .unwrap();
    }
    (layout, slots, gui, bar)
}

#[test]
fn command_bar_gesture_resolves_current_layout_and_retained_control() {
    use jimao_gui::{Prop, Rect, Value};
    let (layout, slots, mut gui, bar) = command_bar_fixture();
    let (receipt, handle) =
        MapCommandBarGestureReceipt::resolve("Guard", layout, &slots, (&gui, bar), [800, 600])
            .unwrap();
    assert_eq!(receipt.slot, Some(1));
    assert_eq!(handle, bar[command_bar_index("Guard").unwrap()]);
    let rect = crate::app::input::chrome_input::rect_of(&gui, handle).unwrap();
    assert!(rect.contains(
        receipt.resolved_position[0] as i32,
        receipt.resolved_position[1] as i32
    ));
    assert_eq!(i32::from(receipt.gadget_id), gui.id_of(handle).unwrap());

    gui.set(handle, Prop::Id, Value::Int(777)).unwrap();
    assert_eq!(
        MapCommandBarGestureReceipt::resolve("Guard", layout, &slots, (&gui, bar), [800, 600])
            .unwrap()
            .0
            .gadget_id,
        777
    );
    let moved = Rect::new(rect.x + 1, rect.y, rect.w, rect.h);
    gui.set(handle, Prop::HitRect, Value::Rect(moved)).unwrap();
    assert!(
        MapCommandBarGestureReceipt::resolve("Guard", layout, &slots, (&gui, bar), [800, 600])
            .is_err()
    );
}

#[test]
fn command_bar_thumb_uses_current_cap_without_inventing_a_button_list_slot() {
    use jimao_gui::{Prop, Rect, Value};
    for open in [true, false] {
        let (_, slots, mut gui, bar) = command_bar_fixture();
        let layout = crate::ui::sidebar::command_bar::CommandBarLayout::new(
            [800, 600],
            168,
            [28, 32],
            [52, 32],
            [28, 32],
            open,
        )
        .unwrap();
        let handle = bar[11];
        let rect = layout.left_cap;
        let rect = Rect::new(rect.x as i32, rect.y as i32, rect.w as i32, rect.h as i32);
        gui.set(handle, Prop::HitRect, Value::Rect(rect)).unwrap();
        gui.set(handle, Prop::Id, Value::Int(if open { 0xF0 } else { 0xF1 }))
            .unwrap();
        let (receipt, observed_handle) =
            MapCommandBarGestureReceipt::resolve("Thumb", layout, &slots, (&gui, bar), [800, 600])
                .unwrap();
        assert_eq!(observed_handle, handle);
        assert_eq!(receipt.slot, None);
        assert_eq!(receipt.gadget_id, if open { 0xF0 } else { 0xF1 });
        assert_eq!(
            receipt.resolved_position,
            if open { [18, 584] } else { [590, 584] }
        );
        let value = serde_json::to_value(receipt).unwrap();
        assert!(value.get("slot").is_none());
        assert!(
            value.get("thumb").is_none(),
            "pure resolution supplies no House observation"
        );
        gui.set(handle, Prop::Enabled, Value::Bool(false)).unwrap();
        assert!(
            MapCommandBarGestureReceipt::resolve("Thumb", layout, &slots, (&gui, bar), [800, 600])
                .is_err()
        );
    }
    assert_eq!(crate::ui::sidebar::command_bar::COMMAND_NAMES.len(), 11);
    assert!(command_bar_index("thumb").is_err());
}

#[test]
fn actor_retask_snapshot_preserves_tagged_suspended_references() {
    use crate::sim::{combat::TargetKind, components::NavTargetRef, game_entity::GameEntity};
    let mut entity = GameEntity::test_default(1, "MTNK", "Americans", 10, 20);
    entity
        .seldom
        .suspended_attack_target
        .set_for_test(Some(TargetKind::Cell(7, 8)));
    entity
        .navigation
        .set_suspended_nav_com_for_test(Some(NavTargetRef::object(42)));
    assert_eq!(
        retask_observation(&entity),
        json!({
            "suspended_target":{"Cell":[7,8]}, "suspended_nav":{"Object":{"id":42}}
        })
    );
    entity
        .seldom
        .suspended_attack_target
        .set_for_test(Some(TargetKind::Entity(43)));
    entity
        .navigation
        .set_suspended_nav_com_for_test(Some(NavTargetRef::cell(9, 10)));
    assert_eq!(
        retask_observation(&entity),
        json!({
            "suspended_target":{"Entity":43}, "suspended_nav":{"Cell":{"rx":9,"ry":10}}
        })
    );
    entity.seldom.suspended_attack_target.set_for_test(None);
    entity.navigation.set_suspended_nav_com_for_test(None);
    assert_eq!(
        retask_observation(&entity),
        json!({"suspended_target":null,"suspended_nav":null})
    );
}

#[test]
fn observations_require_l0_then_every_committed_frame_and_bound_retained_samples() {
    let frame = |step, tick| MapFrameObservation {
        completed_steps: step,
        simulation_tick: tick,
        binary_frame: tick as u32,
        total_simulation_ms: tick * 22,
        actors: Vec::new(),
        houses: Vec::new(),
        missing_actor_ids: Vec::new(),
        terrain: Vec::new(),
        effects: None,
        input: None,
        lasers: None,
        electric_bolts: None,
        radiation_beams: None,
        bombs: None,
        crates: None,
        audio_state: None,
    };
    let mut map = initialized_map();
    assert!(map.observe_frame(frame(1, 1), BTreeSet::new()).is_err());
    map.observe_frame(frame(0, 0), BTreeSet::new()).unwrap();
    assert!(map.observe_frame(frame(0, 0), BTreeSet::new()).is_err());
    assert!(map.observe_frame(frame(1, 2), BTreeSet::new()).is_err());
    map.observe_frame(frame(1, 1), BTreeSet::new()).unwrap();
    let mut large = frame(2, 2);
    large.terrain = vec![Value::Null; MAX_OBSERVATION_SAMPLES + 1];
    assert!(map.observe_frame(large, BTreeSet::new()).is_err());
    let mut large = frame(2, 2);
    large.input = Some(MapInputObservation {
        selected_ids: (1..=MAX_OBSERVATION_SAMPLES as u64 + 1).collect(),
        selection_pending: false,
        target_line_remaining: 0,
        target_line_active: false,
        planning_active: false,
        planning_paths: Vec::new(),
        local_input: None,
    });
    assert!(map.observe_frame(large, BTreeSet::new()).is_err());
    assert_eq!(map.frames.len(), 2);
    assert_eq!(map.sample_count, 0);
}
