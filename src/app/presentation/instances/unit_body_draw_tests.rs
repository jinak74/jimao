use super::*;
use crate::app::presentation::frame::ObjectRecord;
use crate::assets::asset_manager::AssetManager;
use crate::map::source::test_support::TestDirectory;
use crate::rules::ini_parser::IniFile;
use crate::rules::retail_ini_fixture::{retail_assets, retail_battle_rules};
use crate::rules::ruleset::RuleSet;
use crate::rules::voxel_frame_catalog::{
    detect_hva_frame_count, draws_turret_parts, seed_layers_for, unit_atlas_variants,
    voxel_image_id,
};
use crate::sim::world::Simulation;

#[test]
#[ignore = "slow; CI runs it"]
fn water_voxel_draw_switches_live_cell_model_and_preserves_bridge_dispatch() {
    use crate::map::resolved_terrain::{NativeCellQuery, test_flat_cell, test_grid};
    use crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch;
    use crate::rules::terrain_rules::LandType;

    let Some(retail) = retail_battle_rules_for_map_with_patch(
        "Hills.mmx",
        &IniFile::from_str("[ROBO]\nWaterImage=MTNK\nIsSimpleDeployer=yes\nUnloadingClass=HTNK\n"),
    ) else {
        return;
    };
    let rules = &retail.rules;
    let terrain = test_grid(40, 40, |x, y| {
        let mut cell = test_flat_cell(x, y);
        cell.land_type = if x == 10 {
            LandType::Water.as_index()
        } else {
            LandType::Beach.as_index()
        };
        cell
    });
    let cells = NativeCellQuery::isolated(&terrain);
    let mut sim = Simulation::new();

    let id = sim
        .spawn_object("ROBO", "Americans", 10, 10, 0, rules)
        .unwrap();
    let record = ObjectRecord::of_test_sim(&sim, rules, id);
    let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&record.position);
    assert_eq!(
        (
            rules.ares(),
            rules.object("ROBO").unwrap().water_image(),
            record.on_bridge(),
            cells.land_type(cells.lookup_world(x, y)),
        ),
        (
            true,
            Some("MTNK"),
            false,
            i32::from(LandType::Water.as_index())
        ),
        "the production rules and frame supply the water-draw inputs"
    );
    let draw = |sim: &Simulation| {
        unit_body_draw(
            &ObjectRecord::of_test_sim(sim, rules, id),
            sim.interner(),
            Some(rules),
            EntityDrawBand::Ground,
            sim.session().binary_frame(),
            crate::render::draw_state::ObserverDrawContext::default(),
            Some(&cells),
        )
        .map(|(model, body)| (model.into_owned(), body))
        .unwrap()
    };
    let (model, body) = draw(&sim);
    assert_eq!(model, "MTNK");
    assert!(matches!(body, BodyDraw::Turret { .. }));
    sim.entity_mut_for_test(id)
        .unwrap()
        .set_unit_simple_deploy_for_test(true, false, false);
    assert_eq!(draw(&sim).0, "MTNK", "water wins over deployed art");
    sim.entity_mut_for_test(id).unwrap().set_on_bridge(true);
    assert_eq!(draw(&sim).0, "HTNK");
    let unit = sim.entity_mut_for_test(id).unwrap();
    unit.set_on_bridge(false);
    unit.set_unit_simple_deploy_for_test(false, false, false);
    unit.position.set_rx_for_test(11);
    assert_eq!(draw(&sim).0, "ROBO", "beach is outside the Water hook");
}

#[test]
fn normal_fly_pose_uses_strict_pitch_speed_gate_and_secondary_turn_sign() {
    use crate::rules::retail_ini_fixture::retail_battle_rules;
    use crate::sim::movement::{FacingClass, facing_class::RotationDirection};
    use crate::util::fixed_math::SimFixed;

    let Some(retail) = retail_battle_rules() else {
        return;
    };
    let object = retail.rules.object("SPYP").expect("stock Spy Plane");
    let mut sim = Simulation::new();
    let id = sim
        .spawn_object_limbo_at_height("SPYP", "Americans", 10, 10, 0, 0x40, &retail.rules)
        .expect("construct stock Fly");
    let entity = sim.entity_mut_for_test(id).unwrap();
    entity
        .locomotor
        .as_mut()
        .unwrap()
        .set_current_fly_speed_for_test(SimFixed::from_bits(16_384));
    let mut secondary = FacingClass::new(0, 4);
    assert!(secondary.set(0x4000, 0));
    entity.barrel_facing = Some(secondary);

    let production_pose = |sim: &Simulation| {
        let entity = sim.entities().get(id).unwrap();
        let record = ObjectRecord::of_test_sim(sim, &retail.rules, id);
        let (model, body) = unit_body_draw(
            &record,
            sim.interner(),
            Some(&retail.rules),
            EntityDrawBand::Top,
            sim.session().binary_frame(),
            crate::render::draw_state::ObserverDrawContext::default(),
            None,
        )
        .expect("stock Spy Plane passes production body admission");
        assert_eq!(model, "SPYP");
        assert!(
            entity.rocking.is_none(),
            "normal Fly pose has no rocking state"
        );
        let direction = entity
            .barrel_facing
            .as_ref()
            .and_then(|facing| facing.rotation_direction_at(sim.session().binary_frame()));
        let tilt = body_pose_with_angles(
            &record,
            EntityDrawBand::Top,
            object.tilt_crash_jumpjet,
            [0.0; 2],
            0.0,
            Some(object),
            direction,
        );
        (body, direction, tilt)
    };

    let (body, direction, tilt) = production_pose(&sim);
    assert_eq!(direction, Some(RotationDirection::Positive));
    assert!(matches!(body, BodyDraw::Composite));
    assert_eq!(tilt, None);

    let locomotor = sim
        .entity_mut_for_test(id)
        .unwrap()
        .locomotor
        .as_mut()
        .unwrap();

    let above_threshold = 0x3fd0_0000_0000_0001_u64;
    let mut saved = serde_json::to_value(&*locomotor).unwrap();
    saved["runtime_payload"]["Fly"]["current_speed_bits"] = serde_json::json!(above_threshold);
    *locomotor = serde_json::from_value(saved).unwrap();
    assert_eq!(
        locomotor.current_fly_speed().unwrap().bits(),
        above_threshold
    );
    let (_, direction, pose) = production_pose(&sim);
    assert_eq!(direction, Some(RotationDirection::Positive));
    let pose = pose.unwrap();
    assert!(
        matches!(pose, crate::render::unit_atlas::PoseTilt::FlyNormal { pitch: 0.0, roll } if (roll - 30.0_f32.to_radians()).abs() < 1.0e-6)
    );

    let entity = sim.entity_mut_for_test(id).unwrap();
    let mut secondary = FacingClass::new(0, 4);
    assert!(secondary.set(0xC000, 0));
    entity.barrel_facing = Some(secondary);
    let (_, direction, pose) = production_pose(&sim);
    assert_eq!(direction, Some(RotationDirection::Negative));
    let pose = pose.unwrap();
    assert!(
        matches!(pose, crate::render::unit_atlas::PoseTilt::FlyNormal { pitch: 0.0, roll } if (roll + 30.0_f32.to_radians()).abs() < 1.0e-6)
    );

    let entity = sim.entity_mut_for_test(id).unwrap();
    entity.barrel_facing.as_mut().unwrap().snap(0xC000, 0);
    let (_, direction, pose) = production_pose(&sim);
    assert_eq!(direction, None);
    assert_eq!(
        pose, None,
        "an ended SecondaryFacing turn with stock PitchAngle=0 draws no normal bank pose"
    );
}

fn body_draw_against_seed(
    sim: &Simulation,
    assets: &AssetManager,
    rules: &RuleSet,
    id: u64,
) -> Result<Option<(String, bool)>, String> {
    let entity = sim.entities().get(id).expect("the object was just built");
    let base_type = sim.interner().resolve(entity.type_ref());
    let record = ObjectRecord::of_test_sim(sim, rules, id);
    let Some((model, body)) = unit_body_draw(
        &record,
        sim.interner(),
        Some(rules),
        EntityDrawBand::Ground,
        sim.session().binary_frame(),
        crate::render::draw_state::ObserverDrawContext::default(),
        None,
    ) else {
        return Ok(None);
    };
    if !unit_atlas_variants(base_type, Some(rules)).contains(&model.to_string()) {
        return Err(format!(
            "{base_type} draws {model}, which the atlas never seeds"
        ));
    }
    let seeded = seed_layers_for(assets, &model, Some(rules));
    let (asked, parts) = match body {
        BodyDraw::Turret { .. } => (VxlLayer::Body, true),
        BodyDraw::Composite => (
            if draws_turret_parts(&model, Some(rules), 0) {
                VxlLayer::Body
            } else {
                VxlLayer::Composite
            },
            false,
        ),
        BodyDraw::Pose(_) => return Err(format!("{base_type} takes a locomotor pose")),
    };
    if !seeded.iter().any(|&(layer, _)| layer == asked) {
        return Err(format!(
            "{base_type} draws {model} from its {asked:?} sprite, but the atlas seeds {seeded:?}"
        ));
    }
    Ok(Some((model.into_owned(), parts)))
}

fn latch_unloading_image(sim: &mut Simulation, id: u64, image: &str) {
    let image = sim.intern(image);
    sim.entity_mut_for_test(id)
        .expect("the object was just built")
        .seldom
        .display_type_override
        .set_for_test(Some(image));
}

#[test]
fn the_turret_split_follows_the_drawn_model_not_the_objects_turret() {

    let art = IniFile::from_str(
        "[MINER]\nVoxel=yes\n[EMPTY]\nVoxel=yes\n[PLAIN]\nVoxel=yes\n\
         [GUNNED]\nVoxel=yes\n[JET]\nVoxel=yes\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "\
[VehicleTypes]
0=MINER
1=EMPTY
2=PLAIN
3=GUNNED
[AircraftTypes]
0=JET
[MINER]
Harvester=yes
Turret=yes
UnloadingClass=EMPTY
[EMPTY]
Turret=no
[PLAIN]
Harvester=yes
UnloadingClass=GUNNED
[GUNNED]
Turret=yes
[JET]
Turret=yes
",
        ),
        &art,
    )
    .expect("the draw-type rules parse");
    rules.install_art_fixture(crate::rules::art_data::ArtRegistry::from_ini(&art));
    let directory = TestDirectory::new("unit-body-draw");
    for model in [
        "MINER",
        "MINERTUR",
        "EMPTY",
        "PLAIN",
        "GUNNED",
        "GUNNEDTUR",
        "JET",
    ] {
        let file = |ext: &str| directory.path().join(format!("{model}.{ext}"));
        std::fs::write(file("VXL"), crate::assets::vxl_file::minimal_test_vxl()).unwrap();
        std::fs::write(file("HVA"), crate::assets::hva_file::minimal_test_hva()).unwrap();
    }
    let assets = AssetManager::from_loose_root_for_test(directory.path());
    let mut sim = Simulation::new();
    let spawn = |sim: &mut Simulation, type_id: &str| {
        sim.spawn_object_limbo_at_height(type_id, "Americans", 10, 10, 0x40, 0, &rules)
            .unwrap_or_else(|| panic!("build {type_id}"))
    };
    let draw = |sim: &Simulation, id: u64| body_draw_against_seed(sim, &assets, &rules, id);

    let miner = spawn(&mut sim, "MINER");
    assert!(sim.entities().get(miner).unwrap().barrel_facing.is_some());
    assert_eq!(draw(&sim, miner), Ok(Some(("MINER".to_string(), true))));
    latch_unloading_image(&mut sim, miner, "EMPTY");
    assert_eq!(draw(&sim, miner), Ok(Some(("EMPTY".to_string(), false))));

    let jet = spawn(&mut sim, "JET");
    assert!(sim.entities().get(jet).unwrap().barrel_facing.is_some());
    assert_eq!(draw(&sim, jet), Ok(Some(("JET".to_string(), false))));

    let plain = spawn(&mut sim, "PLAIN");
    assert!(sim.entities().get(plain).unwrap().barrel_facing.is_none());
    assert_eq!(draw(&sim, plain), Ok(Some(("PLAIN".to_string(), false))));
    latch_unloading_image(&mut sim, plain, "GUNNED");
    assert_eq!(draw(&sim, plain), Ok(Some(("GUNNED".to_string(), true))));
    let entity = sim.entities().get(plain).unwrap();
    let frame = sim.session().binary_frame();
    let ground = EntityDrawBand::Ground;
    let record = ObjectRecord::of_test_sim(&sim, &rules, plain);
    let (_, body) = unit_body_draw(
        &record,
        sim.interner(),
        Some(&rules),
        ground,
        frame,
        crate::render::draw_state::ObserverDrawContext::default(),
        None,
    )
    .expect("the miner is not in a deploy transition");
    let hull = entity.body_facing_current(frame);
    assert!(matches!(body, BodyDraw::Turret { turret, .. } if turret == hull));
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_siege_chopper_draws_schd_only_after_deployment_completes() {
    let Some(battle) = retail_battle_rules() else {
        return;
    };
    let (_, assets) = retail_assets().expect("the battle rules came from RA2_DIR");
    let rules = &battle.rules;
    let chopper = rules.object("SCHP").expect("retail Siege Chopper");
    assert!(chopper.is_simple_deployer);
    assert_eq!(chopper.unloading_class.as_deref(), Some("SCHD"));
    assert!(chopper.has_turret);
    assert!(rules.object("SCHD").unwrap().has_turret);

    assert_eq!(
        detect_hva_frame_count(&assets, "SCHP", VxlLayer::Body, 0, Some(rules)),
        2
    );
    assert_eq!(
        detect_hva_frame_count(&assets, "SCHD", VxlLayer::Body, 0, Some(rules)),
        1
    );
    let mut sim = Simulation::new();
    let id = sim
        .spawn_object_limbo_at_height("SCHP", "Americans", 10, 10, 0, 0, rules)
        .expect("retail Siege Chopper builds");
    assert!(sim.entities().get(id).unwrap().is_voxel());
    sim.entity_mut_for_test(id)
        .unwrap()
        .body_frame_counter
        .set_for_test(1);
    let frame_counts = std::collections::BTreeMap::from([
        (("SCHP".into(), VxlLayer::Body, 0), 2),
        (("SCHD".into(), VxlLayer::Body, 0), 1),
    ]);
    for (deployed, begin, reverse, expected) in [
        (false, false, false, Some(("SCHP", true))),
        (false, true, false, None),
        (true, false, false, Some(("SCHD", true))),
        (true, false, true, None),
        (false, false, false, Some(("SCHP", true))),
    ] {
        sim.entity_mut_for_test(id)
            .unwrap()
            .set_unit_simple_deploy_for_test(deployed, begin, reverse);
        assert_eq!(
            body_draw_against_seed(&sim, &assets, rules, id),
            Ok(expected.map(|(model, parts)| (model.to_string(), parts))),
        );
        if let Some((model, _)) = expected {
            assert_eq!(
                unit_animation_frames(
                    &ObjectRecord::of_test_sim(&sim, rules, id),
                    model,
                    0,
                    &frame_counts
                )
                .0,
                if model == "SCHP" { 1 } else { 0 },
                "an odd SCHP counter must still draw the sole SCHD HVA frame"
            );
        }
    }
}

#[test]
fn deployed_model_overrides_disguise_no_spawn_alt_and_miner_display_hints() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=HELI\n1=GUNNED\n2=DECOY\n3=MINERHINT\n4=NOMODEL\n5=HINTED\n\
         [AircraftTypes]\n0=DRONE\n\
         [HELI]\nIsSimpleDeployer=yes\nUnloadingClass=GUNNED\n\
         NoSpawnAlt=yes\nSpawns=DRONE\nSpawnsNumber=1\n\
         [GUNNED]\nTurret=yes\n[DECOY]\n[MINERHINT]\n\
         [NOMODEL]\nIsSimpleDeployer=yes\n\
         [HINTED]\nIsSimpleDeployer=yes\nUnloadingClass=GUNNED\n[DRONE]\n",
    ))
    .expect("deployed model precedence rules");
    let mut sim = Simulation::new();
    let id = sim
        .spawn_object_limbo_at_height("HELI", "Americans", 10, 10, 0, 0, &rules)
        .expect("the simple deployer is built");
    let no_model = sim
        .spawn_object_limbo_at_height("NOMODEL", "Americans", 12, 10, 0, 0, &rules)
        .expect("the simple deployer without an unloading model is built");
    let hinted = sim
        .spawn_object_limbo_at_height("HINTED", "Americans", 14, 10, 0, 0, &rules)
        .expect("the simple deployer with a display hint is built");
    let disguise = sim.intern("DECOY");
    latch_unloading_image(&mut sim, id, "MINERHINT");
    {
        let entity = sim.entity_mut_for_test(id).unwrap();
        entity
            .spawn_manager_mut_for_test()
            .unwrap()
            .slots_mut_for_test()
            .clear();
        entity
            .seldom
            .disguise
            .get_or_insert_with(Default::default)
            .acquire(0, Some(disguise), None);
    }
    let model = |sim: &Simulation, id| {
        drawn_model_id(
            &ObjectRecord::of_test_sim(sim, &rules, id),
            sim.interner(),
            Some(&rules),
            0,
            crate::render::draw_state::ObserverDrawContext {
                disguise_cell_present: true,
                ..Default::default()
            },
        )
        .into_owned()
    };
    latch_unloading_image(&mut sim, hinted, "MINERHINT");
    assert_eq!(model(&sim, hinted), "MINERHINT");
    sim.entity_mut_for_test(hinted)
        .unwrap()
        .set_unit_simple_deploy_for_test(true, false, false);
    assert_eq!(model(&sim, hinted), "GUNNED");
    assert_eq!(model(&sim, id), "DECOY");
    sim.entity_mut_for_test(id)
        .unwrap()
        .set_unit_simple_deploy_for_test(true, false, false);
    assert_eq!(model(&sim, id), "GUNNED");
    sim.entity_mut_for_test(id)
        .unwrap()
        .seldom
        .disguise
        .as_mut()
        .unwrap()
        .clear_unit();
    assert_eq!(model(&sim, id), "GUNNED");
    sim.entity_mut_for_test(id)
        .unwrap()
        .set_unit_simple_deploy_for_test(false, false, false);
    assert_eq!(model(&sim, id), "HELIWO");

    let entity = sim.entity_mut_for_test(no_model).unwrap();
    entity
        .seldom
        .disguise
        .get_or_insert_with(Default::default)
        .acquire(0, Some(disguise), None);
    entity.set_unit_simple_deploy_for_test(true, false, false);
    assert_eq!(model(&sim, no_model), "DECOY");
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_voxel_bodies_draw_the_sprites_their_model_is_seeded_with() {
    let Some(battle) = retail_battle_rules() else {
        return;
    };
    let (_, assets) = retail_assets().expect("the battle rules came from RA2_DIR");
    let rules = &battle.rules;
    let mut sim = Simulation::new();
    let mut failures = Vec::new();
    let mut voxel_vehicles = 0;
    let mut aircraft = Vec::new();
    let mut unloading = Vec::new();
    let mut unbound = Vec::new();
    for type_id in rules.vehicle_ids.iter().chain(&rules.aircraft_ids) {
        let object = rules.object(type_id).expect("a listed type");
        let Some(id) = sim.spawn_object_limbo_at_height(type_id, "Americans", 10, 10, 0, 0, rules)
        else {
            continue;
        };
        let entity = sim.entities().get(id).expect("the object was just built");
        if !entity.is_voxel() {
            continue;
        }
        let is_aircraft = entity.category() == EntityCategory::Aircraft;

        if seed_layers_for(&assets, type_id, Some(rules)).is_empty() {
            unbound.push(type_id.clone());
            continue;
        }
        match body_draw_against_seed(&sim, &assets, rules, id) {
            Ok(Some((model, parts))) => {
                assert_eq!(&model, type_id);
                if is_aircraft {
                    aircraft.push((type_id.clone(), parts));
                } else {
                    voxel_vehicles += 1;
                }
            }
            Ok(None) => failures.push(format!("{type_id} unexpectedly hides its body")),
            Err(failure) => failures.push(failure),
        }
        let Some(image) = object
            .unloading_class
            .as_deref()
            .filter(|image| object.harvester && rules.object(image).is_some())
        else {
            continue;
        };
        latch_unloading_image(&mut sim, id, image);
        match body_draw_against_seed(&sim, &assets, rules, id) {
            Ok(Some((model, parts))) => unloading.push((type_id.clone(), model, parts)),
            Ok(None) => failures.push(format!("unloading: {type_id} unexpectedly hides its body")),
            Err(failure) => failures.push(format!("unloading: {failure}")),
        }
    }
    assert_eq!(failures, Vec::<String>::new());

    assert_eq!(
        unbound,
        ["DeathDummy", "YDUM", "VISC_LRG", "VISC_SML", "APACHE"]
    );
    assert!(
        voxel_vehicles > 40,
        "{voxel_vehicles} retail voxel vehicles"
    );

    assert_eq!(aircraft.len(), 11, "{aircraft:?}");
    assert!(aircraft.iter().all(|(_, parts)| !parts), "{aircraft:?}");

    unloading.sort();
    assert_eq!(
        unloading,
        [
            ("CMIN".to_string(), "CMON".to_string(), false),
            ("HARV".to_string(), "HORV".to_string(), false),
        ]
    );

    let turret_models: Vec<&str> = rules
        .building_ids
        .iter()
        .filter_map(|type_id| rules.object(type_id))
        .filter(|object| object.turret_anim_is_voxel)
        .filter_map(|object| object.turret_anim.as_deref())
        .collect();
    assert_eq!(turret_models.len(), 8, "{turret_models:?}");
    assert!(turret_models.contains(&"YAGGUN"), "{turret_models:?}");
    let aircraft_models = rules.aircraft_ids.iter().map(String::as_str);
    for model in aircraft_models.chain(turret_models) {
        let image = voxel_image_id(model, Some(rules));
        for part in ["TUR", "BARL"] {
            let file = format!("{image}{part}.VXL");
            assert!(assets.get_ref(&file).is_none(), "{file}");
        }
    }

    for model in ["HORV", "CMON"] {
        let frames = detect_hva_frame_count(&assets, model, VxlLayer::Composite, 0, Some(rules));
        assert_eq!(frames, 1, "{model}");
    }

    for type_id in &rules.vehicle_ids {
        let object = rules.object(type_id).expect("a listed type");
        assert!(
            object.turret_count <= 0 || object.has_turret,
            "{type_id} has TurretCount= without Turret="
        );
    }
}

#[test]
fn indexed_turret_animation_uses_its_selected_hva_count() {
    let mut entity =
        crate::sim::game_entity::GameEntity::test_default(1, "FV", "Americans", 10, 10);
    entity.turret_anim_frame.set_for_test(1);
    let frames = std::collections::BTreeMap::from([
        (("FV".into(), VxlLayer::Body, 0), 1),
        (("FV".into(), VxlLayer::Turret, 0), 1),
        (("FV".into(), VxlLayer::Turret, 1), 2),
    ]);
    assert_eq!(
        unit_animation_frames(&ObjectRecord::of_test(&entity), "FV", 0, &frames),
        (0, 0)
    );
    assert_eq!(
        unit_animation_frames(&ObjectRecord::of_test(&entity), "FV", 1, &frames),
        (0, 1)
    );
}

#[cfg(feature = "phobos")]
#[test]
fn disguise_viewer_sees_through_per_disguise_blinking_visibility() {
    use crate::rules::ini_parser::IniFile;
    let rules_for = |flags: &str| {
        crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\n{flags}\
         [VehicleTypes]\n0=E1\n[E1]\nStrength=100\n"
        )))
        .expect("disguise visibility rules")
    };
    let visible = |rules: &crate::rules::ruleset::RuleSet, owner: &str| {
        let mut sim = crate::sim::arena_fixture::rival_arena(rules, 7);
        let americans = sim.intern("Americans");
        let id = sim.spawn_object("E1", owner, 5, 5, 0, rules).unwrap();
        let entity = sim.entities().get(id).unwrap();
        super::super::helpers::observer_draw_context(
            sim.client_world(),
            entity,
            Some("Americans"),
            Some(americans),
            Some(rules),
        )
        .disguise_owner_visible
    };

    let default = rules_for("");
    assert!(
        visible(&default, "Americans"),
        "Owner sees its own disguise"
    );
    assert!(!visible(&default, "Russians"), "an enemy does not");

    let enemies = rules_for("DisguiseBlinkingVisibility=enemies\n");
    assert!(
        !visible(&enemies, "Americans"),
        "a human owner's campaign arm ignores Enemies"
    );
    assert!(visible(&enemies, "Russians"), "an AI enemy is visible");

    let all = rules_for("DisguiseBlinkingVisibility=all\n");
    assert!(visible(&all, "Americans"));
    assert!(visible(&all, "Russians"));

    let none = rules_for("DisguiseBlinkingVisibility=none\n");
    assert!(!visible(&none, "Americans"));
    assert!(!visible(&none, "Russians"));
}

#[test]
fn a_tanks_body_draw_looks_no_type_up_by_name() {
    let Some(retail) = retail_battle_rules() else {
        return;
    };
    let mut sim = Simulation::new();
    sim.resolve_type_handles(&retail.rules);
    let tank = sim
        .spawn_object("MTNK", "Americans", 10, 10, 0, &retail.rules)
        .expect("construct stock Grizzly");
    let entity = ObjectRecord::of_test_sim(&sim, &retail.rules, tank);
    let before = RuleSet::type_name_lookups();
    let (model, _) = unit_body_draw(
        &entity,
        sim.interner(),
        Some(&retail.rules),
        EntityDrawBand::Ground,
        sim.session().binary_frame(),
        crate::render::draw_state::ObserverDrawContext::default(),
        None,
    )
    .expect("a Grizzly draws a voxel body");
    assert_eq!(model, "MTNK");
    assert_eq!(RuleSet::type_name_lookups() - before, 0);
}

#[test]
fn retail_no_spawn_alt_draw_borrows_the_rules_wo_name() {
    let Some(retail) = retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut checked = 0;
    for id in &rules.vehicle_ids {
        let object = rules.object(id).expect("listed vehicle");
        if !object.no_spawn_alt() {
            continue;
        }
        let drawn = no_spawn_alt_type_id(id, Some(object), Some(0)).expect("empty rack");
        assert!(matches!(drawn, Cow::Borrowed(_)), "{id} borrows its name");
        assert_eq!(drawn, format!("{id}WO"), "{id}");
        checked += 1;
    }
    assert!(checked > 0, "retail rules carry NoSpawnAlt vehicles");
}

#[test]
fn only_ares_hides_the_gather_overlay_under_emp() {
    use crate::app::presentation::frame::PresentationFrame;
    use crate::sim::runtime::{SimResources, SimRuntime};

    for ares in [false, true] {
        let _way = crate::rules::ares_switch::read_ares_way(ares);
        let ini = format!(
            "{}[VehicleTypes]\n0=HARV\n[HARV]\nStrength=100\nHarvester=yes\nSpeed=4\n",
            if ares {
                "[General]\nTogglePowerAllowed=yes\n"
            } else {
                ""
            }
        );
        let rules = RuleSet::from_ini(&IniFile::from_str(&ini)).unwrap();
        assert_eq!(rules.ares(), ares);
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 31);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let id = sim
            .spawn_object("HARV", "Americans", 10, 20, 0, &rules)
            .unwrap();
        sim.update_miner_for_test(id, |miner| miner.set_harvesting_for_test(true))
            .expect("a Harvester= unit has a miner");
        let mut runtime = SimRuntime {
            simulation: sim,
            resources: SimResources::new(rules).into(),
        };
        let drawn = |runtime: &SimRuntime| {
            let frame = PresentationFrame::capture(runtime, &Default::default(), false);
            harvest_overlay(
                Some(&runtime.resources.rules),
                &runtime.simulation,
                frame.object(id).unwrap(),
            )
            .is_some()
        };
        assert!(drawn(&runtime), "a harvesting miner shows the overlay");
        runtime
            .simulation
            .entity_mut_for_test(id)
            .unwrap()
            .set_emp_remaining_for_test(30);
        assert_eq!(drawn(&runtime), !ares, "ares {ares}");
    }
}
