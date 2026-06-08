use super::*;
use crate::map::resolved_terrain::{test_flat_cell, test_grid};
use crate::map::waypoints::Waypoint;
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::sim::anim_class::spawn::trigger_meteor_shower;
use crate::sim::native_identity::native_identity_cursor;
use crate::sim::rng::SimRng;
use crate::sim::world::retain_process_state_for_load;
use crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS;
use crate::util::sha256::sha256_hex;
use serde_json::Value;
use std::collections::HashMap;

pub(in crate::sim) fn formed_rules(extra: &str) -> RuleSet {
    let ini = IniFile::from_str(
        "[Animations]\n0=METSMALL\n1=METLARGE\n2=CHILD\n3=EXPLODE\n4=WAKE\n5=SPLASH1\n6=SPLASH2\n[General]\nWake=WAKE\n[CombatDamage]\nSplashList=SPLASH1,SPLASH2\n[Warheads]\n0=HE\n[HE]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\nCellSpread=0\n[Clear]\nBuildable=yes\n",
    );
    let mut art = IniFile::from_str(
        "[METSMALL]\nIsMeteor=yes\nMinZVel=-50\nMaxXYVel=100\nElasticity=0\n[METLARGE]\nIsMeteor=yes\nMinZVel=-50\nMaxXYVel=100\nElasticity=0\n[CHILD]\nStart=0\n[EXPLODE]\nStart=0\n[WAKE]\nStart=0\n[SPLASH1]\nStart=0\n[SPLASH2]\nStart=0\n",
    );
    art.merge(&IniFile::from_str(extra));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    let mut registry = ArtRegistry::from_ini(&art);
    for name in [
        "METSMALL", "METLARGE", "CHILD", "EXPLODE", "WAKE", "SPLASH1", "SPLASH2",
    ] {
        registry.bind_anim_frame_count_for_test(name, 16);
    }
    rules.install_art_fixture(registry);
    rules
}

pub(in crate::sim) fn formed_sim(seed: u64, level: u8) -> Simulation {
    let mut sim = Simulation::with_seed(seed);
    let terrain = test_grid(128, 128, |x, y| {
        let mut c = test_flat_cell(x, y);
        c.level = level;
        c.allows_tiberium = true;

        c.speed_costs.track = Some(crate::util::native_x87::NativeF32Bits::ONE);
        c.base_speed_costs.track = Some(crate::util::native_x87::NativeF32Bits::ONE);
        c
    });
    terrain.shared_cell_dummy().set_level_slope(level as i8, 0);
    sim.install_resolved_terrain_for_new_map(terrain);
    *sim.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(128, 128));
    sim.session.set_map_width_for_test(128);
    sim.session.set_map_height_for_test(128);
    sim.session.set_binary_frame_for_test(1000);
    sim
}

fn assert_rng(sim: &Simulation, expected: &Value, when: &str) {
    assert_eq!(
        sha256_hex(sim.scenario_rng.native_state_hex().as_bytes()),
        expected[format!("rng_{when}_sha256")].as_str().unwrap()
    );
}

#[test]
fn meteor_landing_runs_children_without_expire_and_uses_last_water_splash() {
    let rules = formed_rules("[METSMALL]\nIsMeteor=yes\nSpawns=CHILD\nSpawnCount=3\n");
    let mut sim = formed_sim(31, 0);
    let config = rules.art().anim_runtime_config("METSMALL").unwrap();
    let before = sim.scenario_rng.clone();
    let mut expected = before.clone();
    let count = expected
        .next_range_i32_inclusive(0, 3)
        .wrapping_add(expected.next_range_i32_inclusive(0, 3));
    assert!(count > 0);
    assert_eq!(config.spawns.as_deref(), Some("CHILD"));
    assert_eq!(config.spawn_count, 3);
    assert!(
        !sim.anim_bounce_landing(
            config,
            &rules,
            None,
            glam::IVec3::new(10368, 10368, 0),
            &mut FrameEffects::empty()
        )
        .unwrap()
    );
    assert_eq!(sim.anims().count(), count as usize);
    assert_eq!(
        sim.scenario_rng.native_state_hex(),
        expected.native_state_hex()
    );
    let mut water = formed_sim(31, 0);
    water
        .resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(40, 40)
        .unwrap()
        .land_type = 2;
    assert!(
        !water
            .anim_bounce_landing(
                config,
                &rules,
                None,
                glam::IVec3::new(10368, 10368, 0),
                &mut FrameEffects::empty()
            )
            .unwrap()
    );
    let anims: Vec<_> = water.anims().map(|(_, a)| a).collect();
    assert_eq!(anims.len(), 1);
    assert_eq!(water.interner.resolve(anims[0].type_id), "SPLASH2");
    assert_eq!(anims[0].world_coord.z, 3);
    assert_eq!(
        water.scenario_rng.native_state_hex(),
        before.native_state_hex()
    );
}

#[test]
fn retail_meteor_profiles_keep_missing_stock_images_explicit() {
    let Some((_, art)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
        return;
    };
    let Some(mut fixture) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
    for name in [
        "METSMALL", "METLARGE", "METDEBRI", "CRYSTAL1", "CRYSTAL2", "CRYSTAL3", "CRYSTAL4",
    ] {
        let cfg = fixture.rules.art().anim_runtime_config(name).unwrap();
        let section = art.section_or_empty(name);
        assert_eq!(cfg.is_meteor, section.read_bool("IsMeteor", false));
        assert_eq!(cfg.is_tiberium, section.read_bool("IsTiberium", false));
        assert_eq!(cfg.spawn_count, section.read_int("SpawnCount", 0));
        assert_eq!(
            cfg.tiberium_spread_radius,
            section.read_int("TiberiumSpreadRadius", 0)
        );

        let registered = fixture.rules.anim_type_names.contains(name);
        assert_eq!(
            cfg.spawns.as_deref(),
            section
                .read_name("Spawns", 0x80)
                .filter(|_| registered)
                .map(str::to_ascii_uppercase)
                .as_deref()
        );
    }
    assert!(
        fixture
            .rules
            .art()
            .anim_runtime_config("METSMALL")
            .unwrap()
            .is_meteor
    );
    for name in ["METSMALL", "METLARGE"] {
        fixture
            .rules
            .bind_scheduler_anim_assets(&[name.to_string()], &assets, "TEM", "TEMPERATE");
        assert_eq!(
            fixture
                .rules
                .art()
                .anim_runtime_config(name)
                .unwrap()
                .raw_shp_frame_count,
            Some(0),
            "native null image is a bound zero-frame result"
        );
    }

    let registry = fixture.rules.overlay_registry();
    let roots = crate::map::resolved_terrain::scheduler_anim_roots(&fixture.rules, &[]);
    for name in ["CRYSTAL1", "CRYSTAL2", "CRYSTAL3", "CRYSTAL4"] {
        let cfg = fixture.rules.art().anim_runtime_config(name).unwrap();
        if let Some(spawn) = cfg.tiberium_spawn_type.as_deref() {
            let id = registry.id_for_name(spawn).unwrap();
            if let Some(cell_anim) = registry.flags(id).unwrap().cell_anim.as_deref() {
                assert!(roots.contains(&cell_anim.to_ascii_uppercase()));
            }
        }
    }
}

#[test]
fn meteor_flight_restores_native_rng_prior_and_cleans_up() {
    let rules = formed_rules(
        "[METSMALL]\nIsMeteor=yes\nMinZVel=-50\nMaxXYVel=100\nElasticity=0\nSpawns=CHILD\nSpawnCount=3\n[METLARGE]\nIsMeteor=yes\nMinZVel=-50\nMaxXYVel=100\nElasticity=0\nSpawns=CHILD\nSpawnCount=3\n",
    );
    let mut sim = formed_sim(31, 2);
    sim.session.install_waypoints(&HashMap::from([(
        7,
        Waypoint {
            index: 7,
            rx: 40,
            ry: 40,
        },
    )]));
    assert!(trigger_meteor_shower(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        0,
        7
    ));
    let ids: Vec<_> = sim.anims().map(|(&id, _)| id).collect();
    assert!(!ids.is_empty());
    sim.visit_anim(ids[0], &rules, None, &mut FrameEffects::empty())
        .unwrap();
    let bytes =
        crate::sim::snapshot::GameSnapshot::save_validated(&sim, 17, 23, "meteor flight", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load_validated(&bytes, 17, 23, "")
        .unwrap()
        .sim;

    retain_process_state_for_load(
        &mut restored.substrate.raw_cell_occupation,
        &mut restored.session,
        &mut restored.main_rng,
        &mut restored.mapgen_rng,
        &mut restored.resolved_terrain,
        &mut restored.shared_cell_dummy,
        crate::sim::world::SnapshotProcessState::Live(&sim),
    );
    *restored.resolved_terrain = (*sim.resolved_terrain).clone();
    restored.restore_after_snapshot_load().unwrap();
    assert_eq!(
        sim.live_object_order_snapshot(),
        restored.live_object_order_snapshot()
    );
    assert_eq!(
        sim.anims().map(|(_, a)| a.clone()).collect::<Vec<_>>(),
        restored.anims().map(|(_, a)| a.clone()).collect::<Vec<_>>(),
        "restored meteor bodies"
    );

    assert_eq!(
        restored.scenario_rng.native_state_hex(),
        SimRng::new(0).native_state_hex()
    );
    *sim.scenario_rng = SimRng::new(0);
    assert_eq!(sim.state_hash(), restored.state_hash());
    let other_streams = [
        sim.main_rng.native_state_hex(),
        sim.mapgen_rng.native_state_hex(),
    ];
    for _ in 0..100 {
        for world in [&mut sim, &mut restored] {
            let session = &mut *world.session;
            session.set_binary_frame_for_test(session.binary_frame().wrapping_add(1));
            for &id in &ids {
                world
                    .visit_anim(id, &rules, None, &mut FrameEffects::empty())
                    .unwrap();
            }
            world.flush_pending_delete();
        }
    }
    assert_eq!(sim.state_hash(), restored.state_hash());
    assert!(ids.iter().all(|&id| sim.anim(id).is_none()));
    assert_eq!(
        [
            sim.main_rng.native_state_hex(),
            sim.mapgen_rng.native_state_hex()
        ],
        other_streams
    );
}

#[test]
fn strict_and_tolerant_spawn_closures_bind_cycles_with_explicit_custom_images() {
    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let cycle = "[METSMALL]\nImage=BEACON\nSpawns=METLARGE\n[METLARGE]\nImage=BEACON\nSpawns=CHILD\n[CHILD]\nImage=BEACON\nSpawns=METSMALL\n";
    let art = IniFile::from_str(cycle);

    let mut rules = formed_rules(cycle);
    for strict in [true, false] {
        rules.install_art_fixture(ArtRegistry::from_ini(&art));
        let roots = vec!["METSMALL".to_string()];
        if strict {
            rules.bind_scheduler_anim_assets(&roots, &assets, "TEM", "TEMPERATE");
        } else {
            assert_eq!(
                rules.bind_anim_class_assets(&roots, &assets, "TEM", "TEMPERATE"),
                0
            );
        }
        let bound = rules.art().scheduler_anim_types();
        assert_eq!(bound.len(), 3);
        for name in ["METSMALL", "METLARGE", "CHILD"] {
            assert!(bound.contains(name));
            assert_eq!(
                rules
                    .art()
                    .anim_runtime_config(name)
                    .unwrap()
                    .raw_shp_frame_count,
                Some(10)
            );
        }
    }
    let ini = IniFile::from_str(
        "[Animations]\n0=CHILD\n[OverlayTypes]\n0=TIB01\n[TIB01]\nTiberium=yes\nCellAnim=CHILD\n",
    );
    let rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    assert!(
        crate::map::resolved_terrain::scheduler_anim_roots(&rules, &[])
            .contains(&"CHILD".to_string())
    );
}
