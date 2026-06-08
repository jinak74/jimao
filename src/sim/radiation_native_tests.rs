use super::*;
use crate::util::save_codec;

fn integer(value: &serde_json::Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn cell(value: &serde_json::Value) -> (u16, u16) {
    (
        u16::try_from(value[0].as_u64().unwrap()).unwrap(),
        u16::try_from(value[1].as_u64().unwrap()).unwrap(),
    )
}

fn assert_light_lifecycle(map: &str, packet: &'static str) {
    use crate::sim::light_sources::LightingEvent;

    let Some((root, _)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let scene = crate::headless_scenario::load(&root, map, 0).unwrap();
    let rules = &scene.runtime.resources.rules;
    let terrain = scene.sim().resolved_terrain.as_ref();
    let native = crate::test_fixture::json(packet);
    for history in native["histories"].as_array().unwrap() {
        let name = history["name"].as_str().unwrap();
        let input = &history["input"];
        assert_eq!(
            scene.sim().session.theater(),
            input["setup"]["theater"]["source_value"].as_str().unwrap()
        );
        let center = cell(&input["center"]);
        let weapon = rules
            .weapon(input["source"]["weapon"].as_str().unwrap())
            .unwrap();
        assert_eq!(weapon.rad_level, integer(&input["source"]["rad_level"]));
        let spread = crate::sim::combat::cell_spread::whole_cells(
            rules
                .warhead(weapon.warhead.as_deref().unwrap())
                .unwrap()
                .cell_spread_f64,
        );
        assert_eq!(spread, integer(&input["source"]["spread"]));
        for supplied in input["setup"]["geometry"]["allocated"].as_array().unwrap() {
            let at = cell(&supplied["cell"]);
            let actual = terrain.unwrap().cell(at.0, at.1).unwrap();
            assert_eq!(i32::from(actual.level), integer(&supplied["level"]));
            assert_eq!(i32::from(actual.slope_type), integer(&supplied["slope"]));
        }
        let detonation = RadDetonation {
            rx: center.0,
            ry: center.1,
            rad_level: weapon.rad_level,
            spread,
            rad_type: None,
            firing_house: None,
            invoker: None,
        };
        let mut state = RadiationState::default();
        let mut events = crate::sim::light_sources::LightingSources::default();
        let mut source = None;
        let mut publish = |events: &mut crate::sim::light_sources::LightingSources| {
            for event in events.take_pending() {
                match event {
                    LightingEvent::Radiation {
                        center: at,
                        source: next,
                    } => {
                        assert_eq!(at, center);
                        source = next;
                    }
                    other => panic!("unexpected radiation owner publication {other:?}"),
                }
            }
            source.clone()
        };
        state.apply_detonation(
            detonation.clone(),
            0,
            &scene.sim().session.theater(),
            rules,
            terrain,
            &mut events,
        );
        let mut current_source = publish(&mut events);
        let mut frame = 0;
        let refresh = input["refresh_frame"].as_u64().map(|frame| frame as u32);
        for stage in history["stages"].as_array().unwrap() {
            let expected = &stage["state"];
            let end = expected["frame"].as_u64().unwrap() as u32;
            while frame < end {
                frame += 1;
                if refresh == Some(frame) {
                    state.apply_detonation(
                        detonation.clone(),
                        frame,
                        &scene.sim().session.theater(),
                        rules,
                        terrain,
                        &mut events,
                    );
                }
                state.tick_decay(frame, rules, terrain, &mut events);
                current_source = publish(&mut events);
            }
            if expected["site"].is_null() {
                assert!(
                    state.site_at(center).is_none(),
                    "{name} frame{frame}: removal"
                );
                assert!(
                    current_source.is_none(),
                    "{name} frame{frame}: source removal"
                );
            } else {
                let actual = state.site_at(center).unwrap();
                let site = &expected["site"];
                for (value, key) in [
                    (actual.radius_leptons, "radius"),
                    (actual.level, "level"),
                    (actual.level_steps, "level_steps"),
                    (actual.duration, "duration"),
                    (actual.remaining, "remaining"),
                ] {
                    assert_eq!(value, integer(&site[key]), "{name} frame{frame} {key}");
                }
                assert_eq!(
                    actual.level_timer.start_frame(),
                    integer(&site["level_timer"][0]),
                    "{name} frame{frame}"
                );
                assert_eq!(
                    actual.level_timer.duration(),
                    integer(&site["level_timer"][1]),
                    "{name} frame{frame}"
                );
                assert_eq!(
                    serde_json::json!([
                        actual.light.timer.start_frame(),
                        actual.light.timer.duration()
                    ]),
                    site["light_timer"],
                    "{name} frame{frame}: independent light clock"
                );
                assert_eq!(serde_json::json!(actual.light.base_tint), site["tint"]);
                assert_eq!(actual.light.decrement, integer(&site["light_decrement"]));
                let light = &expected["light"];
                let actual = current_source.as_ref().expect("retained native source");
                assert_eq!(
                    actual.intensity,
                    integer(&light["intensity"]),
                    "{name} frame{frame}: source intensity"
                );
                assert_eq!(
                    serde_json::json!(actual.tint),
                    light["tint"],
                    "{name} frame{frame}: source tint"
                );
                assert_eq!(actual.radius_leptons, integer(&light["radius"]));
                assert_eq!(actual.active, light["active"].as_u64().unwrap() != 0);
            }
            for sample in expected["samples"].as_array().unwrap() {
                let at = cell(&sample["cell"]);
                assert_eq!(
                    format!("{:016x}", state.cell_level(at).to_bits()),
                    sample["radiation_bits"],
                    "{name} frame{frame} Cell{at:?}"
                );
                let registered = state.site_at(at).is_some();
                assert_eq!(
                    registered,
                    sample["radsite"].as_u64().unwrap() != 0,
                    "{name} frame{frame}: Cell registration{at:?}"
                );
            }
            if name == "same_center_refresh" && frame == 134 {

                let mut world = crate::sim::world::Simulation::with_seed(0);
                world.session.set_binary_frame_for_test(frame);
                world
                    .session
                    .set_theater_for_test(scene.sim().session.theater().to_owned());
                *world.radiation = state.clone();
                let before = world.state_hash();
                let bytes = save_codec::serialize(&state).unwrap();
                let restored: RadiationState = save_codec::deserialize(&bytes).unwrap();
                assert_eq!(
                    save_codec::serialize(&restored).unwrap(),
                    bytes,
                    "raw component round-trip preserves retained clock bytes"
                );
                world
                    .radiation
                    .sites
                    .get_mut(&center)
                    .unwrap()
                    .light
                    .timer
                    .start(46, 90);
                assert_ne!(
                    before,
                    world.state_hash(),
                    "retained source clock is hashed"
                );

                state = restored;
            }
        }
        assert!(state.sites().next().is_none());
    }
}

#[test]
fn restore_rejects_missing_or_duplicate_radiation_update_slots() {
    use crate::sim::snapshot::SnapshotRestoreError;
    let mut sim = crate::sim::world::Simulation::new();
    sim.radiation.apply_detonation(
        RadDetonation {
            rx: 10,
            ry: 10,
            rad_level: 500,
            spread: 2,
            rad_type: None,
            firing_house: None,
            invoker: None,
        },
        0,
        &sim.session.theater(),
        RuleSet::empty_for_test(),
        None,
        &mut crate::sim::light_sources::LightingSources::default(),
    );
    sim.radiation.creation_order.push((10, 10));
    assert_eq!(
        sim.restore_after_snapshot_load(),
        Err(SnapshotRestoreError::InvalidRadiationSiteOrder(
            "duplicate radiation site in update order"
        ))
    );
    sim.radiation.creation_order.clear();
    assert_eq!(
        sim.restore_after_snapshot_load(),
        Err(SnapshotRestoreError::InvalidRadiationSiteOrder(
            "radiation site is missing from update order"
        ))
    );
}

#[test]
fn equal_current_fields_with_different_update_order_hash_differently() {
    let mut forward = crate::sim::world::Simulation::new();
    let mut reverse = crate::sim::world::Simulation::new();
    let centers = [(17, 24), (31, 24)];
    for (world, order) in [
        (&mut forward, centers),
        (&mut reverse, [centers[1], centers[0]]),
    ] {
        for (rx, ry) in order {
            world.radiation.apply_detonation(
                RadDetonation {
                    rx,
                    ry,
                    rad_level: 500,
                    spread: 10,
                    rad_type: None,
                    firing_house: None,
                    invoker: None,
                },
                0,
                &world.session.theater(),
                RuleSet::empty_for_test(),
                None,
                &mut crate::sim::light_sources::LightingSources::default(),
            );
        }
    }
    let bits = |state: &RadiationState| {
        state
            .iter_cells()
            .map(|(cell, level)| (cell, level.to_bits()))
            .collect::<Vec<_>>()
    };
    assert_eq!(bits(&forward.radiation), bits(&reverse.radiation));
    assert_ne!(
        forward.state_hash(),
        reverse.state_hash(),
        "equal current levels must not hide a different future subtraction order"
    );
}

#[test]
fn serialized_radius_that_changes_future_decay_is_hash_relevant() {
    let mut original = crate::sim::world::Simulation::new();
    original.radiation.apply_detonation(
        RadDetonation {
            rx: 17,
            ry: 24,
            rad_level: 500,
            spread: 10,
            rad_type: None,
            firing_house: None,
            invoker: None,
        },
        0,
        &original.session.theater(),
        RuleSet::empty_for_test(),
        None,
        &mut crate::sim::light_sources::LightingSources::default(),
    );
    let mut restored = crate::sim::world::Simulation::new();
    *restored.radiation =
        save_codec::deserialize(&save_codec::serialize(&original.radiation).unwrap()).unwrap();
    restored
        .radiation
        .sites
        .get_mut(&(17, 24))
        .unwrap()
        .radius_leptons += 1;
    assert_eq!(original.restore_after_snapshot_load(), Ok(()));
    assert_eq!(restored.restore_after_snapshot_load(), Ok(()));
    assert_eq!(
        original.radiation.cell_level((24, 24)).to_bits(),
        restored.radiation.cell_level((24, 24)).to_bits()
    );
    assert_ne!(
        original.state_hash(),
        restored.state_hash(),
        "admitted saved radii control future decay even with equal current cells"
    );
}
