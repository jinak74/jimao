use super::*;
use crate::render::vxl_raster::VxlSprite;
use crate::rules::ini_parser::IniFile;
use crate::rules::voxel_frame_catalog::draws_turret_parts;

#[test]
fn a_hover_transport_needs_a_native_shadow_without_a_locomotor_warhead() {
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[VehicleTypes]\n0=LCRF\n[LCRF]\nLocomotor={}\n",
        crate::rules::locomotor_type::LocomotorKind::Hover.clsid()
    )))
    .unwrap();
    assert!(ShadowModel::for_type(&rules, "LCRF").is_some_and(|shadow| shadow.jumpjet));
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_lifted_vehicles_keep_native_shadow_stencils_on_their_cell_slope() {
    use crate::render::foot_depth::DepthCell;
    use crate::render::unit_shadow::{UnitShadowContext, pose};
    use crate::rules::retail_ini_fixture::{retail_assets, retail_battle_rules};
    let Some(battle) = retail_battle_rules() else {
        return;
    };
    let (_, assets) = retail_assets().expect("retail assets for the loaded rules");
    let [x, y] = [10 * 256 + 128; 2];
    for (type_id, ramp) in [("ROBO", 0), ("HTNK", 1)] {
        let demand = UnitAtlasDemand {
            ground: BTreeSet::from([type_id.to_string()]),
            ..Default::default()
        };
        let (keys, _) = needed_unit_keys(&demand, &assets, Some(&battle.rules));
        let model = UnitModel::load(&assets, type_id, Some(&battle.rules)).unwrap();
        let floor = crate::util::lepton::ground_height_leptons(0, ramp, x, y).unwrap();
        for height in [0, 500] {
            let key = pose(
                UnitShadowContext {
                    xyz: [x, y, floor + height],
                    on_bridge: false,
                    marked: true,
                    primary_facing: 0x4000,
                },
                |coord| DepthCell {
                    coord,
                    ramp,
                    ..Default::default()
                },
            )
            .unwrap()
            .key(type_id);
            assert!(keys.contains(&key), "{key:?} resident");
            let (_, bounds) = model.render(&key, None, None, &mut None).unwrap();
            assert!(bounds.is_some(), "{key:?} native stencil");
        }
    }
}

fn gsi_13_07_variant_rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "\
[VehicleTypes]
0=V3
1=HORV
2=VLAD

[V3]
NoSpawnAlt=yes
UnloadingClass=HORV
Turret=no

[HORV]
Turret=yes

[VLAD]
NoSpawnAlt=yes
Turret=no
",
    ))
    .expect("NoSpawnAlt atlas rules should parse")
}

#[test]
fn gsi_13_07_atlas_variants_share_base_unloading_and_no_spawn_alt_derivation() {
    let rules = gsi_13_07_variant_rules();
    assert_eq!(
        unit_atlas_variants("V3", Some(&rules)),
        ["V3", "HORV", "V3WO"]
    );

    for (model, parts) in [("V3", false), ("HORV", true), ("V3WO", false)] {
        assert_eq!(draws_turret_parts(model, Some(&rules), 0), parts, "{model}");
    }
    assert_eq!(
        unit_atlas_variants("VLAD", Some(&rules)),
        ["VLAD", "VLADWO"],
        "the suffix is derived from the actual type id, not VLAD's stale DREDWO INI comment"
    );
}

#[test]
fn only_a_vehicle_models_turret_is_a_separate_part() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "\
[VehicleTypes]
0=TANK
1=TRUCK
[AircraftTypes]
0=JET
[TANK]
Turret=yes
[TRUCK]
[JET]
Turret=yes
",
    ))
    .expect("the gun-part rules parse");
    for (model, parts) in [
        ("TANK", true),
        ("TRUCK", false),
        ("JET", false),
        ("NOTATYPE", false),
    ] {
        assert_eq!(draws_turret_parts(model, Some(&rules), 0), parts, "{model}");
    }
    assert!(!draws_turret_parts("TANK", None, 0));
}

#[test]
fn gsi_13_07_no_spawn_alt_composite_seeds_32_facings_by_17_slopes() {
    let mut needed = HashSet::new();
    insert_unit_layer_keys(&mut needed, "DREDWO", VxlLayer::Composite, 0, 1, true, &[0]);

    assert_eq!(needed.len(), 32 * 17);
    assert!(needed.iter().all(|key| {
        key.type_id == "DREDWO"
            && key.layer == VxlLayer::Composite
            && key.frame == 0
            && key.facing % 8 == 0
            && key.slope_type <= 16
    }));
    for facing in (0..=248).step_by(8) {
        for slope_type in 0..=16 {
            assert!(needed.contains(&UnitSpriteKey {
                type_id: "DREDWO".into(),
                turret_index: 0,
                facing,
                layer: VxlLayer::Composite,
                frame: 0,
                slope_type,
                barrel_pitch: 0,
            }));
        }
    }
}

#[test]
fn test_composite_layers_depth_correct() {

    let body = VxlSprite {
        palette_indices: vec![10, 10, 10, 10],
        depth: vec![1.0, 1.0, 1.0, 1.0],
        width: 2,
        height: 2,
        offset_x: 0.0,
        offset_y: 0.0,
        hd: None,
    };

    let turret = VxlSprite {
        palette_indices: vec![200],
        depth: vec![2.0],
        width: 1,
        height: 1,
        offset_x: 1.0,
        offset_y: 1.0,
        hd: None,
    };
    let out = composite_vxl_layers(&[body.clone(), turret]);
    assert_eq!(out.width, 2);
    assert_eq!(out.height, 2);
    let idx = (out.width + 1) as usize;
    assert_eq!(out.palette_indices[idx], 200);

    let turret_behind = VxlSprite {
        palette_indices: vec![150],
        depth: vec![0.5],
        width: 1,
        height: 1,
        offset_x: 1.0,
        offset_y: 1.0,
        hd: None,
    };
    let out2 = composite_vxl_layers(&[body, turret_behind]);
    let idx2 = (out2.width + 1) as usize;

    assert_eq!(out2.palette_indices[idx2], 10);
}

#[test]
fn test_pad_layer_to_union_bounds() {

    let body = VxlSprite {
        palette_indices: vec![10, 10, 10, 10],
        depth: vec![1.0; 4],
        width: 2,
        height: 2,
        offset_x: 0.0,
        offset_y: 0.0,
        hd: None,
    };

    let turret = VxlSprite {
        palette_indices: vec![200],
        depth: vec![2.0],
        width: 1,
        height: 1,
        offset_x: 5.0,
        offset_y: 3.0,
        hd: None,
    };

    let all_layers: Vec<&VxlSprite> = vec![&body, &turret];

    let padded_body = pad_layer_to_union_bounds(&body, &all_layers);

    let padded_turret = pad_layer_to_union_bounds(&turret, &all_layers);

    assert_eq!(padded_body.width, padded_turret.width);
    assert_eq!(padded_body.height, padded_turret.height);
    assert!((padded_body.offset_x - padded_turret.offset_x).abs() < 0.01);
    assert!((padded_body.offset_y - padded_turret.offset_y).abs() < 0.01);

    assert_eq!(padded_body.width, 6);
    assert_eq!(padded_body.height, 4);
    assert!((padded_body.offset_x - 0.0).abs() < 0.01);
    assert!((padded_body.offset_y - 0.0).abs() < 0.01);

    assert_eq!(padded_body.palette_indices[0], 10);

    let turret_pix: usize = (3 * padded_turret.width + 5) as usize;
    assert_eq!(padded_turret.palette_indices[turret_pix], 200);
}

#[test]
#[ignore = "slow; CI runs it"]
fn admitted_models_draw_each_picture_on_its_first_lookup() {
    use crate::rules::retail_ini_fixture::{retail_assets, retail_battle_rules};
    let Some(battle) = retail_battle_rules() else {
        return;
    };
    let (_, assets) = retail_assets().expect("retail assets for the loaded rules");
    let rules = Some(&battle.rules);
    let mut entity =
        crate::sim::game_entity::GameEntity::test_default(1, "HTNK", "Americans", 5, 5);
    entity.set_category_for_test(crate::map::entities::EntityCategory::Unit);
    entity.set_is_voxel_for_test(true);
    let mut world = crate::sim::entity_store::EntityStore::new();
    world.insert(entity);
    let interner = crate::sim::intern::test_interner();

    let mut atlas = None;
    admit_world_models(&mut atlas, &world, &assets, rules, Some(&interner), 8192);
    let atlas = atlas.expect("a voxel world makes the atlas");
    assert!(atlas_covers_world(
        Some(&atlas),
        &world,
        rules,
        Some(&interner)
    ));
    let drawn = |atlas: &UnitAtlas| {
        let statistics = atlas.statistics().unwrap();
        (
            statistics.resident_sprite_count,
            statistics.last_build_rasterized_sprite_count,
        )
    };
    assert_eq!(drawn(&atlas), (0, 0), "admission draws no picture");

    let key = UnitSpriteKey {
        type_id: "HTNK".into(),
        turret_index: 0,
        facing: 64,
        layer: VxlLayer::Turret,
        frame: 0,
        slope_type: 3,
        barrel_pitch: 0,
    };
    let entry = atlas.get(&key).expect("a Rhino turret on a ramp");
    assert_eq!(atlas.get(&key), Some(entry), "a hit draws nothing again");
    assert_eq!(drawn(&atlas), (1, 1));
    let model = UnitModel::load(&assets, "HTNK", rules).unwrap();
    let vpl = VplFile::from_bytes(assets.get_ref("VOXELS.VPL").unwrap()).unwrap();
    let (sprite, bounds) = model.render(&key, Some(&vpl), None, &mut None).unwrap();
    assert_eq!(entry.native_draw_bounds, bounds);
    assert_eq!(
        atlas
            .resident
            .borrow()
            .rendered_by_key(&key)
            .unwrap()
            .pixels,
        sprite.palette_indices
    );

    let between_facings = UnitSpriteKey {
        facing: 4,
        ..key.clone()
    };
    assert_eq!(atlas.get(&between_facings), None);
    assert_eq!(drawn(&atlas), (1, 1));
}

#[test]
fn unit_barrel_pitches_walk_the_unlimbo_turn() {

    assert_eq!(unit_barrel_pitches(8), [0, -1]);
    assert_eq!(unit_barrel_pitches(32), [0, -1, -2, -3, -4]);
    assert_eq!(unit_barrel_pitches(0), [0]);

    assert_eq!(unit_barrel_pitches(256), [0]);
    assert_eq!(unit_barrel_pitches(255), [0]);
    assert_eq!(unit_barrel_pitches(-8), [0, 1]);

    let half = unit_barrel_pitches(128);
    assert_eq!(half.len(), 17);
    assert_eq!((half[8], half[9], half[16]), (-8, 23, 16));
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn retail_vehicles_load_their_native_voxel_models() {
    use crate::rules::object_type::ObjectCategory;
    use crate::rules::retail_ini_fixture::{retail_assets, retail_battle_rules};
    let Some(battle) = retail_battle_rules() else {
        return;
    };
    let (_, assets) = retail_assets().expect("the battle rules came from RA2_DIR");
    let rules = &battle.rules;
    assert_eq!(
        rules.art().resolve_effective_image_id("BFRT", "BFRT"),
        "SREF"
    );
    assert!(assets.get_ref("BFRT.VXL").is_some());

    for (type_id, image, files, turret, barrel) in [
        (
            "MGTK",
            "RTNK",
            &["RTNKTUR.VXL", "RTNKBARL.VXL"][..],
            false,
            false,
        ),
        ("JEEP", "JEEP", &["JEEPTUR.VXL"][..], false, false),
        ("BFRT", "BFRT", &["SREFTUR.VXL"][..], false, false),
        (
            "HTNK",
            "HTNK",
            &["HTNKTUR.VXL", "HTNKBARL.VXL"][..],
            true,
            true,
        ),
        ("HARV", "HARV", &["HARVTUR.VXL"][..], true, false),
    ] {
        let object = rules.object(type_id).expect(type_id);
        assert_eq!(object.category, ObjectCategory::Vehicle, "{type_id}");
        assert_eq!(object.has_turret, turret, "{type_id}");
        assert_eq!(voxel_image_id(type_id, Some(rules)), image, "{type_id}");
        for file in files {
            assert!(assets.get_ref(file).is_some(), "{file}");
        }
        let model = UnitModel::load(&assets, type_id, Some(rules)).expect(type_id);
        assert_eq!(model.gun_parts(0).0.is_some(), turret, "{type_id}");
        assert_eq!(model.gun_parts(0).1.is_some(), barrel, "{type_id}");
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_building_voxel_turrets_load_their_native_barrels() {
    use crate::rules::retail_ini_fixture::{retail_assets, retail_battle_rules};
    let Some(battle) = retail_battle_rules() else {
        return;
    };
    let (_, assets) = retail_assets().expect("the battle rules came from RA2_DIR");
    for (building, turret, barrel) in [
        ("GTGCAN", Some("GTGCANTUR"), Some("GTGCANBARL")),
        ("NAFLAK", Some("FLAKTUR"), None),
        ("YAREFN", Some("SMINTUR"), None),
        ("NASAM", None, Some("SAM")),
        ("NALASR", None, Some("LASER")),
        ("YAGGUN", None, Some("YAGGUN")),
        ("CAOUTP", None, Some("OUTP")),
        ("CAEAST02", None, Some("CAHEAD")),
    ] {
        let object = battle.rules.object(building).expect(building);
        assert!(object.turret_anim_is_voxel, "{building}");
        for image in turret.into_iter().chain(barrel) {
            for extension in ["VXL", "HVA"] {
                let file = format!("{image}.{extension}");
                assert!(assets.get_ref(&file).is_some(), "{file}");
            }
        }
        let model = UnitModel::load(&assets, building, Some(&battle.rules))
            .unwrap_or_else(|| panic!("{building} should load its TurretAnim model"));
        assert!(model.body.is_none(), "{building} has an SHP hull");
        assert_eq!(
            model.gun_parts(0).0.is_some(),
            turret.is_some(),
            "{building}"
        );
        assert_eq!(
            model.gun_parts(0).1.is_some(),
            barrel.is_some(),
            "{building}"
        );
        let layers = seed_layers_for(&assets, building, Some(&battle.rules));
        assert_eq!(layers.contains(&(VxlLayer::Turret, 0)), turret.is_some());
        assert_eq!(layers.contains(&(VxlLayer::Barrel, 0)), barrel.is_some());
        assert_eq!(
            layers.len(),
            usize::from(turret.is_some()) + usize::from(barrel.is_some())
        );
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_building_gun_atlas_covers_frames_and_elevation_without_voxel_hulls() {
    use crate::rules::retail_ini_fixture::{retail_assets, retail_battle_rules};
    let Some(battle) = retail_battle_rules() else {
        return;
    };
    let (_, assets) = retail_assets().expect("the battle rules came from RA2_DIR");
    let buildings: BTreeSet<String> = battle
        .rules
        .building_ids
        .iter()
        .filter(|id| building_voxel_names(id, Some(&battle.rules)).is_some())
        .cloned()
        .collect();
    assert_eq!(buildings.len(), 8);
    let demand = UnitAtlasDemand {
        turrets: buildings,
        ..Default::default()
    };
    let (keys, frames) = needed_unit_keys(&demand, &assets, Some(&battle.rules));
    assert!(keys.iter().all(|key| key.slope_type == 0
        && key.turret_index == 0
        && matches!(key.layer, VxlLayer::Turret | VxlLayer::Barrel)));
    let cannon_barrels: Vec<_> = keys
        .iter()
        .filter(|key| key.type_id == "GTGCAN" && key.layer == VxlLayer::Barrel)
        .collect();
    assert_eq!(cannon_barrels.len(), 64);
    assert!(cannon_barrels.iter().all(|key| key.frame == 0));
    assert_eq!(
        cannon_barrels
            .iter()
            .map(|key| key.barrel_pitch)
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([-1, 0])
    );
    let gattling_frames = frames[&("YAGGUN".into(), VxlLayer::Barrel, 0)];
    assert!(
        gattling_frames > 1,
        "retail Gattling Cannon has animated C0"
    );
    assert_eq!(
        keys.iter()
            .filter(|key| key.type_id == "YAGGUN")
            .map(|key| key.frame)
            .collect::<BTreeSet<_>>(),
        (0..gattling_frames).collect()
    );

    let model = UnitModel::load(&assets, "GTGCAN", Some(&battle.rules)).unwrap();
    let vpl = VplFile::from_bytes(assets.get_ref("VOXELS.VPL").unwrap()).unwrap();
    let mut pose = None;
    let key = UnitSpriteKey {
        type_id: "GTGCAN".into(),
        turret_index: 0,
        facing: 64,
        layer: VxlLayer::Barrel,
        frame: 0,
        slope_type: 0,
        barrel_pitch: 0,
    };
    let (level, _) = model.render(&key, Some(&vpl), None, &mut pose).unwrap();
    let (raised, _) = model
        .render(
            &UnitSpriteKey {
                barrel_pitch: -1,
                ..key
            },
            Some(&vpl),
            None,
            &mut pose,
        )
        .unwrap();
    assert_ne!(
        (level.width, level.height, level.palette_indices),
        (raised.width, raised.height, raised.palette_indices),
        "the barrel really pitches"
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_ifv_atlas_covers_all_turrets_without_replicating_its_hull() {
    use crate::rules::retail_ini_fixture::{retail_assets, retail_battle_rules};
    let Some(battle) = retail_battle_rules() else {
        return;
    };
    let (_, assets) = retail_assets().expect("the battle rules came from RA2_DIR");
    let object = battle.rules.object("FV").expect("retail IFV");
    assert_eq!(object.turret_count, 4);
    assert!(!object.is_gattling);
    let demand = UnitAtlasDemand {
        ground: BTreeSet::from(["FV".to_string()]),
        ..UnitAtlasDemand::default()
    };
    let (keys, _) = needed_unit_keys(&demand, &assets, Some(&battle.rules));
    let count = |layer| keys.iter().filter(|key| key.layer == layer).count();
    assert_eq!(count(VxlLayer::Body), 32 * 17);

    assert_eq!(count(VxlLayer::Shadow), 2 * 32 * 17);
    assert_eq!(count(VxlLayer::Turret), 4 * 32 * 17);
    assert_eq!(
        keys.iter()
            .filter(|key| key.layer == VxlLayer::Turret)
            .map(|key| key.turret_index)
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([0, 1, 2, 3])
    );
    assert!(
        keys.iter()
            .filter(|key| matches!(key.layer, VxlLayer::Body | VxlLayer::Shadow))
            .all(|key| key.turret_index == 0)
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn stock_count_shrink_keeps_the_loaded_native_turret() {
    use crate::rules::retail_ini_fixture::{retail_assets, retail_battle_rules_for_map_with_patch};
    use crate::rules::voxel_frame_catalog::voxel_turret_index;

    let Some(battle) = retail_battle_rules_for_map_with_patch(
        "Hills.mmx",
        &IniFile::from_str("[FV]\nTurretCount=1\nRepairTurretWeapon=0\nRepairTurretIndex=3\n"),
    ) else {
        return;
    };
    let (_, assets) = retail_assets().unwrap();
    let rules = &battle.rules;
    let object = rules.object("FV").unwrap();
    assert!(!rules.ares());
    assert_eq!(object.turret_count, 1);
    let physical =
        crate::rules::voxel_asset_catalog::load_voxel_model(&assets, "FV", Some(rules)).unwrap();
    assert_eq!(
        physical.indexed_count(),
        4,
        "retail FV loads four native slots first"
    );
    let current = object.gunner_turrets.turret_for_weapon(0);
    assert_eq!(voxel_turret_index("FV", Some(rules), current), 3);
    let model = UnitModel::load(&assets, "FV", Some(rules)).unwrap();
    assert_eq!(model.guns.len(), 4);
    let demand = UnitAtlasDemand {
        ground: BTreeSet::from(["FV".to_owned()]),
        ..Default::default()
    };
    let (keys, _) = needed_unit_keys(&demand, &assets, Some(rules));
    let key = UnitSpriteKey {
        type_id: "FV".into(),
        turret_index: current,
        facing: 64,
        layer: VxlLayer::Turret,
        frame: 0,
        slope_type: 0,
        barrel_pitch: 0,
    };
    assert!(keys.contains(&key));
    assert!(model.render(&key, None, None, &mut None).is_some());
}

#[test]
fn indexed_model_loader_requires_turret_pairs_but_allows_absent_barrels() {
    use crate::map::source::test_support::TestDirectory;
    use crate::rules::retail_ini_fixture::retail_assets;
    let Some((_, assets)) = retail_assets() else {
        return;
    };
    for (name, turret, gattling, missing, bad_barrel, expected_guns) in [
        ("valid", true, false, None, false, Some(2)),

        ("no-turret-flag", false, false, None, true, Some(0)),
        (
            "missing-turret",
            true,
            false,
            Some("FVTUR1.VXL"),
            false,
            None,
        ),
        ("missing-hva", true, false, Some("FVTUR1.HVA"), false, None),
        ("bad-barrel", true, false, None, true, None),
        ("gattling", true, true, Some("FVTUR1.VXL"), false, Some(1)),
    ] {
        let directory = TestDirectory::new(&format!("indexed-voxel-{name}"));
        for file in [
            "FV.VXL",
            "FV.HVA",
            "FVTUR.VXL",
            "FVTUR.HVA",
            "FVTUR1.VXL",
            "FVTUR1.HVA",
        ] {
            if Some(file) != missing {
                std::fs::write(directory.path().join(file), assets.get_ref(file).unwrap()).unwrap();
            }
        }
        if bad_barrel {

            std::fs::write(
                directory.path().join("FVBARL1.VXL"),
                assets.get_ref("FVTUR1.VXL").unwrap(),
            )
            .unwrap();
        }
        let fixture = AssetManager::from_loose_root_for_test(directory.path());
        let art = IniFile::from_str("[FV]\nVoxel=yes\n");
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&IniFile::from_str(&format!(
            "[VehicleTypes]\n0=FV\n[FV]\nTurretCount=2\nTurret={turret}\nIsGattling={gattling}\n"
        )), &art)
        .unwrap();
        rules.install_art_fixture(crate::rules::art_data::ArtRegistry::from_ini(&art));
        assert_eq!(
            UnitModel::load(&fixture, "FV", Some(&rules)).map(|model| model.guns.len()),
            expected_guns,
            "{name}"
        );
    }
}

#[test]
fn kirov_direct_matrix_requires_hva_and_wraps_its_native_frame() {
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let model = UnitModel::load(&assets, "ZBOMB", None).expect("retail bomb model");
    let vpl = crate::assets::vpl_file::VplFile::from_bytes(assets.get_ref("VOXELS.VPL").unwrap())
        .unwrap();
    let matrix = crate::render::vxl_raster::projectile_voxel_matrix(
        crate::sim::projectile::ProjectileVelocity::new(0, 0, -1),
    )
    .unwrap();
    let lighting = crate::render::vxl_raster::VxlLighting::Diffuse;
    let (first, bounds) = model
        .render_matrix(matrix, 0, true, lighting, Some(&vpl), false, None)
        .unwrap();
    assert!(bounds.is_some());
    let frames = model.body.as_ref().unwrap().hva().unwrap().frame_count;
    let (wrapped, wrapped_bounds) = model
        .render_matrix(matrix, frames, true, lighting, Some(&vpl), false, None)
        .unwrap();
    assert_eq!(first.palette_indices, wrapped.palette_indices);
    assert_eq!(bounds, wrapped_bounds);

    let directory = crate::map::source::test_support::TestDirectory::new("matrix-no-hva");
    std::fs::write(
        directory.path().join("ZBOMB.VXL"),
        assets.get_ref("ZBOMB.VXL").unwrap(),
    )
    .unwrap();
    let no_hva = AssetManager::from_loose_root_for_test(directory.path());
    let model = UnitModel::load(&no_hva, "ZBOMB", None).unwrap();
    assert!(
        model
            .render_matrix(matrix, 0, true, lighting, Some(&vpl), false, None)
            .is_none(),
        "Bullet LoadVoxelAssets requires both main files"
    );
    assert!(
        model
            .render_matrix(matrix, 0, false, lighting, Some(&vpl), false, None)
            .is_some(),
        "the explicit debris no-HVA caller still uses the same raster owner"
    );
}

#[test]
fn a_world_of_declared_models_makes_the_atlas() {
    let directory = crate::map::source::test_support::TestDirectory::new("declared-atlas");
    let glb = crate::assets::model_file::test_glb::box_model(2.0, 1.0, 4.0, &[]);
    std::fs::write(directory.path().join("tank.glb"), &glb).unwrap();
    let assets = AssetManager::from_loose_root_for_test(directory.path());
    let art = IniFile::from_str("[BODY]\nVoxel=yes\nModel=tank.glb\nModelSize=120\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str("[VehicleTypes]\n0=TEST\n[TEST]\nImage=BODY\nStrength=300\n"),
        &art,
    )
    .unwrap();
    rules.install_art_fixture(crate::rules::art_data::ArtRegistry::from_ini(&art));
    rules.bind_effect_assets(&assets, "TEM", "TEMPERATE");
    assert!(rules.draws_declared_model("TEST"));
    let mut entity =
        crate::sim::game_entity::GameEntity::test_default(1, "TEST", "Americans", 5, 5);
    entity.set_is_voxel_for_test(true);
    let mut world = crate::sim::entity_store::EntityStore::new();
    world.insert(entity);
    let interner = crate::sim::intern::test_interner();
    let rules = Some(&rules);

    assert!(!atlas_covers_world(None, &world, rules, Some(&interner)));
    let mut atlas = None;
    admit_world_models(&mut atlas, &world, &assets, rules, Some(&interner), 8192);
    let atlas = atlas.expect("a world of declared models makes the atlas");
    assert!(atlas.models.is_empty(), "no VXL is read");
    assert!(atlas_covers_world(
        Some(&atlas),
        &world,
        rules,
        Some(&interner)
    ));
}

#[test]
fn a_placed_sprite_waits_for_its_upload_without_a_copy() {
    let atlas = UnitAtlas::from_test_sprites(vec![CachedUnitSprite {
        key: UnitSpriteKey {
            type_id: "staged".into(),
            turret_index: 0,
            facing: 0,
            layer: VxlLayer::Body,
            frame: 0,
            slope_type: 0,
            barrel_pitch: 0,
        },
        pixels: vec![1, 2, 3, 4],
        width: 2,
        height: 2,
        offset_x: 0.,
        offset_y: 0.,
        native_draw_bounds: None,
        shadow_center: None,
        pool_bytes: 0,
        hd: None,
    }]);
    let resident = atlas.resident.borrow();
    let [pending] = resident.uploads.as_slice() else {
        panic!("one sprite placed, one upload staged");
    };
    let staged = pending.texels.bytes(&resident.rendered_cache);
    assert_eq!(staged, [1, 2, 3, 4]);
    assert!(std::ptr::eq(
        staged,
        resident.rendered_cache[0].pixels.as_slice()
    ));
}

#[test]
fn phobos_art_image_swap_names_vehicle_voxel_from_art() {
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[General]\nArtImageSwap=true\n\
             [VehicleTypes]\n0=SAPCX\n\
             [SAPCX]\nName=Subterranean APC\nStrength=500\nSpeed=6\nTurret=no\n",
        ),
        &IniFile::from_str("[SAPCX]\nImage=SAPC\nVoxel=yes\nRemapable=yes\nCameo=sapicon\n"),
    )
    .unwrap();
    assert_eq!(rules.object("SAPCX").unwrap().image, "SAPCX");
    assert_eq!(
        rules.object("SAPCX").unwrap().voxel_image_load(),
        Some("SAPC")
    );
    assert_eq!(voxel_image_id("SAPCX", Some(&rules)), "SAPC");

    use crate::rules::retail_ini_fixture::retail_assets;
    let Some((_, assets)) = retail_assets() else {
        return;
    };
    let model = UnitModel::load(&assets, "SAPCX", Some(&rules)).expect("SAPC.VXL loads");
    assert_eq!(model.body.unwrap().identity().0, "SAPC");
}
