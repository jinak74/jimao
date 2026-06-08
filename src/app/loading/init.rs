use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::app::frontend::skirmish::{
    build_overlay_presentation, house_color_map_for_launch_session,
};
use crate::app::loading::fresh_scenario::{
    FreshMapMaterialization, FreshScenarioLoadContextDescriptor, FreshScenarioParts,
};
use crate::app::loading::init_helpers::{
    DebugSpawnMarch, build_tile_atlas, cells_by_distance_from, debug_spawn_owner,
    parse_debug_spawn_march_env, parse_debug_spawn_units_env, theater_ext_for,
};
use crate::app::match_bootstrap::LoadingStartup;
use crate::sim::scenario_bootstrap::{
    FreshScenarioPrefix, ScenarioBootstrapRng, StockOfflinePrefixProjection,
    apply_pre_fill_scenario_prefix_launch_session, initialize_skirmish_launch_houses,
};

#[cfg(test)]
use crate::app::presentation::lighting::rebuild_lighting_grid_from_sim;
#[cfg(test)]
use crate::app::presentation::lighting::{build_lighting_grid_from_view, derive_lighting_view};
use crate::assets::asset_manager::AssetManager;
#[cfg(test)]
use crate::assets::asset_manager::MediaArchiveMode;
use crate::map::basic::{BasicSection, BridgeDestroyabilityMode};
use crate::map::houses::{self, HouseColorMap, HouseRoster};
use crate::map::lighting::{self, CellLightGrid, LightingConfig};
use crate::map::map_file::MapFile;
use crate::map::overlay::{OverlayEntry, TerrainObject};
use crate::map::resolved_terrain::{ResolvedTerrainGrid, scheduler_anim_roots};
use crate::map::source::{
    LoadedMap, LoadedMapSource, load_map_by_name_or_path_with_assets, try_load_mmx,
};
use crate::map::terrain::{self, TerrainGrid};
use crate::map::theater;
use crate::map::waypoints;
use crate::render::batch::BatchRenderer;
use crate::render::bridge_atlas::BridgeAtlas;
use crate::render::gpu::GpuContext;
use crate::render::overlay_atlas::OverlayAtlas;
use crate::render::sidebar_cameo_atlas::SidebarCameoAtlas;
use crate::render::sidebar_chrome::SidebarChromeSet;
use crate::render::sprite_atlas::SpriteAtlas;
use crate::render::tile_atlas::TileAtlas;
use crate::render::unit_atlas::UnitAtlas;
#[cfg(test)]
use crate::rules::art_data::ArtRegistry;
#[cfg(test)]
use crate::rules::ini_parser::IniFile;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::rule_policy::{BootstrapRuleProfile, RulePolicy};
use crate::rules::ruleset::RuleSet;
use crate::sim::world::Simulation;

fn connect_startup_crate_overlays(
    overlays: &mut Vec<OverlayEntry>,
    simulation: &Simulation,
) -> usize {
    let Some(grid) = simulation.overlay_grid() else {
        return 0;
    };
    let mut seen = BTreeSet::new();
    let candidates = grid
        .pending_dirty_cells()
        .iter()
        .copied()
        .filter(|cell| seen.insert(*cell))
        .filter_map(|(rx, ry)| {
            let cell = grid.cell(rx, ry);
            Some(OverlayEntry {
                rx,
                ry,
                overlay_id: cell.overlay_id?,
                frame: cell.overlay_data,
            })
        })
        .collect();
    let mut index = crate::app::presentation::overlay_index::OverlayRenderIndex::default();
    index.replace_from_source(std::mem::take(overlays));
    let synced = index.upsert_occupied(candidates);
    *overlays = index.as_slice().to_vec();
    synced
}

#[cfg(all(test, tests_app))]
mod map_wall_owner_candidate_tests {
    use super::*;
    use crate::map::entities::EntityCategory;
    use crate::rules::terrain_rules::LandType;
    use crate::sim::combat::Health;
    use crate::sim::components::BuildingUp;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::overlay_grid::{MapWallOwnerCandidate, OverlayGrid};
    use crate::sim::power_system::PowerState;
    use crate::sim::radiation::RadDetonation;
    use crate::sim::runtime::map_wall_owner_candidate_from_building;

    fn detonate_radiation(
        sim: &mut Simulation,
        detonation: RadDetonation,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        let theater = sim.session().theater().to_owned();
        let mut lights = std::mem::take(sim.lighting_sources_mut_for_test());
        sim.radiation_mut_for_test().apply_detonation(
            detonation,
            0,
            &theater,
            rules,
            None,
            &mut lights,
        );
        *sim.lighting_sources_mut_for_test() = lights;
    }

    fn flat_terrain(width: u16, height: u16) -> ResolvedTerrainGrid {
        crate::map::resolved_terrain::test_grid(
            width,
            height,
            crate::map::resolved_terrain::test_loader_clear_cell,
        )
    }

    fn building(
        stable_id: u64,
        type_id: &str,
        owner: &str,
        rx: u16,
        ry: u16,
        foundation: &str,
    ) -> GameEntity {
        let mut entity = GameEntity::test_default_of_category(
            stable_id,
            type_id,
            owner,
            rx,
            ry,
            EntityCategory::Structure,
        );
        entity
            .seldom
            .type_facts
            .set_foundation_for_test(foundation.to_string().into());
        entity.lifecycle.set_object_alive_for_test(true);
        entity.lifecycle.set_cell_marked_for_test(true);
        entity
    }

    #[test]
    fn gsi_04_07_placement_production_wall_owner_uses_building_get_coords_center() {
        let terrain = flat_terrain(15, 10);
        let gacnst = building(1, "GACNST", "GDI", 8, 8, "4x4");
        let cabhut = building(2, "CABHUT", "Neutral", 14, 9, "1x1");
        let gacnst_candidate = map_wall_owner_candidate_from_building(&gacnst, &terrain, true);
        let cabhut_candidate = map_wall_owner_candidate_from_building(&cabhut, &terrain, true);

        assert_eq!(
            (gacnst_candidate.world_x, gacnst_candidate.world_y),
            (8 * 256 + 128 + 3 * 128, 8 * 256 + 128 + 3 * 128)
        );
        assert_eq!(
            (cabhut_candidate.world_x, cabhut_candidate.world_y),
            (14 * 256 + 128, 9 * 256 + 128),
            "a 1x1 foundation has zero GetCoords projection"
        );
        let registry = OverlayTypeRegistry::from_ini(
            &IniFile::from_str("[OverlayTypes]\n0=GAWALL\n[GAWALL]\nWall=yes\n"),
            None,
        );
        let mut projected_grid = OverlayGrid::new(15, 10);
        projected_grid.place_overlay(12, 9, 0, 0);
        projected_grid.reconstruct_map_wall_owners(
            &terrain,
            &registry,
            &[gacnst_candidate, cabhut_candidate],
        );
        assert_eq!(projected_grid.cell(12, 9).wall_owner, Some(cabhut.owner()));

        let mut centered_grid = OverlayGrid::new(15, 10);
        centered_grid.place_overlay(11, 9, 0, 0);
        centered_grid.reconstruct_map_wall_owners(
            &terrain,
            &registry,
            &[gacnst_candidate, cabhut_candidate],
        );
        assert_eq!(centered_grid.cell(11, 9).wall_owner, Some(gacnst.owner()));

        let mut northwest_grid = OverlayGrid::new(15, 10);
        northwest_grid.place_overlay(11, 9, 0, 0);
        northwest_grid.reconstruct_map_wall_owners(
            &terrain,
            &registry,
            &[
                MapWallOwnerCandidate {
                    world_x: 8 * 256 + 128,
                    world_y: 8 * 256 + 128,
                    ..gacnst_candidate
                },
                MapWallOwnerCandidate {
                    world_x: 14 * 256 + 128,
                    world_y: 9 * 256 + 128,
                    ..cabhut_candidate
                },
            ],
        );
        assert_eq!(
            northwest_grid.cell(11, 9).wall_owner,
            Some(cabhut.owner()),
            "the former north-west candidate coordinates select the wrong owner"
        );
    }

    #[test]
    fn match_lighting_global_refresh_publishes_before_the_next_draw() {
        use crate::app::presentation::lighting::MatchLighting;
        let terrain = flat_terrain(128, 128);
        let mut sim = Simulation::with_seed(0x1a);
        sim.session_mut_for_test()
            .lighting_mut()
            .set_current_ambient_for_test(30);
        let mut lights = MatchLighting::default();
        lights.install(
            CellLightGrid::new(),
            LightingConfig::default(),
            2,
            Some((&terrain, &sim)),
            None,
        );
        let tint_a = lights.grid().terrain_tile_tint_at((1, 1));
        lights.refresh(&terrain, &sim, 2);
        assert_eq!(lights.grid().terrain_tile_tint_at((1, 1)), tint_a);
        sim.session_mut_for_test()
            .lighting_mut()
            .set_current_ambient_for_test(60);
        let grid_b =
            rebuild_lighting_grid_from_sim(&terrain, &LightingConfig::default(), Some(&sim), 2);
        lights.refresh(&terrain, &sim, 2);
        for cell in [(1, 1), (127, 127)] {
            assert_eq!(
                lights.grid().terrain_tile_tint_at(cell),
                grid_b.terrain_tile_tint_at(cell)
            );
        }
        sim.session_mut_for_test()
            .lighting_mut()
            .set_current_ambient_for_test(90);
        let grid_c =
            rebuild_lighting_grid_from_sim(&terrain, &LightingConfig::default(), Some(&sim), 2);
        lights.refresh(&terrain, &sim, 2);
        assert_ne!(tint_a, grid_b.terrain_tile_tint_at((1, 1)));
        assert_ne!(
            grid_b.terrain_tile_tint_at((1, 1)),
            grid_c.terrain_tile_tint_at((1, 1))
        );
        for cell in [(1, 1), (127, 127)] {
            assert_eq!(
                lights.grid().terrain_tile_tint_at(cell),
                grid_c.terrain_tile_tint_at(cell)
            );
        }

        lights.refresh(&terrain, &sim, 2);
        for cell in [(1, 1), (127, 127)] {
            assert_eq!(
                lights.grid().terrain_tile_tint_at(cell),
                grid_c.terrain_tile_tint_at(cell)
            );
        }
    }

    #[test]
    fn match_lighting_restore_discards_outgoing_pending_samples() {
        use crate::app::presentation::lighting::MatchLighting;
        use crate::sim::light_sources::LightingEvent;
        let terrain = flat_terrain(128, 128);
        let rules = lighting_rules();
        let mut sim = Simulation::with_seed(0x1b);
        seed_live_lamp(&mut sim, &rules);
        sim.session_mut_for_test()
            .lighting_mut()
            .set_current_ambient_for_test(30);
        let mut lights = MatchLighting::default();
        lights.install(
            CellLightGrid::new(),
            LightingConfig::default(),
            2,
            Some((&terrain, &sim)),
            None,
        );
        let restored_tint = lights.grid().terrain_tile_tint_at((1, 1));
        sim.session_mut_for_test()
            .lighting_mut()
            .set_current_ambient_for_test(90);
        lights.refresh(&terrain, &sim, 2);
        sim.lighting_sources_mut_for_test()
            .set_building_light_active(41, false);
        sim.publish_global_lighting(crate::sim::light_sources::PaletteUpdate::from_scenario(
            sim.session().lighting(),
        ));
        assert!(!sim.lighting_sources().pending().is_empty());
        detonate_radiation(
            &mut sim,
            RadDetonation {
                rx: 120,
                ry: 120,
                rad_level: 500,
                spread: 1,
                rad_type: None,
                firing_house: None,
                invoker: None,
            },
            &rules,
        );
        assert!(matches!(
            sim.lighting_sources().pending().last(),
            Some(LightingEvent::Radiation { .. })
        ));
        sim.session_mut_for_test()
            .lighting_mut()
            .set_current_ambient_for_test(30);
        sim.rebuild_lighting_sources_for_test(&rules);
        assert!(sim.lighting_sources().pending().is_empty());
        assert!(sim.lighting_sources().buildings()[&41].active);

        lights.install(
            CellLightGrid::new(),
            LightingConfig::default(),
            2,
            Some((&terrain, &sim)),
            None,
        );
        for _ in 0..3 {
            assert_eq!(lights.grid().terrain_tile_tint_at((1, 1)), restored_tint);
            lights.refresh(&terrain, &sim, 2);
        }
        assert_eq!(lights.grid().terrain_tile_tint_at((1, 1)), restored_tint);
    }

    #[test]
    fn match_lighting_installs_selected_detail_and_removes_live_source_area() {
        use crate::app::presentation::lighting::MatchLighting;
        let terrain = flat_terrain(32, 32);
        let rules = lighting_rules();
        let mut sim = Simulation::with_seed(0x1c);
        seed_live_lamp(&mut sim, &rules);
        let mut lights = MatchLighting::default();
        lights.install(
            CellLightGrid::new(),
            LightingConfig::default(),
            1,
            Some((&terrain, &sim)),
            None,
        );
        assert_eq!(
            lights
                .grid()
                .cell_light_at((4, 5))
                .unwrap()
                .raw_additive_intensity,
            0
        );
        lights.refresh(&terrain, &sim, 2);
        assert!(
            lights
                .grid()
                .cell_light_at((4, 5))
                .unwrap()
                .raw_additive_intensity
                > 0
        );
        let distant = lights.grid().cell_light_at((31, 31)).unwrap().clone();
        sim.lighting_sources_mut_for_test()
            .destroy_building_light(41);
        sim.entities_mut_for_test()
            .remove(41)
            .expect("remove live lamp");
        lights.refresh(&terrain, &sim, 2);
        let rebuilt =
            rebuild_lighting_grid_from_sim(&terrain, &LightingConfig::default(), Some(&sim), 2);
        for (cell, light) in rebuilt.cells() {
            let actual = lights.grid().cell_light_at(cell).unwrap();
            assert_eq!(actual.raw_additive_intensity, light.raw_additive_intensity);
            assert_eq!(actual.raw_rgb, light.raw_rgb);
            assert_eq!(
                lights.grid().terrain_tile_tint_at(cell),
                rebuilt.terrain_tile_tint_at(cell)
            );
        }
        assert_eq!(lights.grid().cell_light_at((31, 31)).unwrap(), &distant);
    }

    #[test]
    fn match_lighting_fatal_then_global_survives_production_frame_output() {
        use crate::app::presentation::lighting::MatchLighting;
        use crate::sim::light_sources::LightingEvent;
        let rules = lighting_rules();
        let terrain = flat_terrain(16, 16);
        let mut sim = Simulation::with_seed(0x1d);
        sim.session_mut_for_test()
            .lighting_mut()
            .normal_mut_for_test()
            .red_percent = 0;
        sim.session_mut_for_test()
            .lighting_mut()
            .normal_mut_for_test()
            .green_percent = 0;
        sim.session_mut_for_test()
            .lighting_mut()
            .normal_mut_for_test()
            .blue_percent = 0;
        sim.session_mut_for_test()
            .lighting_mut()
            .normal_mut_for_test()
            .ground_units = 0;
        sim.session_mut_for_test()
            .lighting_mut()
            .normal_mut_for_test()
            .level_units = 0;
        seed_live_lamp(&mut sim, &rules);
        let mut lights = MatchLighting::default();
        lights.install(
            CellLightGrid::new(),
            LightingConfig::default(),
            2,
            Some((&terrain, &sim)),
            None,
        );
        sim.lighting_sources_mut_for_test().discard_pending();

        fatal_lamp_stage(&mut sim, &rules, 41);
        sim.session_mut_for_test()
            .lighting_mut()
            .set_current_ambient_for_test(30);
        sim.session_mut_for_test()
            .lighting_mut()
            .set_target_ambient_for_test(30);
        sim.publish_global_lighting(crate::sim::light_sources::PaletteUpdate::from_scenario(
            sim.session().lighting(),
        ));
        let mut rt = crate::sim::runtime::SimRuntime::from_simulation(sim);
        rt.resources_mut().rules = rules;
        let frame = rt
            .advance_frame(
                &[],
                16,
                crate::sim::world::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("fixture frame must complete");
        assert!(matches!(frame.lighting_events.as_slice(),
            [LightingEvent::Building { id: 41, source: Some(source) },
             LightingEvent::Global { .. }] if !source.active));
        lights.apply_events(&terrain, &frame.lighting_events);
        let cell = lights.grid().cell_light_at((4, 5)).unwrap();
        assert_eq!(cell.raw_rgb, [0; 3]);
        assert_eq!(cell.additive_intensity, 0);

        assert_eq!(cell.common_scalar, 300);
        let final_rebuild = rebuild_lighting_grid_from_sim(
            &terrain,
            &LightingConfig::default(),
            Some(&rt.simulation),
            2,
        );
        assert_eq!(
            final_rebuild.cell_light_at((4, 5)).unwrap().common_scalar,
            0
        );
        let next = rt
            .advance_frame(
                &[],
                16,
                crate::sim::world::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("fixture frame must complete");
        assert!(
            next.lighting_events.is_empty(),
            "outgoing history is consumed once"
        );

        rt.simulation
            .lighting_sources_mut_for_test()
            .set_building_light_active(41, true);
        rt.simulation
            .lighting_sources_mut_for_test()
            .set_building_light_active(41, false);
        apply_lighting_events(&mut lights, &terrain, &mut rt.simulation);
        assert_eq!(
            lights.grid().cell_light_at((4, 5)).unwrap().common_scalar,
            0
        );
        assert_eq!(
            lights.grid().cell_light_at((15, 15)).unwrap().common_scalar,
            300,
            "a source refresh must not rebuild distant retained cells"
        );
    }

    #[test]
    fn match_lighting_source_global_source_uses_the_new_sampling_ambient() {
        use crate::app::presentation::lighting::MatchLighting;
        use crate::sim::light_sources::LightingEvent;
        let rules = lighting_rules();
        let terrain = flat_terrain(16, 16);
        let mut sim = Simulation::with_seed(0x1e);
        sim.session_mut_for_test()
            .lighting_mut()
            .normal_mut_for_test()
            .red_percent = 20;
        sim.session_mut_for_test()
            .lighting_mut()
            .normal_mut_for_test()
            .green_percent = 20;
        sim.session_mut_for_test()
            .lighting_mut()
            .normal_mut_for_test()
            .blue_percent = 20;
        seed_live_lamp(&mut sim, &rules);
        sim.session_mut_for_test()
            .lighting_mut()
            .set_current_ambient_for_test(30);
        let mut lights = MatchLighting::default();
        lights.install(
            CellLightGrid::new(),
            LightingConfig::default(),
            2,
            Some((&terrain, &sim)),
            None,
        );
        sim.lighting_sources_mut_for_test().discard_pending();
        sim.lighting_sources_mut_for_test()
            .set_building_light_active(41, false);
        let radiation = RadDetonation {
            rx: 15,
            ry: 15,
            rad_level: 500,
            spread: 1,
            rad_type: None,
            firing_house: None,
            invoker: None,
        };
        detonate_radiation(&mut sim, radiation.clone(), &rules);
        sim.session_mut_for_test()
            .lighting_mut()
            .set_current_ambient_for_test(250);
        sim.publish_global_lighting(crate::sim::light_sources::PaletteUpdate::from_scenario(
            sim.session().lighting(),
        ));
        sim.lighting_sources_mut_for_test()
            .set_building_light_active(41, true);
        detonate_radiation(&mut sim, radiation, &rules);
        assert!(matches!(
            sim.lighting_sources().pending(),
            [
                LightingEvent::Building { .. },
                LightingEvent::Radiation { .. },
                LightingEvent::Global { .. },
                LightingEvent::Building { .. },
                LightingEvent::Radiation { .. }
            ]
        ));
        apply_lighting_events(&mut lights, &terrain, &mut sim);
        let expected =
            rebuild_lighting_grid_from_sim(&terrain, &LightingConfig::default(), Some(&sim), 2);
        let actual = lights.grid().cell_light_at((4, 5)).unwrap();
        let expected = expected.cell_light_at((4, 5)).unwrap();
        assert_eq!(actual.raw_rgb, expected.raw_rgb);
        assert_eq!(actual.scale16, expected.scale16);
        assert_eq!(actual.raw_rgb, [300, 400, 500]);
        assert_eq!(actual.scale16, 32768);
        assert_eq!(actual.common_scalar, expected.common_scalar);
        assert_eq!(actual.common_scalar, 1000);
        assert_eq!(actual.raw_top_scalar, expected.raw_top_scalar);
        assert!(actual.raw_top_scalar > 2000);
        let mut incorrectly_global_last = actual.clone();
        incorrectly_global_last.refresh_retained_scalars(
            derive_lighting_view(&LightingConfig::default(), Some(&sim), 2)
                .profile
                .units,
            0,
        );
        assert_eq!(incorrectly_global_last.common_scalar, 1325);
        assert_ne!(
            actual.common_scalar, incorrectly_global_last.common_scalar,
            "this fixture distinguishes full-sample cap-before-scale from retained refresh"
        );
    }

    #[test]
    fn match_lighting_ion_new_source_keeps_normal_profile_and_palette_rows() {
        use crate::app::presentation::lighting::MatchLighting;
        use crate::render::palette_light::PaletteLight;
        use crate::sim::scenario_session::ScenarioLightingProfile;
        let rules = lighting_rules();
        let terrain = flat_terrain(16, 16);
        let mut sim = Simulation::with_seed(0x1f);
        sim.session_mut_for_test()
            .lighting_mut()
            .set_current_ambient_for_test(30);
        sim.session_mut_for_test()
            .lighting_mut()
            .ion_mut_for_test()
            .red_percent = 20;
        sim.session_mut_for_test()
            .lighting_mut()
            .ion_mut_for_test()
            .green_percent = 90;
        sim.session_mut_for_test()
            .lighting_mut()
            .ion_mut_for_test()
            .blue_percent = 40;
        let mut lights = MatchLighting::default();
        lights.install(
            CellLightGrid::new(),
            LightingConfig::default(),
            2,
            Some((&terrain, &sim)),
            None,
        );
        let original_key = lights.grid().cell_light_at((4, 5)).unwrap().rgb_key;

        let owner = sim.intern("LightingFixture");
        *sim.lightning_storm_mut_for_test() =
            crate::sim::superweapon::lightning_storm::LightningStorm::raging_for_test(
                owner,
                (0, 0),
            );
        sim.session_mut_for_test()
            .lighting_mut()
            .select(ScenarioLightingProfile::Ion);
        sim.publish_global_lighting(crate::sim::light_sources::PaletteUpdate::from_scenario(
            sim.session().lighting(),
        ));
        seed_live_lamp(&mut sim, &rules);
        apply_lighting_events(&mut lights, &terrain, &mut sim);
        let normal_cell = lights.grid().cell_light_at((4, 5)).unwrap().clone();
        assert_eq!(
            normal_cell.raw_rgb,
            [1100, 1200, 1300],
            "full source sampling uses normal scenario RGB even during Ion"
        );
        assert_ne!(
            normal_cell.rgb_key, original_key,
            "new Convert identity is created during Ion"
        );
        let rows = if normal_cell.rgb_key.iter().sum::<i32>() < 2000 {
            27
        } else {
            53
        };
        assert_eq!(
            PaletteLight::cell(lights.grid(), (4, 5), false),
            PaletteLight::new([200, 900, 400], rows, normal_cell.common_scalar, false)
        );
        let ion_tint = lights.grid().body_tint_at((4, 5), 0);
        *sim.lightning_storm_mut_for_test() = Default::default();
        sim.session_mut_for_test()
            .lighting_mut()
            .select(ScenarioLightingProfile::Normal);
        sim.publish_global_lighting(crate::sim::light_sources::PaletteUpdate::from_scenario(
            sim.session().lighting(),
        ));
        apply_lighting_events(&mut lights, &terrain, &mut sim);
        let restored = lights.grid().cell_light_at((4, 5)).unwrap();
        assert_eq!(restored.rgb_key, normal_cell.rgb_key);
        assert_eq!(restored.profile_id, normal_cell.profile_id);
        assert_eq!(restored.scale16, normal_cell.scale16);
        assert_eq!(
            PaletteLight::cell(lights.grid(), (4, 5), false),
            PaletteLight::new(normal_cell.rgb_key, rows, restored.common_scalar, false)
        );
        assert_ne!(lights.grid().body_tint_at((4, 5), 0), ion_tint);
    }

    fn fatal_lamp_stage(sim: &mut Simulation, rules: &RuleSet, id: u64) {
        sim.apply_fatal_lifecycle_stage(
            rules,
            crate::sim::combat::FatalLifecycleStage::BeforeBuildingDestruction,
            id,
            EntityCategory::Structure,
            crate::sim::world::UninitContext::new(rules),
        );
    }

    fn apply_lighting_events(
        lighting: &mut crate::app::presentation::lighting::MatchLighting,
        terrain: &ResolvedTerrainGrid,
        sim: &mut Simulation,
    ) {
        let events = sim.lighting_sources_mut_for_test().take_pending();
        lighting.apply_events(terrain, &events);
    }

    fn lighting_rules() -> RuleSet {
        let mut rules = RuleSet::from_ini(&IniFile::from_str(
            "[BuildingTypes]\n0=LAMP\n\
             [LAMP]\nStrength=100\nPowered=yes\nPower=-100\n\
             LightVisibility=2048\nLightIntensity=.2\n\
             LightRedTint=.1\nLightGreenTint=.2\nLightBlueTint=.3\n",
        ))
        .expect("lighting rules");

        let mut radiation = crate::rules::ruleset::RadiationRules::default();
        radiation.duration_multiple = 1;
        radiation.application_delay = 16;
        radiation.level_max = 500;
        radiation.level_delay = 90;
        radiation.light_delay = 90;
        radiation.level_factor = 0.2;
        radiation.light_factor = crate::util::fixed_math::SimFixed::from_num(0.1_f32);
        radiation.tint_factor = crate::util::fixed_math::SimFixed::from_num(1.0_f32);
        radiation.color = (0, 255, 0);
        radiation.site_warhead = "RadSite".to_string();
        rules.radiation = radiation;
        rules
    }

    fn seed_live_lamp(sim: &mut Simulation, rules: &RuleSet) -> crate::sim::intern::InternedId {
        let owner = sim.intern("House");
        let type_ref = sim.intern("LAMP");
        let mut lamp = GameEntity::new_at_frame_zero_for_test(
            41,
            4,
            5,
            0,
            0,
            owner,
            Health::new(100),
            type_ref,
            EntityCategory::Structure,
            0,
            0,
            false,
        );
        lamp.lifecycle.set_object_alive_for_test(true);
        lamp.lifecycle.set_in_limbo_for_test(false);
        lamp.lifecycle.set_cell_marked_for_test(false);
        lamp.install_building_up(BuildingUp::completing_in_ticks(9, 0), 0);
        sim.entities_mut_for_test().insert(lamp);
        sim.add_entity_occupancy(41);
        sim.light_building_for_test(41, rules);
        owner
    }

    #[test]
    fn gsi_04_20_building_lamp_tracks_explicit_activity_and_detail() {
        let rules = lighting_rules();
        let mut sim = Simulation::with_seed(0x420);
        let owner = seed_live_lamp(&mut sim, &rules);
        let config = LightingConfig::default();

        let lit = derive_lighting_view(&config, Some(&sim), 2);
        assert_eq!(
            lit.point_lights.len(),
            1,
            "BuildingUp does not suppress LightSource"
        );
        let low_detail = derive_lighting_view(&config, Some(&sim), 1);
        assert!(low_detail.point_lights.is_empty());
        assert_ne!(lit, low_detail);

        let mut power_state = PowerState::default();
        power_state.set_total_output_for_test(0);
        power_state.set_total_drain_for_test(100);
        power_state.set_is_low_power_for_test(true);
        sim.power_states_mut_for_test().insert(owner, power_state);
        let offline = derive_lighting_view(&config, Some(&sim), 2);

        assert_eq!(offline.point_lights, lit.point_lights);
        assert_eq!(lit, offline);

        let power = sim
            .power_states_mut_for_test()
            .get_mut(&owner)
            .expect("power state");
        power.set_total_output_for_test(100);
        power.set_is_low_power_for_test(false);
        let restored = derive_lighting_view(&config, Some(&sim), 2);
        assert_eq!(restored.point_lights.len(), 1);
        assert_eq!(lit, restored);

        sim.lighting_sources_mut_for_test()
            .set_building_light_active(41, false);
        let disabled = derive_lighting_view(&config, Some(&sim), 2);
        assert!(disabled.point_lights.is_empty());

        sim.light_building_for_test(41, &rules);
        assert_eq!(derive_lighting_view(&config, Some(&sim), 2), lit);
        fatal_lamp_stage(&mut sim, &rules, 41);
        assert!(
            derive_lighting_view(&config, Some(&sim), 2)
                .point_lights
                .is_empty()
        );
    }

    #[test]
    fn gsi_04_20_building_lamp_tracks_capture_power_and_sale_lifecycle() {
        let mut rules = lighting_rules();
        rules.set_buildup_control_for_test("LAMP", [0, 25, 2]);
        let mut sim = Simulation::with_seed(0x4201);
        let _original_owner = seed_live_lamp(&mut sim, &rules);
        let captured_owner = sim.intern("Captured");
        let config = LightingConfig::default();

        let before_capture = derive_lighting_view(&config, Some(&sim), 2);
        assert_eq!(before_capture.point_lights.len(), 1);

        let mut power_state = PowerState::default();
        power_state.set_total_output_for_test(0);
        power_state.set_total_drain_for_test(100);
        power_state.set_is_low_power_for_test(true);
        sim.power_states_mut_for_test()
            .insert(captured_owner, power_state);
        sim.change_owner(41, captured_owner);
        let captured_offline = derive_lighting_view(&config, Some(&sim), 2);
        assert_eq!(captured_offline.point_lights, before_capture.point_lights);
        assert_eq!(before_capture, captured_offline);

        let power = sim
            .power_states_mut_for_test()
            .get_mut(&captured_owner)
            .expect("captured owner power state");
        power.set_total_output_for_test(100);
        power.set_is_low_power_for_test(false);
        let captured_online = derive_lighting_view(&config, Some(&sim), 2);
        assert_eq!(captured_online.point_lights.len(), 1);
        assert_eq!(before_capture, captured_online);

        assert!(crate::sim::production::sell_building_now_for_test(
            &mut sim, &rules, 41
        ));
        let sold = derive_lighting_view(&config, Some(&sim), 2);
        assert!(sold.point_lights.is_empty());
        assert_ne!(captured_online, sold);
    }

    #[test]
    fn gsi_04_20_composed_scenario_lamp_and_radiation_reach_world_tint_consumer() {
        let rules = lighting_rules();
        let mut sim = Simulation::with_seed(0x4202);
        seed_live_lamp(&mut sim, &rules);
        sim.session_mut_for_test()
            .lighting_mut()
            .set_current_ambient_for_test(80);
        let ion_ambient = sim.session().lighting().ion().ambient_percent;
        sim.session_mut_for_test()
            .lighting_mut()
            .set_target_ambient_for_test(ion_ambient);
        sim.session_mut_for_test()
            .lighting_mut()
            .set_selected_profile_for_test(
                crate::sim::scenario_session::ScenarioLightingProfile::Ion,
            );
        detonate_radiation(
            &mut sim,
            RadDetonation {
                rx: 4,
                ry: 5,
                rad_level: 500,
                spread: 10,
                rad_type: None,
                firing_house: None,
                invoker: None,
            },
            &rules,
        );

        let terrain = flat_terrain(10, 10);
        let view = derive_lighting_view(&LightingConfig::default(), Some(&sim), 2);
        assert_eq!(view.profile.units.ambient_percent, 80);
        assert_eq!(
            view.point_lights.len(),
            2,
            "lamp and RadSite are both present"
        );

        let base = lighting::build_cell_light_grid_from_heights_and_units_with_detail(
            terrain.iter().map(|cell| ((cell.rx, cell.ry), cell.level)),
            view.profile,
            view.detail_level,
        );
        let composed = build_lighting_grid_from_view(&terrain, &view);
        let center = composed.cell_light_at((4, 5)).expect("composed cell light");
        assert_eq!(
            center.raw_additive_intensity,
            view.point_lights
                .iter()
                .map(|light| light.intensity)
                .sum::<i32>(),
            "both centered sources accumulate over the selected scenario profile"
        );
        assert_ne!(
            composed.body_tint_at((4, 5), 0),
            base.body_tint_at((4, 5), 0),
            "the world-instance unit tint consumer observes the composed grid"
        );
    }

    #[test]
    fn gsi_04_20_same_cell_radiation_merge_changes_the_light_view() {
        let rules = lighting_rules();
        let mut sim = Simulation::with_seed(0x421);
        let detonation = RadDetonation {
            rx: 10,
            ry: 11,
            rad_level: 500,
            spread: 10,
            rad_type: None,
            firing_house: None,
            invoker: None,
        };
        detonate_radiation(&mut sim, detonation.clone(), &rules);
        let first = derive_lighting_view(&LightingConfig::default(), Some(&sim), 2);
        assert_eq!(first.point_lights.len(), 1);

        detonate_radiation(&mut sim, detonation, &rules);
        let merged = derive_lighting_view(&LightingConfig::default(), Some(&sim), 2);
        assert_eq!(merged.point_lights.len(), 1);
        assert_ne!(first, merged);
        assert_ne!(
            first.point_lights[0].intensity,
            merged.point_lights[0].intensity
        );
    }
}

pub struct ScenarioLoadInputs {
    pub(crate) campaign_names: Option<crate::rules::campaign_loading::CampaignScenarioNames>,
    pub(crate) startup: LoadingStartup,
    pub(crate) map_source: LoadedMapSource,

    pub(crate) map_hash: Option<u64>,
    pub basic: BasicSection,
    pub ranking: crate::map::ranking::RankingSection,
    pub terrain_grid: Option<TerrainGrid>,
    pub resolved_terrain: Option<ResolvedTerrainGrid>,
    pub simulation: Option<Simulation>,

    pub overlays: Vec<OverlayEntry>,

    pub terrain_objects: Vec<TerrainObject>,
    pub house_roster: HouseRoster,

    pub rules: Option<RuleSet>,

    pub map_lighting_config: LightingConfig,

    pub theater_name: String,

    pub theater_ext: String,

    pub sandbox_full_visibility: bool,

    pub(crate) opening_view_cell: Option<(u16, u16)>,

    pub camera_anchor_x: f32,
    pub camera_anchor_y: f32,

}

pub struct PresentationLoadAssets {
    pub tile_atlas: Option<TileAtlas>,

    pub building_zshape: Option<crate::render::building_zshape::BuildingZShape>,
    pub unit_atlas: Option<UnitAtlas>,

    pub palette_set: Option<crate::render::palette_textures::PaletteSet>,
    pub sprite_atlas: Option<SpriteAtlas>,
    pub overlay_atlas: Option<OverlayAtlas>,
    pub bridge_atlas: Option<BridgeAtlas>,
    pub sidebar_cameo_atlas: Option<SidebarCameoAtlas>,
    pub sidebar_chrome: Option<SidebarChromeSet>,

    pub match_layout_ini: Option<crate::rules::ini_parser::IniFile>,
    pub(crate) map_layout_parts: Vec<crate::ui::added_parts::AddedPart>,
    #[cfg(feature = "phobos")]
    pub sw_sidebar_ui: crate::rules::phobos_sw_sidebar::SuperWeaponSidebarUi,

    #[cfg(feature = "phobos")]
    pub center_pause_menu_background: bool,
    #[cfg(feature = "phobos")]
    pub sw_sidebar_art: Option<crate::render::sw_sidebar_art::SwSidebarArt>,

    pub(crate) outcome_banner_side_art:
        Option<crate::app::presentation::outcome_banner::OutcomeBannerArt>,

    pub(crate) end_game_banner: Option<crate::app::presentation::outcome_banner::EndGameBanner>,
    pub(crate) software_cursor: Option<crate::app::presentation::render::SoftwareCursor>,

    pub overlay_names: BTreeMap<u8, String>,

    pub overlay_radar_colors: HashMap<(u8, u8), [u8; 3]>,

    pub house_color_map: HouseColorMap,

    pub lighting_grid: CellLightGrid,

    pub csf: Option<crate::assets::csf_file::CsfFile>,

    pub fnt_file: Option<crate::assets::fnt_file::FntFile>,
}

pub struct MapLoadResult {
    pub(crate) pending_atlases: Option<super::init_helpers::PresentationAtlasJob>,
    pub(crate) scenario: ScenarioLoadInputs,
    pub(crate) presentation: PresentationLoadAssets,

    pub asset_manager: Option<AssetManager>,
}

pub(crate) struct MapLoadInitial {
    map_data: MapFile,
    map_source: LoadedMapSource,

    mapgen_rng_continuation: Option<crate::rng_continuation::MapGenRngContinuation>,

    retained_process_mapgen: Option<crate::rng_continuation::MapGenRngContinuation>,

    retained_campaign_special_flags: Option<crate::map::basic::SpecialFlagsSection>,
    pub(super) supplied_tiberium: Option<crate::sim::scenario_session::TiberiumFlags>,

    retained_local_variables: Option<crate::sim::trigger_runtime::RetainedLocalVariables>,

    generated_construction_trace: Option<crate::map::rmg::RmgConstructionTrace>,

    generated_rules: Option<PreparedScenarioRules>,
}

struct PreparedScenarioRules {
    native: crate::rules::process_owner::NativeScenarioRulesLoad,
    team_ai_registry: crate::rules::team_ai_ini::TeamAiIniRegistry,
    rules_at_ai_read: Option<RuleSet>,
}

type ScenarioRulesParts = (
    RuleSet,
    crate::rules::team_ai_ini::TeamAiIniRegistry,
    Option<RuleSet>,
    crate::rules::ini_parser::IniFile,
    crate::rules::process_owner::NativeScenarioRulesReceipt,
    crate::rules::ini_parser::IniFile,
);

impl PreparedScenarioRules {
    fn into_parts(self) -> ScenarioRulesParts {
        let (rules, processed_ini, art, receipt) = self.native.into_parts();
        (
            rules,
            self.team_ai_registry,
            self.rules_at_ai_read,
            art,
            receipt,
            processed_ini,
        )
    }
}

fn prepare_scenario_rules(
    owner: &mut crate::rules::process_owner::NativeRulesProcessOwner,
    assets: &mut AssetManager,
    prefix: crate::rules::process_owner::NativeScenarioRulesPrefix<'_>,
    map_ini: &crate::rules::ini_parser::IniFile,
    tmcj4f: Option<&crate::rules::ini_parser::IniFile>,
    rule_policy: RulePolicy,
    ai_file: crate::rules::retail_sources::AiFile,
) -> Result<PreparedScenarioRules> {
    if ai_file == crate::rules::retail_sources::AiFile::Original {
        log::info!("Network match AI file: the original game's; it seats no computer");
    }
    let (native, team_ai_registry, rules_at_ai_read) = if let Some(tmcj4f) = tmcj4f {
        let after_map = |rules_at_read| {
            (
                crate::rules::team_ai_ini::TeamAiIniRegistry::load_for_match(
                    assets,
                    map_ini,
                    rule_policy,
                    ai_file,
                ),
                rules_at_read,
            )
        };
        let (loaded, (ai, rules_at_read)) = owner
            .load_scenario_with_post_map(prefix, map_ini, tmcj4f, after_map)
            .map_err(|error| anyhow::anyhow!("failed native scenario rules rebuild: {error}"))?;
        (loaded, ai.map_err(anyhow::Error::msg)?, Some(rules_at_read))
    } else {
        let loaded = owner
            .load_scenario(prefix, map_ini)
            .map_err(|error| anyhow::anyhow!("failed native scenario rules rebuild: {error}"))?;
        let ai = crate::rules::team_ai_ini::TeamAiIniRegistry::load_for_match(
            assets,
            map_ini,
            rule_policy,
            ai_file,
        )
        .map_err(anyhow::Error::msg)?;
        (loaded, ai, None)
    };
    Ok(PreparedScenarioRules {
        native,
        team_ai_registry,
        rules_at_ai_read,
    })
}

impl MapLoadInitial {
    pub(super) fn has_generated_rules(&self) -> bool {
        self.generated_rules.is_some()
    }

    pub(super) fn retain_process_state(
        &mut self,
        retention: &mut crate::app::shell_random_map::RandomMapGenerationRetention,
        mut resident: Option<&mut crate::sim::world::Simulation>,
        topology: crate::sim::scenario_session::ExecutionTopology,
    ) {
        let offline_history = resident.as_deref().filter(|_| !topology.is_lockstep());
        self.retained_campaign_special_flags =
            offline_history.map(crate::sim::world::Simulation::retained_campaign_special_flags);
        self.retained_local_variables = offline_history
            .map(crate::sim::world::Simulation::retain_local_variables_for_fresh_load);
        if let Some(generated) = self.mapgen_rng_continuation.take() {
            retention.publish_mapgen_continuation(resident.as_deref_mut(), generated);
            self.mapgen_rng_continuation =
                retention.snapshot_mapgen_continuation_for_fresh_load(resident.as_deref());
        } else {
            self.retained_process_mapgen =
                retention.snapshot_mapgen_continuation_for_fresh_load(resident.as_deref());
        }
    }

    pub(crate) fn theater_name(&self) -> &str {
        &self.map_data.header.theater
    }

    pub(crate) fn map_data(&self) -> &MapFile {
        &self.map_data
    }

    pub(crate) fn with_mod_additions(
        mut self,
        additions: &crate::app::mod_additions::MapAdditions,
    ) -> Result<Self> {
        if matches!(self.map_source, LoadedMapSource::Generated { .. }) {
            return Ok(self);
        }
        log::info!("The mod adds to the map: {}", additions.names().join(", "));
        self.map_data = self.map_data.with_additions(additions.files())?;
        Ok(self)
    }

    pub(crate) fn map_source(&self) -> &LoadedMapSource {
        &self.map_source
    }

    #[cfg(test)]
    pub(crate) fn from_test_map_source(map_data: MapFile, map_source: LoadedMapSource) -> Self {
        Self {
            map_data,
            map_source,
            mapgen_rng_continuation: None,
            retained_process_mapgen: None,
            retained_campaign_special_flags: None,
            supplied_tiberium: None,
            retained_local_variables: None,
            generated_construction_trace: None,
            generated_rules: None,
        }
    }
}

fn validate_fresh_transport_before_effects(
    materialization: FreshMapMaterialization,
    has_mapgen_continuation: bool,
    has_construction_journal: bool,
) -> anyhow::Result<()> {
    match materialization {
        FreshMapMaterialization::Authored => {
            if has_mapgen_continuation || has_construction_journal {
                anyhow::bail!(
                    "authored fresh source carried generated continuation or construction transport"
                );
            }
        }
        FreshMapMaterialization::AcceptedGenerated => {
            if !has_mapgen_continuation {
                anyhow::bail!("accepted generated fresh source has no MapGen continuation");
            }
        }
    }
    Ok(())
}

fn construction_trace_after_fill(
    materialization: FreshMapMaterialization,
    trace: Option<&crate::map::rmg::RmgConstructionTrace>,
) -> anyhow::Result<Option<&crate::map::rmg::RmgConstructionTrace>> {
    match materialization {
        FreshMapMaterialization::Authored => Ok(None),
        FreshMapMaterialization::AcceptedGenerated => trace.map(Some).ok_or_else(|| {
            anyhow::anyhow!(
                "accepted generated materialization has no required construction journal"
            )
        }),
    }
}

#[cfg(all(test, tests_app))]
mod match_theater_tests {
    use super::*;

    #[test]
    fn a_network_match_reads_the_original_terrain_unless_its_map_names_another_tile() {
        use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};
        let dir = theater::terrain_test_install("match-theater");
        let mut assets = AssetManager::new(dir.path(), MediaArchiveMode::STOCK_DIGITAL).unwrap();
        let map_naming = |tiles: &[i32]| {
            let mut map = crate::map::rmg::emit::empty_map_file(&Default::default(), 16, 16);
            map.header.theater = "SNOW".to_owned();
            map.cells = tiles
                .iter()
                .map(|&tile_index| crate::map::map_file::MapCell {
                    rx: 1,
                    ry: 1,
                    tile_index,
                    sub_tile: 0,
                    z: 0,
                    legacy_ice_byte: 0,
                })
                .collect();
            map
        };

        let original_tiles = [0, theater::NO_TILE, i32::from(u16::MAX)];
        let original = theater::load_match_theater(&mut assets, &map_naming(&original_tiles), true)
            .unwrap()
            .unwrap();
        assert!(assets.names_pinned());
        assert!(!original.lookup.is_morphable(0));

        let skirmish = theater::load_match_theater(&mut assets, &map_naming(&[0]), false)
            .unwrap()
            .unwrap();
        assert!(!assets.names_pinned());
        assert!(skirmish.lookup.is_morphable(0));

        let folder = theater::load_match_theater(&mut assets, &map_naming(&[0, 1]), true)
            .unwrap()
            .unwrap();
        assert!(!assets.names_pinned());
        assert!(folder.lookup.is_morphable(0));
    }
}

#[cfg(all(test, tests_app))]
mod fresh_transport_tests {
    use super::*;

    fn map_with_locals(variables: &str) -> MapFile {
        let mut map =
            crate::map::rmg::emit::empty_map_file(&crate::map::rmg::RmgOptions::default(), 16, 16);
        map.local_variables = crate::map::variable_names::parse_local_variables(
            &IniFile::from_str(&format!("[VariableNames]\n{variables}")),
        );
        map
    }

    fn load_after_local_history(
        mode: crate::sim::scenario_session::ScenarioGameMode,
        variables: &str,
        map: MapFile,
        source: LoadedMapSource,
    ) -> Simulation {
        let mut resident = Simulation::new();
        resident.initialize_trigger_definitions(
            &map_with_locals(variables),
            &Default::default(),
            None,
            None,
            None,
        );
        let before = resident.state_hash();
        let mut initial = MapLoadInitial::from_test_map_source(map, source);
        initial.retain_process_state(
            &mut Default::default(),
            Some(&mut resident),
            mode.execution_topology(),
        );
        assert_eq!(resident.state_hash(), before, "preparation is read-only");
        let mut staged = Simulation::new();
        if let Some(prior) = initial.retained_local_variables {
            staged.inherit_local_variables_for_fresh_load(prior);
        }
        staged.initialize_trigger_definitions(
            &initial.map_data,
            &Default::default(),
            None,
            None,
            None,
        );
        staged
    }

    #[test]
    fn online_generated_start_agrees_after_different_local_histories() {
        let load = |prior| {
            load_after_local_history(
                crate::sim::scenario_session::ScenarioGameMode::Jol,
                prior,
                map_with_locals(""),
                LoadedMapSource::Generated {
                    seed_name: "RandMap.Sed".into(),
                    seed_source: None,
                },
            )
        };
        assert_eq!(load("7=Previous,1\n").state_hash(), load("").state_hash());
    }

    #[test]
    fn lan_authored_start_uses_the_maps_local_assignments_only() {
        let load = |prior| {
            load_after_local_history(
                crate::sim::scenario_session::ScenarioGameMode::Lan,
                prior,
                map_with_locals("7=Unassigned\n8=Cleared,0\n9=Set,1\n"),
                LoadedMapSource::Loose {
                    cache_lease: Default::default(),
                    path: PathBuf::from("LOCAL.MAP"),
                    payload_len: 1,
                    source_sha256: crate::util::sha256::sha256_hex(b"local assignments"),
                },
            )
        };
        let after_history = load("7=Previous,1\n8=Previous,1\n");
        let cold = load("");
        assert_eq!(after_history.state_hash(), cold.state_hash());
        assert!(!after_history.trigger_runtime().local_variable_is_set(7));
        assert!(!after_history.trigger_runtime().local_variable_is_set(8));
        assert!(after_history.trigger_runtime().local_variable_is_set(9));
    }

    #[test]
    fn fresh_campaign_ore_flags_use_local_history_only_in_offline_play() {
        use crate::sim::scenario_session::{ExecutionTopology, ScenarioDescriptor};

        let launch_flags = |topology, prior_growth, map_growth| {
            let mut resident = Simulation::from_descriptor(&ScenarioDescriptor {
                tiberium_grows_flag: prior_growth,
                tiberium_spreads_flag: true,
                ..Default::default()
            });
            let mut map = map_with_locals("");
            map.special_flags.tiberium_grows = map_growth;
            let mut load = MapLoadInitial::from_test_map_source(
                map,
                LoadedMapSource::Loose {
                    cache_lease: Default::default(),
                    path: PathBuf::from("CAMPAIGN.MAP"),
                    payload_len: 1,
                    source_sha256: crate::util::sha256::sha256_hex(b"campaign flags"),
                },
            );
            load.retain_process_state(&mut Default::default(), Some(&mut resident), topology);
            load.map_data
                .special_flags
                .resolve_campaign_defaults(load.retained_campaign_special_flags.as_ref());
            load.map_data.special_flags.tiberium_grows
        };
        let lockstep = ExecutionTopology::LockstepNetwork;
        assert_eq!(
            launch_flags(lockstep, true, None),
            launch_flags(lockstep, false, None)
        );
        assert_eq!(launch_flags(lockstep, true, None), Some(false));
        assert_eq!(launch_flags(lockstep, false, Some(true)), Some(true));
        assert_eq!(
            launch_flags(ExecutionTopology::LocalOffline, true, None),
            Some(true)
        );
    }

    #[test]
    fn retained_start_metadata_uses_the_declared_map_capacity() {
        let mut source = String::from(
            "[Basic]\nMaxPlayers=30\n[Map]\nSize=0,0,64,64\nLocalSize=0,0,64,64\n[Waypoints]\n",
        );
        for index in 0..30 {
            source.push_str(&format!("{index}={}\n", 30030 + index));
        }

        source.push_str("[IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n");
        let map = MapFile::from_bytes(source.as_bytes()).unwrap();
        let starts = scenario_start_waypoints_for_load(&map, None);
        assert_eq!(starts.len(), 30);
        assert_eq!(starts[&29], (map.waypoints[&29].rx, map.waypoints[&29].ry));
        let ordinary =
            MapFile::from_bytes(source.replace("MaxPlayers=30\n", "").as_bytes()).unwrap();
        assert_eq!(scenario_start_waypoints_for_load(&ordinary, None).len(), 8);
    }

    #[test]
    fn fresh_load_retains_local_values_without_mutating_the_outgoing_world() {
        use crate::sim::scenario_session::ScenarioGameMode;
        for mode in [ScenarioGameMode::Campaign, ScenarioGameMode::Skirmish] {
            let staged = load_after_local_history(
                mode,
                "7=Prior,1\n8=ClearLater,1\n",
                map_with_locals("7=Renamed\n8=Explicit,0\n"),
                LoadedMapSource::Loose {
                    cache_lease: Default::default(),
                    path: PathBuf::from("LOCAL.MAP"),
                    payload_len: 1,
                    source_sha256: crate::util::sha256::sha256_hex(b"local retention control"),
                },
            );
            assert!(staged.trigger_runtime().local_variable_is_set(7));
            assert!(!staged.trigger_runtime().local_variable_is_set(8));
        }
    }

    #[test]
    fn generated_missing_journal_stays_generated_until_its_post_fill_error() {
        validate_fresh_transport_before_effects(
            FreshMapMaterialization::AcceptedGenerated,
            true,
            false,
        )
        .expect("missing journal is not an authored-classification signal");
        let err = construction_trace_after_fill(FreshMapMaterialization::AcceptedGenerated, None)
            .unwrap_err();
        assert!(format!("{err:#}").contains("no required construction journal"));
    }

    #[test]
    fn source_materialization_rejects_crossed_generated_transport_before_effects() {
        assert!(
            validate_fresh_transport_before_effects(
                FreshMapMaterialization::Authored,
                true,
                false,
            )
            .is_err()
        );
        assert!(
            validate_fresh_transport_before_effects(
                FreshMapMaterialization::Authored,
                false,
                true,
            )
            .is_err()
        );
        assert!(
            validate_fresh_transport_before_effects(
                FreshMapMaterialization::AcceptedGenerated,
                false,
                true,
            )
            .is_err()
        );
    }
}

pub(super) fn install_startup_session_mode(
    simulation: &mut crate::sim::world::Simulation,
    startup: &LoadingStartup,
) {
    if startup.authored_campaign().is_none() {
        simulation.install_session_admission(
            startup.session_mode(),
            startup.launch_session().map(|launch| launch.mode.class),
            startup.match_spec().rules(),
        );
    }
    if let LoadingStartup::Replay { launch, .. } = startup
        && let Some(network) = launch.network_start()
    {
        network.install(simulation);
    }
}

pub(crate) fn scenario_start_waypoints_for_load(
    map_data: &MapFile,
    projection: Option<&StockOfflinePrefixProjection>,
) -> BTreeMap<u32, (u16, u16)> {
    let active_waypoints = projection
        .map(StockOfflinePrefixProjection::active_scenario_waypoints)
        .unwrap_or(&map_data.waypoints);
    waypoints::multiplayer_start_waypoints_for_capacity(
        active_waypoints,
        waypoints::skirmish_player_capacity(&map_data.ini),
    )
    .into_iter()
    .map(|waypoint| (waypoint.index, (waypoint.rx, waypoint.ry)))
    .collect()
}

#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct RandomMapEntityProjection {
    owner: String,
    type_id: String,
    health: i32,
    cell: (u16, u16),
    facing: u8,
    category: crate::map::entities::EntityCategory,
    sub_cell: u8,
    veterancy: Option<i32>,
    high: bool,
    mission: Option<crate::rules::mission_data::MissionType>,
    recruitable: (bool, bool),
    follows: Option<i32>,
    structure_columns: crate::map::entities::StructureColumns,
}

#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct RandomMapProjection {
    source_seed: String,
    pub(crate) header: (String, String, i32, u32, u32, u32, u32, u32, u32),
    cells: Vec<(u16, u16, i32, u8, u8)>,
    entities: Vec<RandomMapEntityProjection>,
    overlays: Vec<(u16, u16, u8, u8, u8)>,
    smudges: Vec<(String, u16, u16)>,
    terrain_objects: Vec<(String, u16, u16)>,
    waypoints: Vec<(u32, u16, u16)>,
    ini_content_hash: u64,
}

#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct RandomMapStartupCrateProjection {
    pub(crate) crates_enabled: bool,
    pub(crate) minimum: i32,
    pub(crate) maximum: i32,
    pub(crate) regen_bits: u64,
    pub(crate) wood_name: Option<String>,
    pub(crate) common_name: Option<String>,
    pub(crate) water_name: Option<String>,
    pub(crate) wood_id: Option<u8>,
    pub(crate) common_id: Option<u8>,
    pub(crate) water_id: Option<u8>,
    pub(crate) presented: Vec<(u16, u16, u8, u8)>,
    pub(crate) body_frame: u8,
}

#[cfg(test)]
type StartupCrateSlot = (
    usize,
    crate::sim::crates::CrateSlot,
    Option<(u8, u8)>,
    Option<u8>,
);

#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct RandomMapLaunchSnapshot {
    pub(crate) map: RandomMapProjection,
    pub(crate) trace: crate::map::rmg::RmgConstructionTrace,
    pub(crate) emitted_constructor_words: Vec<(usize, u16)>,
    pub(crate) installed_constructor_words: Vec<(usize, u16, u16)>,
    pub(crate) scenario_after_trace: crate::sim::rng::SimRngLogicalState,
    pub(crate) mapgen_continuation: crate::sim::rng::SimRngLogicalState,
    pub(crate) final_rng: crate::sim::world::SimulationRngState,
    pub(crate) post_map_output: crate::sim::scenario_post_map::ScenarioPostMapOutput,
    pub(crate) startup_crate_slots: Vec<StartupCrateSlot>,
    pub(crate) startup_crate: RandomMapStartupCrateProjection,
}

#[cfg(test)]
impl MapLoadInitial {

    pub(crate) fn into_random_map_launch_snapshot(
        self,
        asset_manager: &mut AssetManager,
        fresh_scenario_context: FreshScenarioLoadContextDescriptor,
    ) -> RandomMapLaunchSnapshot {
        let MapLoadInitial {
            map_data,
            map_source,
            mapgen_rng_continuation,
            retained_process_mapgen: _,
            retained_campaign_special_flags: _,
            supplied_tiberium,
            retained_local_variables: _,
            generated_construction_trace,
            generated_rules,
        } = self;
        assert_eq!(fresh_scenario_context.physical_source(), &map_source);
        assert_eq!(
            fresh_scenario_context.signed_new_ini_format(),
            map_data.basic.new_ini_format.unwrap_or(0)
        );
        assert_eq!(
            fresh_scenario_context.materialization(),
            FreshMapMaterialization::AcceptedGenerated
        );
        let fresh_parts = fresh_scenario_context.into_stock_offline_parts();
        let match_seed = fresh_parts.match_seed;
        let match_launch_descriptor = fresh_parts.launch;
        let scenario_prefix_plan = fresh_parts.scenario_prefix;
        let source_seed = match &map_source {
            LoadedMapSource::Generated { seed_name, .. } => seed_name.clone(),
            other => panic!("random-map lifecycle fixture loaded {other:?}"),
        };
        let mut waypoints: Vec<_> = map_data
            .waypoints
            .iter()
            .map(|(&index, waypoint)| (index, waypoint.rx, waypoint.ry))
            .collect();
        waypoints.sort_unstable();
        let raw_overlay_data = map_data
            .overlay_data_pack()
            .expect("generated projection must precede authored pack consumption");
        let map = RandomMapProjection {
            source_seed,
            header: (
                map_data.header.theater.clone(),
                map_data.header.fill.clone(),
                map_data.header.level,
                map_data.header.width,
                map_data.header.height,
                map_data.header.local_left,
                map_data.header.local_top,
                map_data.header.local_width,
                map_data.header.local_height,
            ),
            cells: map_data
                .cells
                .iter()
                .map(|cell| (cell.rx, cell.ry, cell.tile_index, cell.sub_tile, cell.z))
                .collect(),
            entities: map_data
                .entities
                .iter()
                .map(|entity| RandomMapEntityProjection {
                    owner: entity.owner.clone(),
                    type_id: entity.type_id.clone(),
                    health: entity.health,
                    cell: (entity.cell_x, entity.cell_y),
                    facing: entity.facing,
                    category: entity.category,
                    sub_cell: entity.sub_cell,
                    veterancy: entity.veterancy,
                    high: entity.high,
                    mission: entity.mission,
                    recruitable: (entity.recruitable_a, entity.recruitable_b),
                    follows: entity.follows,
                    structure_columns: entity.structure_columns.clone(),
                })
                .collect(),
            overlays: map_data
                .overlays
                .iter()
                .map(|overlay| {
                    (
                        overlay.rx,
                        overlay.ry,
                        overlay.overlay_id,
                        overlay.frame,
                        raw_overlay_data.byte_at(overlay.rx, overlay.ry),
                    )
                })
                .collect(),
            smudges: map_data
                .smudges
                .iter()
                .map(|smudge| (smudge.type_name.clone(), smudge.rx, smudge.ry))
                .collect(),
            terrain_objects: map_data
                .terrain_objects
                .iter()
                .map(|object| (object.name.clone(), object.rx, object.ry))
                .collect(),
            waypoints,
            ini_content_hash: map_data.ini.content_hash(),
        };
        let trace = generated_construction_trace
            .expect("random-map initial receipt carries a construction trace");
        let mut bootstrap_rng = ScenarioBootstrapRng::new(match_seed);
        bootstrap_rng.install_process_mapgen_continuation(
            mapgen_rng_continuation.expect("random-map initial receipt carries MapGen"),
        );

        let theater_result = theater::load_scenario_theater(
            asset_manager,
            &map_data.header.theater,
            &map_data.ini,
            false,
        )
        .expect("generated fixture theater");
        let (mut rules, _, art_ini, native_rules_receipt) = generated_rules
            .expect("generated-map receipt includes its early Full_Init Rules")
            .native
            .into_parts();
        rules.install_art_data(ArtRegistry::from_ini(&art_ini));

        let bound_scenario_prefix = scenario_prefix_plan
            .bind_native_rules_receipt(native_rules_receipt, &match_launch_descriptor, &rules)
            .expect("generated fixture launch Countries");
        let pixel_conversion_bounds =
            crate::util::pixel_conversion::PixelConversionBounds::default();
        let native_start_bounds =
            crate::sim::scenario_bootstrap::NativeStartBounds::from_map_header(&map_data.header)
                .expect("map Size produces a fresh cell array");
        let scenario_cell_extent = native_start_bounds.min_rx + native_start_bounds.width;
        let lighting_profiles = lighting::parse_lighting_profiles(&map_data.ini);
        let rule_policy = RulePolicy::stock_multiplayer();
        let scenario_descriptor = crate::sim::scenario_session::ScenarioDescriptor {
            seed: match_seed,
            map_name: match_launch_descriptor
                .session()
                .selected_map_file
                .clone()
                .or_else(|| map_data.basic.name.clone())
                .unwrap_or_default(),
            theater: map_data.header.theater.clone(),
            rule_policy,
            free_radar: map_data.basic.free_radar.unwrap_or(false),
            ignore_global_ai_triggers: map_data.basic.ignore_global_ai_triggers.unwrap_or(false),
            timer_inherit: map_data.basic.timer_inherit.unwrap_or(false),
            carry_over_money: map_data.basic.carry_over_money,
            carry_over_cap: map_data.basic.carry_over_cap,
            train_crate: map_data.basic.train_crate.unwrap_or(false),
            truck_crate: map_data.basic.truck_crate.unwrap_or(false),
            ice_growth_enabled: map_data.basic.ice_growth_enabled,
            vein_growth_enabled: map_data.basic.vein_growth_enabled,

            map_width: scenario_cell_extent,
            map_height: scenario_cell_extent,
            mp_start_waypoints: scenario_start_waypoints_for_load(
                &map_data,
                Some(bound_scenario_prefix.projection()),
            ),
            pixel_conversion_bounds,
            lighting: crate::sim::scenario_session::ScenarioLightingState::from_map(
                &lighting_profiles,
            ),
            ..Default::default()
        }
        .with_authored_special_flags(
            &map_data.special_flags,
            match_launch_descriptor.session().options.harvester_truce,
            crate::sim::scenario_session::ScenarioGameMode::Skirmish,
            supplied_tiberium,
        );
        let (mut simulation, scenario_prefix_projection) = bootstrap_rng
            .into_stock_offline_staged_simulation(&scenario_descriptor, bound_scenario_prefix)
            .expect("matching stock-offline Scenario prefix");
        let mapgen_continuation = simulation.rng_state().mapgen;
        let mut selector_cache =
            crate::map::tile_variant_selector::TileVariantSelectorCache::default();
        let (mut scenario_fill_rng, variant_main_rng) = simulation.terrain_load_draws();
        let mut scenario_fill_ranged =
            |low, high| scenario_fill_rng.next_range_u32_inclusive(low, high);
        let mut variant_draw = move || variant_main_rng.next_u32();
        let mut variant_selector = selector_cache.begin_load(&mut variant_draw);
        let mut resolved_terrain =
            ResolvedTerrainGrid::build_with_variant_selector_and_shared_dummy(
                &map_data,
                theater_result.as_ref(),
                Some(asset_manager),
                Some(&rules.terrain_rules),
                Some(rules.overlay_registry()),
                Some(&rules.terrain_object_types),
                true,
                rules.general.cliff_back_impassability,
                &mut scenario_fill_ranged,
                &mut variant_selector,
                crate::map::resolved_terrain::SharedCellDummy::fresh(),
                crate::map::resolved_terrain::OverlayLoadSource::GeneratedMaterialized,
                pixel_conversion_bounds,
            );
        let theater_ext = theater_result.as_ref().map_or_else(
            || theater_ext_for(&map_data.header.theater),
            |td| td.extension,
        );
        let scheduler_roots = scheduler_anim_roots(&rules, resolved_terrain.tile_animations());
        rules.bind_scheduler_anim_assets(
            &scheduler_roots,
            asset_manager,
            theater_ext,
            &map_data.header.theater,
        );

        let tolerant_roots = crate::rules::effect_asset_catalog::tolerant_anim_class_roots(&rules);
        let unbound_explosion_roots = rules.bind_anim_class_assets(
            &tolerant_roots,
            asset_manager,
            theater_ext,
            &map_data.header.theater,
        );
        crate::rules::effect_asset_catalog::log_unbound_combat_explosion_roots(
            unbound_explosion_roots,
        );
        rules.bind_anim_class_assets(
            &crate::map::actions::trigger_anim_class_roots(&rules, &map_data.actions),
            asset_manager,
            theater_ext,
            &map_data.header.theater,
        );
        rules.bind_effect_assets(asset_manager, theater_ext, &map_data.header.theater);
        rules.bind_building_buildup_assets(asset_manager, &map_data.header.theater);
        rules.bind_building_rubble_assets(asset_manager, theater_ext, &map_data.header.theater);
        rules.bind_terrain_assets(
            asset_manager,
            theater_ext,
            crate::rules::terrain_asset_catalog::TerrainAssetLoadPhase::Fresh,
        );
        drop(variant_draw);

        simulation
            .construct_native_map_tubes(&map_data.ini)
            .expect("native [Tubes] construction");
        simulation.construct_post_load_particle_system_id(&rules);
        let table = simulation
            .replay_staged_generated_construction_trace(&trace)
            .expect("valid generated construction trace");
        let emitted_constructor_words = trace
            .events
            .iter()
            .filter_map(|event| match &event.outcome {
                crate::map::rmg::RmgConstructionOutcome::Discarded => None,
                crate::map::rmg::RmgConstructionOutcome::Emitted { entity_index, .. } => Some((
                    *entity_index,
                    table
                        .entry(*entity_index)
                        .expect("emitted trace row has an exact binding")
                        .techno_ctor_random_word,
                )),
            })
            .collect();
        let scenario_after_trace = simulation.rng_state().scenario;

        let overlay_grid =
            generated_overlay_grid(&map_data, &mut resolved_terrain, rules.overlay_registry())
                .expect("random-map snapshot precedes authored pack consumption");
        let house_roster =
            houses::parse_house_roster(&map_data.ini, &rules.color_schemes, Some(&rules));
        let bridge_destroyability_mode =
            crate::map::basic::BridgeDestroyabilityMode::SkirmishOrMultiplayer {
                bridge_destruction: match_launch_descriptor
                    .session()
                    .options
                    .bridges_destroyable,
            };
        assert_eq!(
            (resolved_terrain.width(), resolved_terrain.height()),
            (scenario_cell_extent, scenario_cell_extent),
            "Fill allocates the extent the descriptor announced"
        );
        crate::sim::runtime::populate_staged_generated_scenario(
            &mut simulation,
            &map_data,
            &resolved_terrain,
            &map_data.header.theater,
            &rules,
            overlay_grid,
            bridge_destroyability_mode,
            &scenario_descriptor,
            &table,
            |simulation| {
                initialize_skirmish_launch_houses(
                    simulation,
                    &house_roster,
                    &rules,
                    &match_launch_descriptor,
                );
            },
        )
        .expect("production generated-map construction funnel");
        let installed_constructor_words = map_data
            .entities
            .iter()
            .enumerate()
            .map(|(entity_index, map_entity)| {
                let expected = table
                    .entry(entity_index)
                    .expect("generated map entity has an exact constructor binding")
                    .techno_ctor_random_word;
                let actual = simulation
                    .entities()
                    .values()
                    .find(|entity| {
                        entity.position.rx() == map_entity.cell_x
                            && entity.position.ry() == map_entity.cell_y
                            && simulation
                                .interner()
                                .resolve(entity.type_ref())
                                .eq_ignore_ascii_case(&map_entity.type_id)
                    })
                    .expect("generated map entity reached Simulation")
                    .techno_ctor_random_word();
                (entity_index, expected, actual)
            })
            .collect();
        simulation.intern_rule_type_ids(&rules);
        simulation.resolve_type_handles(&rules);
        let _ = apply_pre_fill_scenario_prefix_launch_session(
            &mut simulation,
            &map_data,
            &house_roster,
            &rules,
            &resolved_terrain,
            &match_launch_descriptor,
            &scenario_prefix_projection,
        );
        let post_map_output = crate::sim::runtime::finalize_constructed_scenario(
            &mut simulation,
            &map_data,
            &rules,
            &house_roster,
            rule_policy,
            Some(&match_launch_descriptor),
            None,
        )
        .expect("generated scenario post-map initialization");
        let crate_name_id =
            |name: Option<&str>| name.and_then(|name| rules.overlay_registry().id_for_name(name));
        let mut presented = Vec::new();
        connect_startup_crate_overlays(&mut presented, &simulation);
        let startup_crate = RandomMapStartupCrateProjection {
            crates_enabled: simulation.session().game_options().crates,
            minimum: rules.crate_rules.minimum,
            maximum: rules.crate_rules.maximum,
            regen_bits: rules.crate_rules.regen.bits(),
            wood_id: crate_name_id(rules.crate_rules.wood_crate_img.as_deref()),
            common_id: crate_name_id(rules.crate_rules.crate_img.as_deref()),
            water_id: crate_name_id(rules.crate_rules.water_crate_img.as_deref()),
            wood_name: rules.crate_rules.wood_crate_img.clone(),
            common_name: rules.crate_rules.crate_img.clone(),
            water_name: rules.crate_rules.water_crate_img.clone(),
            presented: presented
                .into_iter()
                .map(|entry| (entry.rx, entry.ry, entry.overlay_id, entry.frame))
                .collect(),
            body_frame: crate::render::overlay_atlas::CRATE_BODY_FRAME,
        };
        let startup_crate_slots = simulation
            .crate_authority()
            .slots()
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, slot)| !slot.is_empty())
            .map(|(index, slot)| {
                let cell = u16::try_from(slot.cell_x)
                    .ok()
                    .zip(u16::try_from(slot.cell_y).ok());
                let live_overlay = cell.and_then(|(rx, ry)| {
                    let cell = simulation.overlay_grid()?.cell(rx, ry);
                    Some((cell.overlay_id?, cell.overlay_data))
                });
                let slope = cell.and_then(|(rx, ry)| {
                    Some(simulation.resolved_terrain()?.cell(rx, ry)?.slope_type)
                });
                (index, slot, live_overlay, slope)
            })
            .collect();
        let final_rng = simulation.rng_state();
        RandomMapLaunchSnapshot {
            map,
            trace,
            emitted_constructor_words,
            installed_constructor_words,
            scenario_after_trace,
            mapgen_continuation,
            final_rng,
            post_map_output,
            startup_crate_slots,
            startup_crate,
        }
    }
}

pub(crate) fn load_csf(
    asset_manager: &AssetManager,
) -> anyhow::Result<crate::assets::csf_file::CsfFile> {
    let (mut csf, supplements) =
        crate::assets::csf_file::CsfFile::load_active(asset_manager.ships_ares(), |name| {
            asset_manager.get_ref(name)
        })
        .map_err(

            |err| match err {
                crate::assets::error::AssetError::AssetNotFound { .. } => {
                    anyhow::anyhow!(crate::i18n::tr("JIM:CsfMissing"))
                }
                err => anyhow::anyhow!(crate::i18n::tr_fill(
                    "JIM:CsfUnreadable",
                    &[("error", &format!("{err:#}"))],
                )),
            },
        )?;
    log::info!(
        "Loaded CSF string table: {}; supplements={supplements:?}",
        crate::assets::csf_file::CsfFile::active_csf_name()
    );
    crate::i18n::apply(&mut csf);
    Ok(csf)
}

pub use crate::map::scenario_menu::MapMenuEntry;

fn generated_full_init_ini(
    settings: &crate::map::rmg::RmgSettings,
    options: &crate::map::rmg::RmgOptions,
    owner: &crate::rules::process_owner::NativeRulesProcessOwner,
) -> Result<crate::rules::ini_parser::IniFile> {
    use crate::rules::ini_parser::{IniFile, IniSection};
    let first_country = owner
        .multiplayer_countries()
        .next()
        .map(|(id, _)| id)
        .ok_or_else(|| anyhow::anyhow!("RMG Full_Init requires the current first Country"))?;
    let geometry = crate::map::rmg::MapGeometry::from_options(options);
    let (width, height) = geometry.map_size();
    let [left, top, local_width, local_height] = geometry.local_size();
    let mut map = IniSection::new("Map".into());
    map.set(
        "Theater",
        crate::map::rmg::emit::theater_name(options.theater),
    );
    map.set("Size", &format!("0,0,{width},{height}"));
    map.set(
        "LocalSize",
        &format!("{left},{top},{local_width},{local_height}"),
    );
    map.set("Level", "4");
    let mut ini = IniFile::from_sections([map]);
    let mut country = IniSection::new(first_country.to_owned());
    country.set("TechLevel", "0");
    ini.merge(&IniFile::from_sections([country]));
    let mut basic = IniSection::new("Basic".into());
    basic.set("Player", first_country);
    ini.merge(&IniFile::from_sections([basic]));
    if let Some(lighting) = settings.generated_lighting_ini(options) {
        ini.merge(&lighting);
    }
    Ok(ini)
}

pub(crate) fn load_map_initial_with_assets(
    ra2_dir: PathBuf,
    asset_manager: &mut AssetManager,
    mut native_rules: Option<&mut crate::rules::process_owner::NativeRulesProcessOwner>,
    resident: Option<&mut crate::sim::world::Simulation>,
    requested_map: Option<&str>,
    mode_rules_file: Option<&str>,
    full_init_entry_mode: crate::app::match_runtime::session::SessionMode,
    ai_file: crate::rules::retail_sources::AiFile,
    the_team_enabled: bool,
    launch_seed: Option<u32>,
    progress: &mut dyn crate::app::loading::pump::LoadingProgressSink,
) -> Result<MapLoadInitial> {
    if full_init_entry_mode.is_network() {
        native_rules
            .as_deref_mut()
            .ok_or_else(|| anyhow::anyhow!("network loading requires the Rules owner"))?
            .reset_for_network_match()
            .map_err(|error| anyhow::anyhow!("reset network Rules: {error}"))?;
    }

    let quickplay_map: Option<String> = std::env::var("RA2_QUICKPLAY")
        .ok()
        .filter(|v| v.ends_with(".map") || v.ends_with(".mpr") || v.ends_with(".mmx"));

    let quickplay_seed: Option<String> = std::env::var("RA2_QUICKPLAY")
        .ok()
        .filter(|v| crate::map::rmg::is_seed_selection(v));

    let seed_selection: Option<String> = requested_map
        .filter(|name| crate::map::rmg::is_seed_selection(name))
        .map(str::to_string)
        .or(quickplay_seed.filter(|_| requested_map.is_none()));
    if let Some(seed_name) = seed_selection.as_deref() {

        let ares = native_rules
            .as_deref()
            .is_some_and(|owner| owner.reads_ares_way());
        let mut settings = crate::map::rmg::RmgSettings::load(asset_manager);
        let mut options = crate::map::rmg::RmgOptions::default();

        if ares {
            options.urban_areas = settings.generate_urban_areas;
        }

        let seed_path = crate::map::source::random_map_dir(&ra2_dir).join(seed_name);
        let mut seed_source = None;
        match crate::util::file_system::read(&seed_path) {
            Ok(bytes) => {
                seed_source = Some(
                    crate::map::source::GeneratedSeedSource::from_consumed_bytes(seed_path, &bytes),
                );
                match crate::rules::ini_parser::IniFile::from_bytes(&bytes) {
                    Ok(ini) => options.apply_sed(&ini, ares),
                    Err(err) => {
                        log::warn!(
                            "random map: {seed_name} is not valid INI ({err}); using defaults"
                        )
                    }
                }
            }

            Err(err) => log::warn!("random map: cannot read {seed_name} ({err}); using defaults"),
        }
        options.normalize();

        let theater_name = crate::map::rmg::emit::theater_name(options.theater);

        let theater = crate::map::theater::load_theater_for_play(
            asset_manager,
            theater_name,
            full_init_entry_mode.is_network(),
        )
        .ok_or_else(|| anyhow::anyhow!("random map: theater {theater_name} unavailable"))?;

        let mode_rules =
            crate::rules::retail_sources::select_mode_ini(asset_manager, mode_rules_file)
                .map_err(anyhow::Error::msg)?;
        let owner = native_rules.as_deref_mut().ok_or_else(|| {
            anyhow::anyhow!("generated map requires the process-resident Rules owner")
        })?;
        if let Some(resident) = resident {
            resident.retire_scenario_started();
            if !full_init_entry_mode.is_network() {
                crate::app::process_assets::transfer_outgoing_simulation_rules(owner, resident)?;
            }
        }
        if owner.multiplayer_countries().next().is_none() {

            owner.read_multiplayer_country(&crate::rules::ini_parser::IniFile::empty(), -1);
            owner.refresh_multiplayer_country_bodies();
        }
        let synthetic_ini = generated_full_init_ini(&settings, &options, owner)?;
        let tmcj4f =
            select_tmcj4f_for_full_init(asset_manager, full_init_entry_mode, the_team_enabled)?;
        let generated_rules = prepare_scenario_rules(
            owner,
            asset_manager,
            crate::rules::process_owner::NativeScenarioRulesPrefix::RandomMap(mode_rules.as_ref()),
            &synthetic_ini,
            tmcj4f.as_ref(),
            full_init_entry_mode.stock_rule_policy(None),
            ai_file,
        )?;
        let terrain_rules = &generated_rules.native.rules().terrain_rules;
        let resolved = crate::map::rmg::build::ResolvedTheaterInputs::from_theater(
            &theater,
            terrain_rules,
            generated_rules.native.rules().overlay_registry(),
            generated_rules
                .native
                .rules()
                .general
                .cliff_back_impassability,
            &settings.extras,
        );

        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let blocks =
            crate::map::rmg::theater_blocks::TheaterTileBlocks::build(&theater.lookup, |name| {
                asset_manager.get_ref(name)
            });

        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let blocks = crate::map::rmg::theater_blocks::TheaterTileBlocks::build_shared(
            &theater.lookup,
            |name| asset_manager.get_shared(name),
        );
        if let Some(missing) =
            blocks.missing_cliff_tile(&theater.lookup, resolved.ids.cliffs.cliff_set)
        {
            return Err(anyhow::anyhow!("random map: {missing}"));
        }

        let processed = owner
            .saved_scenario_rules()
            .expect("completed RMG Rules remain owned");
        let tech_types = crate::map::rmg::tech_catalog::resolve(
            processed.neutral_tech_buildings(),
            owner.fixed_art(),
        );

        if options.wants_jim_catalog() {
            settings.jim_urban = crate::map::rmg::tech_catalog::resolve_jim_urban(
                generated_rules.native.rules(),
                owner.fixed_art(),
                &tech_types,
                &settings.extras,
                theater.extension,
                theater_name,
                options.seed_u16(),
                |file| asset_manager.contains(file),
            );
        }

        let urban_catalog;
        let launch_main;
        let main_draw;
        let objects = if ares {
            urban_catalog = crate::map::rmg::tech_catalog::resolve_ares_urban(
                &settings,
                processed,
                owner.fixed_art(),
            );
            launch_main = std::cell::RefCell::new(crate::sim::rng::SimRng::new(u64::from(
                launch_seed.unwrap_or_default(),
            )));
            main_draw = || launch_main.borrow_mut().next_u32();
            crate::map::rmg::build::GenerationObjects {
                tech_types: &tech_types,
                urban_areas: Some(crate::map::rmg::phases::urban_areas::UrbanInputs {
                    catalog: &urban_catalog,
                    main_draw: &main_draw,
                }),
                ares,
            }
        } else {
            crate::map::rmg::build::GenerationObjects::tech(&tech_types, ares)
        };
        let run =
            crate::map::rmg::build::generate_map(&options, &settings, &resolved, &blocks, &objects);
        let generated = run.map();
        log::info!(
            "Random map generated: theater={}, {}x{}, seed={}, players={}",
            generated.map_file.header.theater,
            generated.map_file.header.width,
            generated.map_file.header.height,
            options.seed,
            options.num_players
        );
        if generated.unfilled_start_slots > 0 {
            log::warn!(
                "Random map is short of spawns: {} start slot(s) could not be \
                 filled (seed={}, players={}); those players have no start position",
                generated.unfilled_start_slots,
                options.seed,
                options.num_players
            );
        }

        progress.milestone(8)?;
        let (mut generated, mapgen_rng_continuation) = run.into_parts();
        generated.map_file.ini = synthetic_ini;
        let generated_construction_trace = generated.construction_trace;
        return Ok(MapLoadInitial {
            map_data: generated.map_file,
            map_source: LoadedMapSource::Generated {
                seed_name: seed_name.to_string(),
                seed_source,
            },
            mapgen_rng_continuation: Some(mapgen_rng_continuation),
            retained_process_mapgen: None,
            retained_campaign_special_flags: None,
            supplied_tiberium: None,
            retained_local_variables: None,
            generated_construction_trace: Some(generated_construction_trace),
            generated_rules: Some(generated_rules),
        });
    }

    let loaded_map: LoadedMap =
        if let Some(map_name) = requested_map.filter(|m| !m.eq_ignore_ascii_case("auto")) {
            load_map_by_name_or_path_with_assets(&ra2_dir, map_name, asset_manager)?
        } else if let Some(ref map_name) = quickplay_map {
            load_map_by_name_or_path_with_assets(&ra2_dir, map_name, asset_manager)?
        } else if Path::new("testmap1.map").exists() {
            let bytes: Vec<u8> = crate::util::file_system::read("testmap1.map")?;
            log::info!("Loading default map: testmap1.map");
            LoadedMap {
                map: MapFile::from_bytes(&bytes)?,
                source: LoadedMapSource::Loose {
                    cache_lease: Default::default(),
                    path: PathBuf::from("testmap1.map"),
                    payload_len: bytes.len(),
                    source_sha256: crate::util::sha256::sha256_hex(&bytes),
                },
            }
        } else {
            let mmx_names: &[&str] = &[
                "Dustbowl.mmx",
                "Barrel.mmx",
                "GoldSt.mmx",
                "Kaliforn.mmx",
                "Hills.mmx",
                "Grinder.mmx",
                "Break.mmx",
                "Potomac.mmx",
                "Arena.mmx",
                "Lostlake.mmx",
                "Oceansid.mmx",
                "Pacific.mmx",
            ];
            try_load_mmx(&ra2_dir, mmx_names)?
        };
    let LoadedMap {
        map: map_data,
        source: map_source,
    } = loaded_map;
    log::info!(
        "Map loaded: title={:?}, theater={}, {}x{}, {} cells, {} entities",
        map_data.basic.name,
        map_data.header.theater,
        map_data.header.width,
        map_data.header.height,
        map_data.cells.len(),
        map_data.entities.len()
    );

    progress.milestone(8)?;

    Ok(MapLoadInitial {
        map_data,
        map_source,
        mapgen_rng_continuation: None,
        retained_process_mapgen: None,
        retained_campaign_special_flags: None,
        supplied_tiberium: None,
        retained_local_variables: None,
        generated_construction_trace: None,
        generated_rules: None,
    })
}

fn generated_overlay_grid(
    map_data: &MapFile,
    resolved_terrain: &mut ResolvedTerrainGrid,
    overlay_registry: &OverlayTypeRegistry,
) -> anyhow::Result<crate::sim::overlay_grid::OverlayGrid> {
    let data = map_data
        .overlay_data_pack()
        .map_err(|_| anyhow::anyhow!("generated overlay packs were already consumed"))?;
    Ok(
        crate::sim::overlay_grid::OverlayGrid::from_generated_overlays(
            &map_data.overlays,
            data,
            resolved_terrain,
            overlay_registry,
        ),
    )
}

#[cfg(all(test, tests_app))]
mod generated_overlay_grid_tests {
    use super::*;
    use crate::map::rmg::{RmgGrid, RmgOptions, emit};

    #[test]
    fn startup_presentation_projects_live_dirty_overlays_without_empty_cells_or_duplicates() {
        let registry = OverlayTypeRegistry::from_ini(
            &IniFile::from_str("[OverlayTypes]\n0=CRATE\n[CRATE]\nCrate=yes\n"),
            None,
        );
        let id = registry.id_for_name("CRATE").unwrap();
        let mut grid = crate::sim::overlay_grid::OverlayGrid::new(4, 4);
        grid.place_overlay(1, 1, id, u8::MAX);
        grid.place_overlay(1, 1, id, u8::MAX);
        grid.place_overlay(2, 2, id, u8::MAX);
        grid.clear_overlay(2, 2);
        let mut sim = Simulation::new();
        *sim.overlay_grid_mut_for_test() = Some(grid);
        let mut presented = Vec::new();
        assert_eq!(connect_startup_crate_overlays(&mut presented, &sim), 1);
        assert_eq!(presented.len(), 1);
        let visible = &presented[0];
        assert_eq!(
            (visible.rx, visible.ry, visible.overlay_id, visible.frame),
            (1, 1, id, u8::MAX)
        );
        assert_eq!(sim.overlay_grid().unwrap().cell(2, 2).overlay_id, None);
    }

    #[test]
    fn retail_generated_drill_keeps_the_ore_painted_after_its_constructor() {
        let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let registry = OverlayTypeRegistry::from_ini(&battle.processed_rules, None);

        let ore = registry.id_for_name("TIB01").unwrap();
        assert_eq!(ore, 102, "native RMG's literal ore base");
        let mut generated = RmgGrid::new(45, 20, 68);
        let source = generated.get_mut(24, 24).unwrap();
        source.tile = 0;
        source.overlay = i32::from(ore);
        source.density = 7;
        source.occupied = true;
        let mut map = emit::empty_map_file(&RmgOptions::default(), 16, 12);
        emit::populate(
            &mut map,
            &generated,
            &[("TIBTRE01".to_string(), 24, 24)],
            &[],
            &[],
        );
        let mut terrain = ResolvedTerrainGrid::build_generated_materialized_for_test(&map);
        let grid = generated_overlay_grid(&map, &mut terrain, &registry).unwrap();
        assert_eq!(grid.cell(24, 24).overlay_id, Some(ore));
        assert_eq!(grid.cell(24, 24).overlay_data, 7);
    }

    #[test]
    fn random_map_overlays_reach_the_grid_as_the_generator_wrote_them() {
        let registry = OverlayTypeRegistry::from_ini(
            &IniFile::from_str(
                "[OverlayTypes]\n0=ROCK\n1=ORE\n[ROCK]\nIsARock=yes\n[ORE]\nTiberium=yes\n",
            ),
            None,
        );
        let (map_w, map_h) = (20, 24);
        let mut generated = RmgGrid::new((map_w + map_h + 1) as usize, map_w, map_w + 2 * map_h);
        for ((x, y), overlay, density) in [((22, 22), 0, 3), ((22, 24), 1, 7), ((24, 24), 1, 7)] {
            let cell = generated.get_mut(x, y).expect("in-band generated cell");
            cell.tile = 0;
            cell.overlay = overlay;
            cell.density = density;
        }
        let mut map = emit::empty_map_file(&RmgOptions::default(), 16, 12);
        emit::populate(&mut map, &generated, &[], &[], &[]);
        let mut terrain = ResolvedTerrainGrid::build_generated_materialized_for_test(&map);
        terrain
            .cell_mut_for_test(22, 22)
            .expect("rock cell")
            .slope_type = 5;
        terrain
            .cell_mut_for_test(22, 24)
            .expect("sloped ore cell")
            .slope_type = 1;

        let grid = generated_overlay_grid(&map, &mut terrain, &registry)
            .expect("a generated map retains its overlay data");

        let cell = |rx, ry| {
            let overlay = grid.cell(rx, ry);
            (overlay.overlay_id, overlay.overlay_data)
        };
        assert_eq!(cell(22, 22), (Some(0), 3), "the steep rock stays");
        assert_eq!(
            cell(22, 24),
            (None, 0),
            "Recalc drops the sloped ore and its data"
        );
        assert_eq!(cell(24, 24), (Some(1), 7));
    }
}

#[path = "fresh_map_job.rs"]
mod fresh_map_job;
use fresh_map_job::{FreshMapLoadContinuation, FreshMapLoadStep};
pub(crate) use fresh_map_job::{FreshMapLoadJob, FreshMapLoadServices};

pub(crate) fn load_map_from_initial(
    gpu: &GpuContext,
    batch: &BatchRenderer,
    asset_manager: &mut AssetManager,
    initial: MapLoadInitial,
    startup: LoadingStartup,
    fresh_scenario_context: FreshScenarioLoadContextDescriptor,
    theater_cache_mismatch: bool,
    runtime_color_scheme_count: usize,
    the_team_enabled: bool,
    native_rules_owner: &mut crate::rules::process_owner::NativeRulesProcessOwner,
    prepared_noncampaign_prefix: &mut Option<
        crate::rules::process_owner::NativeNonCampaignPrefixPreparation,
    >,
    audio: Option<&crate::app::process_assets::ProcessAudioCatalog>,
    themes: Option<&crate::rules::theme_ini::ThemeCatalog>,
    shared_cell_dummy: crate::map::resolved_terrain::SharedCellDummy,
    tile_variant_selector_cache: &mut crate::map::tile_variant_selector::TileVariantSelectorCache,
    progress: &mut dyn crate::app::loading::pump::LoadingProgressSink,
    house_color_strength: u8,
) -> Result<MapLoadResult> {
    let mut job = FreshMapLoadJob::new(
        initial,
        startup,
        fresh_scenario_context,
        theater_cache_mismatch,
        runtime_color_scheme_count,
    );
    loop {
        if let Some(result) = job.step(FreshMapLoadServices {
            gpu,
            batch,
            asset_manager,
            native_rules_owner,
            the_team_enabled,
            prepared_noncampaign_prefix,
            audio,
            themes,
            shared_cell_dummy: shared_cell_dummy.clone(),
            tile_variant_selector_cache,
            progress,
            house_color_strength,
        })? {
            return Ok(result);
        }
    }
}

fn load_map_first_step(
    services: FreshMapLoadServices<'_>,
    initial: MapLoadInitial,
    startup: LoadingStartup,
    fresh_scenario_context: FreshScenarioLoadContextDescriptor,
    theater_cache_mismatch: bool,
    runtime_color_scheme_count: usize,
) -> Result<FreshMapLoadStep> {
    let MapLoadInitial {
        mut map_data,
        map_source,
        mapgen_rng_continuation,
        retained_process_mapgen,
        retained_campaign_special_flags,
        supplied_tiberium,
        retained_local_variables,
        generated_construction_trace,
        generated_rules,
    } = initial;
    let signed_new_ini_format = map_data.basic.new_ini_format.unwrap_or(0);
    fresh_scenario_context.validate_terminal_transfer(
        &startup,
        &map_source,
        signed_new_ini_format,
    )?;
    let full_init_entry_mode = startup.session_mode();
    let ai_file = startup.ai_file(services.asset_manager);
    let (materialization, match_seed, match_launch_descriptor, scenario_prefix_plan, campaign) =
        match fresh_scenario_context.into_parts() {
            FreshScenarioParts::StockOffline(parts) => {
                debug_assert_eq!(&parts.physical_source, &map_source);
                debug_assert_eq!(parts.signed_new_ini_format, signed_new_ini_format);
                let _startup_provenance = parts.startup_provenance;
                (
                    parts.materialization,
                    parts.match_seed,
                    Some(parts.launch),
                    Some(parts.scenario_prefix),
                    None,
                )
            }
            FreshScenarioParts::Campaign {
                physical_source,
                signed_new_ini_format: admitted_format,
                startup,
            } => {
                debug_assert_eq!(physical_source, map_source);
                debug_assert_eq!(admitted_format, signed_new_ini_format);
                (
                    FreshMapMaterialization::Authored,
                    startup.seed.value,
                    None,
                    None,
                    Some(startup),
                )
            }
            FreshScenarioParts::AuthoredCampaign { match_seed } => (
                FreshMapMaterialization::Authored,
                match_seed,
                None,
                None,
                None,
            ),
        };
    validate_fresh_transport_before_effects(
        materialization,
        mapgen_rng_continuation.is_some(),
        generated_construction_trace.is_some(),
    )?;

    let construction_profile = if campaign.is_some() || startup.authored_campaign().is_some() {
        BootstrapRuleProfile::Campaign
    } else {
        BootstrapRuleProfile::Multiplayer
    };
    let rule_policy = startup
        .match_spec_for_construction(construction_profile)
        .rules();
    let bootstrap_rule_profile = rule_policy.bootstrap();
    if bootstrap_rule_profile == BootstrapRuleProfile::Campaign {
        map_data
            .special_flags
            .resolve_campaign_defaults(retained_campaign_special_flags.as_ref());
    }
    let map_hash = match &map_source {
        LoadedMapSource::Loose { .. }
        | LoadedMapSource::Mix { .. }
        | LoadedMapSource::Bundled { .. }
        | LoadedMapSource::Generated { .. } => Some(map_data.ini.content_hash()),
        LoadedMapSource::LegacyFallback { .. } => None,
    };

    let theater_result: Option<theater::TheaterData> = theater::load_match_theater(
        services.asset_manager,
        &map_data,
        startup.session_mode().is_network(),
    )?;
    if theater_cache_mismatch {
        services.progress.milestone(12)?;

        for value in
            crate::app::loading::pump::theater_ramp_changed_values(runtime_color_scheme_count)
        {
            services.progress.milestone(value)?;
        }
        services.progress.milestone(25)?;
    }
    services.progress.milestone(30)?;

    Ok(FreshMapLoadStep::Continue(FreshMapLoadContinuation::new(
        "rules",
        move |services| {
            let skirmish_launch_session = match_launch_descriptor
                .as_ref()
                .map(|launch| launch.session());
            let theater_ext: &'static str = match &theater_result {
                Some(td) => td.extension,
                None => theater_ext_for(&map_data.header.theater),
            };

            let lat_enabled = true;

            let asset_manager = &mut *services.asset_manager;
            let native_rules_owner = &mut *services.native_rules_owner;

            let prepared_prefix = services.prepared_noncampaign_prefix.take();
            let prepared_rules = if let Some(generated_rules) = generated_rules {
                anyhow::ensure!(
                    materialization == FreshMapMaterialization::AcceptedGenerated,
                    "authored map carried generated Full_Init Rules"
                );
                assert!(
                    prepared_prefix.is_none(),
                    "generated loading cannot consume an ordinary prefix"
                );
                generated_rules
            } else {
                anyhow::ensure!(
                    materialization != FreshMapMaterialization::AcceptedGenerated,
                    "generated map lost its early Full_Init Rules receipt"
                );
                let mode_override_ini = crate::rules::retail_sources::select_mode_ini(
                    asset_manager,
                    skirmish_launch_session.map(|launch| launch.mode.override_file.as_str()),
                )
                .map_err(anyhow::Error::msg)?;
                let campaign_named_ini = select_campaign_named_ini_for_full_init(
                    asset_manager,
                    campaign.as_ref(),
                    full_init_entry_mode,
                )?;
                let tmcj4f_ini = select_tmcj4f_for_full_init(
                    asset_manager,
                    full_init_entry_mode,
                    services.the_team_enabled,
                )?;
                let rules_prefix = if bootstrap_rule_profile.uses_multiplayer_rules() {
                    if let Some(preparation) = prepared_prefix {
                        crate::rules::process_owner::NativeScenarioRulesPrefix::PreparedNonCampaign {
                            preparation,
                            mode_rules_override: mode_override_ini.as_ref(),
                        }
                    } else {
                        crate::rules::process_owner::NativeScenarioRulesPrefix::NonCampaign(
                            mode_override_ini.as_ref(),
                        )
                    }
                } else {
                    if let Some(preparation) = prepared_prefix {
                        native_rules_owner.cancel_prepared_noncampaign_scenario_prefix(preparation);
                        anyhow::bail!("campaign loading cannot consume an ordinary prefix");
                    }
                    crate::rules::process_owner::NativeScenarioRulesPrefix::Campaign(
                        campaign_named_ini.as_ref(),
                    )
                };
                prepare_scenario_rules(
                    native_rules_owner,
                    asset_manager,
                    rules_prefix,
                    &map_data.ini,
                    tmcj4f_ini.as_ref(),
                    rule_policy,
                    ai_file,
                )?
            };
            let (
                loaded_rules,
                team_ai_registry,
                team_ai_rules_at_read,
                fixed_art_ini,
                native_rules_receipt,
                processed_rules_ini,
            ) = prepared_rules.into_parts();
            Ok(FreshMapLoadStep::Continue(FreshMapLoadContinuation::new(
                "art-metadata",
                move |services| {
                    let mut rules = loaded_rules;
                    if full_init_entry_mode == crate::app::match_runtime::session::SessionMode::Jol {
                        let theater = theater_result.as_ref().with_context(|| {
                            format!("JOL could not load theater {}", map_data.header.theater)
                        })?;
                        rules.bind_scenario_content_inputs(
                            &map_data.ini,
                            theater.simulation_content_digest(services.asset_manager, &map_data),
                            &team_ai_registry,
                            &processed_rules_ini,
                        );
                    }

                    rules
                        .house_color_ramps
                        .set_strength(services.house_color_strength);
                    crate::app::loading::init_helpers::bind_rules_art_metadata(
                        &mut rules,
                        &fixed_art_ini,
                        services.asset_manager,
                        theater_ext,
                        &map_data.header.theater,
                    );

                    services.progress.milestone(31)?;
                    services.progress.milestone(35)?;
                    services.progress.milestone(45)?;
                    Ok(FreshMapLoadStep::Continue(FreshMapLoadContinuation::new(
                        "scenario-prefix",
                        move |services| {
                            let skirmish_launch_session = match_launch_descriptor
                                .as_ref()
                                .map(|launch| launch.session());
                            let csf = Some(load_csf(services.asset_manager)?);

                            let house_roster = houses::parse_house_roster(
                                &map_data.ini,
                                rules.color_schemes.as_slice(),
                                Some(&rules),
                            );

                            let cliff_back = rules.general.cliff_back_impassability;

                            let lighting_config = lighting::parse_lighting(&map_data.ini);
                            let lighting_profiles =
                                lighting::parse_lighting_profiles(&map_data.ini);
                            let native_start_bounds =
                                crate::sim::scenario_bootstrap::NativeStartBounds::from_map_header(
                                    &map_data.header,
                                )
                                .ok_or_else(|| {
                                    anyhow::anyhow!(
                                        "map Size does not produce a valid fresh cell array"
                                    )
                                })?;
                            let scenario_cell_extent = native_start_bounds
                                .min_rx
                                .checked_add(native_start_bounds.width)
                                .ok_or_else(|| {
                                    anyhow::anyhow!("fresh cell-array extent overflow")
                                })?;
                            let mut bootstrap_rng = ScenarioBootstrapRng::new(match_seed);
                            if let Some(continuation) =
                                mapgen_rng_continuation.or(retained_process_mapgen)
                            {
                                bootstrap_rng.install_process_mapgen_continuation(continuation);
                            }
                            let authored_campaign = startup.authored_campaign();
                            let campaign_game_options =
                                if let Some(game_speed) = startup.authored_campaign_speed() {
                                    Some(crate::sim::game_options::GameOptions {
                                        game_speed,
                                        ..Default::default()
                                    })
                                } else {
                                    campaign
                                        .as_ref()
                                        .and_then(|campaign| campaign.game_options())
                                };
                            let fresh_prefix = if let Some(plan) = scenario_prefix_plan {
                                FreshScenarioPrefix::StockOffline(
                                    plan.bind_native_rules_receipt(
                                        native_rules_receipt,
                                        match_launch_descriptor
                                            .as_ref()
                                            .expect("noncampaign prefix retains launch"),
                                        &rules,
                                    )?,
                                )
                            } else if let Some(network) = authored_campaign {
                                FreshScenarioPrefix::Campaign {
                                    difficulty: network.start.difficulty(),
                                    mission_counter: network.start.mission_counter(),
                                    network: Some(network),
                                    native_rules_receipt,
                                    rules: &rules,
                                    map_data: &map_data,
                                    house_roster: &house_roster,
                                    game_options: campaign_game_options.as_ref(),
                                    campaign_index: 0,
                                    restart_carry_over:
                                        crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
                                }
                            } else {
                                let campaign = campaign
                                    .as_ref()
                                    .expect("campaign admission supplies its startup");
                                FreshScenarioPrefix::Campaign {
                                    network: None,
                                    native_rules_receipt,
                                    rules: &rules,
                                    map_data: &map_data,
                                    house_roster: &house_roster,
                                    difficulty: campaign.difficulty(),
                                    mission_counter: campaign.mission_counter(),
                                    game_options: campaign_game_options.as_ref(),
                                    campaign_index: i32::try_from(campaign.campaign_index())?,
                                    restart_carry_over: campaign.carry_over().copied().unwrap_or(
                                        crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
                                    ),
                                }
                            };
                            let scenario_descriptor = crate::sim::scenario_session::ScenarioDescriptor {
                        seed: match_seed,
                        map_name: authored_campaign.map(|_| startup.selected_map_file().to_owned())
                            .or_else(|| skirmish_launch_session
                            .and_then(|launch| launch.selected_map_file.clone()))
                            .or_else(|| {
                                campaign
                                    .as_ref()
                                    .map(|startup| startup.scenario().to_owned())
                            })
                            .or_else(|| map_data.basic.name.clone())
                            .unwrap_or_default(),
                        theater: map_data.header.theater.clone(),
                        rule_policy,
                        free_radar: map_data.basic.free_radar.unwrap_or(false),
                        ignore_global_ai_triggers: map_data
                            .basic
                            .ignore_global_ai_triggers
                            .unwrap_or(false),
                        timer_inherit: map_data.basic.timer_inherit.unwrap_or(false),
                        carry_over_money: map_data.basic.carry_over_money,
                        carry_over_cap: map_data.basic.carry_over_cap,
                        train_crate: map_data.basic.train_crate.unwrap_or(false),
                        truck_crate: map_data.basic.truck_crate.unwrap_or(false),
                        ice_growth_enabled: map_data.basic.ice_growth_enabled,
                        vein_growth_enabled: map_data.basic.vein_growth_enabled,

                        map_width: scenario_cell_extent,
                        map_height: scenario_cell_extent,
                        mp_start_waypoints: scenario_start_waypoints_for_load(
                            &map_data,
                            match &fresh_prefix {
                                FreshScenarioPrefix::StockOffline(bound) => {
                                    Some(bound.projection())
                                }
                                FreshScenarioPrefix::Campaign { .. } => None,
                            },
                        ),
                        pixel_conversion_bounds: Default::default(),
                        lighting: crate::sim::scenario_session::ScenarioLightingState::from_map(
                            &lighting_profiles,
                        ),
                        ..Default::default()
                    }
                    .with_authored_special_flags(
                        &map_data.special_flags,
                        skirmish_launch_session
                            .is_some_and(|launch| launch.options.harvester_truce),
                        full_init_entry_mode,
                        supplied_tiberium,
                    );
                            log::info!("Match seed: 0x{:08X}", scenario_descriptor.seed);

                            let (mut staged_simulation, scenario_prefix_projection) = bootstrap_rng
                                .into_fresh_staged_simulation(&scenario_descriptor, fresh_prefix)?;
                            install_startup_session_mode(&mut staged_simulation, &startup);
                            if let Some(native_id_prefix) = startup.native_id_prefix() {
                                staged_simulation
                                    .install_accepted_native_id_prefix(native_id_prefix)?;
                            }
                            staged_simulation
                                .bind_shared_cell_dummy(services.shared_cell_dummy.clone());
                            staged_simulation.install_waypoints(&map_data.waypoints);
                            if let Some(prior) = retained_local_variables {
                                staged_simulation.inherit_local_variables_for_fresh_load(prior);
                            }
                            staged_simulation.initialize_trigger_definitions(
                                &map_data,
                                &team_ai_registry,
                                services
                                    .audio
                                    .map(crate::app::process_assets::ProcessAudioCatalog::eva),
                                services
                                    .audio
                                    .map(crate::app::process_assets::ProcessAudioCatalog::sounds),
                                services.themes,
                            );

                            let (mut scenario_fill_rng, variant_main_rng) =
                                staged_simulation.terrain_load_draws();
                            let mut scenario_fill_ranged =
                                |low, high| scenario_fill_rng.next_range_u32_inclusive(low, high);
                            let mut variant_draw = move || variant_main_rng.next_u32();
                            let mut variant_selector = services
                                .tile_variant_selector_cache
                                .begin_load(&mut variant_draw);

                            services.shared_cell_dummy.reconstruct_for_map_resize();
                            let (mut resolved_terrain, mut authored_terrain_fill) = match materialization {
                        FreshMapMaterialization::Authored => {
                            let fill =
                ResolvedTerrainGrid::build_pending_authored_with_variant_selector_and_shared_dummy(
                    &map_data,
                    theater_result.as_ref(),
                    Some(services.asset_manager),
                    Some(&rules.terrain_rules),
                    Some(rules.overlay_registry()),
                    lat_enabled,
                    cliff_back,
                    &mut scenario_fill_ranged,
                    &mut variant_selector,
                    services.shared_cell_dummy,
                );
                            (None, Some(fill))
                        }
                        FreshMapMaterialization::AcceptedGenerated => (
                            Some(
                                ResolvedTerrainGrid::build_with_variant_selector_and_shared_dummy(
                                    &map_data,
                                    theater_result.as_ref(),
                                    Some(services.asset_manager),
                                    Some(&rules.terrain_rules),
                                    Some(rules.overlay_registry()),
                                    Some(&rules.terrain_object_types),
                                    lat_enabled,
                                    cliff_back,
                                    &mut scenario_fill_ranged,
                                    &mut variant_selector,
                                    services.shared_cell_dummy,
                                    materialization.overlay_load_source(),
                                    scenario_descriptor.pixel_conversion_bounds,
                                ),
                            ),
                            None,
                        ),
                    };
                            let materialized_dimensions = resolved_terrain
                                .as_ref()
                                .map(|terrain| (terrain.width(), terrain.height()))
                                .or_else(|| {
                                    authored_terrain_fill.as_ref().map(|fill| fill.dimensions())
                                })
                                .expect("fresh materialization produced one terrain owner");
                            if materialized_dimensions.0 != scenario_descriptor.map_width
                                || materialized_dimensions.1 != scenario_descriptor.map_height
                            {
                                anyhow::bail!(
                                    "fresh Resize extent {}x{} disagrees with materialized terrain {}x{}",
                                    scenario_descriptor.map_width,
                                    scenario_descriptor.map_height,
                                    materialized_dimensions.0,
                                    materialized_dimensions.1,
                                );
                            }
                            let variant_table_generated = variant_selector.generated_table();
                            let map_fill_scenario_advances =
                                variant_selector.map_fill_scenario_advance_count();
                            let variant_table_draws = variant_selector.raw_draw_count();
                            drop(variant_draw);

                            let roots = scheduler_anim_roots(
                                &rules,
                                resolved_terrain
                                    .as_ref()
                                    .map_or(&[], |terrain| terrain.tile_animations()),
                            );
                            let mut authored_anim_roots =
                                crate::map::actions::trigger_anim_class_roots(
                                    &rules,
                                    &map_data.actions,
                                );
                            authored_anim_roots
                                .extend(team_ai_registry.script_anim_class_roots(&rules));
                            crate::app::loading::init_helpers::bind_rules_asset_closure(
                                &mut rules,
                                &roots,
                                &authored_anim_roots,
                                services.asset_manager,
                                theater_ext,
                                &map_data.header.theater,
                                crate::rules::terrain_asset_catalog::TerrainAssetLoadPhase::Fresh,
                            )?;
                            Ok(FreshMapLoadStep::Continue(FreshMapLoadContinuation::new(
                                "objects",
                                move |services| {
                                    let skirmish_launch_session = match_launch_descriptor
                                        .as_ref()
                                        .map(|launch| launch.session());

                                    staged_simulation
                                        .construct_native_map_tubes(&map_data.ini)
                                        .map_err(|error| {
                                            anyhow::anyhow!(
                                                "failed native [Tubes] construction: {error}"
                                            )
                                        })?;
                                    if materialization == FreshMapMaterialization::AcceptedGenerated
                                    {

                                        staged_simulation
                                            .construct_post_load_particle_system_id(&rules);
                                    }

                                    let generated_techno_inits = construction_trace_after_fill(
                                        materialization,
                                        generated_construction_trace.as_ref(),
                                    )?
                                    .map(|trace| {
                                        staged_simulation
                                            .replay_staged_generated_construction_trace(trace)
                                    })
                                    .transpose()?;
                                    log::info!(
                                        "Map terrain load: {} Scenario Fill cursor advances; TMP variant table {} this load, {} raw Main draws",
                                        map_fill_scenario_advances,
                                        if variant_table_generated {
                                            "generated"
                                        } else if services
                                            .tile_variant_selector_cache
                                            .is_initialized()
                                        {
                                            "reused"
                                        } else {
                                            "not reached"
                                        },
                                        variant_table_draws,
                                    );

                                    let house_color_map: HouseColorMap = skirmish_launch_session
                                        .map(|launch| {
                                            house_color_map_for_launch_session(
                                                launch,
                                                &house_roster,
                                                &rules.color_schemes,
                                                rules.skirmish_colors(),
                                            )
                                        })
                                        .unwrap_or_else(|| house_roster.color_map());
                                    let bridge_destroyability_mode = skirmish_launch_session
                                        .map(|launch| {
                                            BridgeDestroyabilityMode::SkirmishOrMultiplayer {
                                                bridge_destruction: launch
                                                    .options
                                                    .bridges_destroyable,
                                            }
                                        })
                                        .unwrap_or(BridgeDestroyabilityMode::CampaignOrEditor);
                                    match materialization {
                                        FreshMapMaterialization::Authored => {
                                            let theater =
                                                theater_result.as_ref().ok_or_else(|| {
                                                    anyhow::anyhow!(
                                                        "authored map load requires theater data"
                                                    )
                                                })?;
                                            let fill = authored_terrain_fill.take().expect(
                                        "authored materialization retained its pending Fill owner",
                                    );
                                            let overlay_shp_ids = rules.resolved_overlay_shp_ids(
                                                services.asset_manager,
                                                theater_ext,
                                                &map_data.header.theater,
                                            );
                                            let terrain = crate::sim::runtime::finalize_and_populate_staged_authored_scenario(
                &mut staged_simulation,
                &mut map_data,
                fill,
                theater,
                services.asset_manager,
                &mut rules,
                services.native_rules_owner,
                &overlay_shp_ids,
                signed_new_ini_format,
                lat_enabled,
                cliff_back,
                theater_ext,
                &scenario_descriptor.theater,
                bridge_destroyability_mode,
                &scenario_descriptor,
                |sim, ruleset| {
                    if let Some(launch) = match_launch_descriptor.as_ref() {
                        initialize_skirmish_launch_houses(sim, &house_roster, ruleset, launch);
                    }
                },
            )?;
                                            resolved_terrain = Some(terrain);
                                        }
                                        FreshMapMaterialization::AcceptedGenerated => {
                                            let resolved_terrain = resolved_terrain.as_mut().expect(
                                        "generated materialization retained its eager terrain",
                                    );
                                            let overlay_grid = generated_overlay_grid(
                                                &map_data,
                                                resolved_terrain,
                                                rules.overlay_registry(),
                                            )?;
                                            crate::sim::runtime::populate_staged_generated_scenario(
                &mut staged_simulation,
                &map_data,
                resolved_terrain,
                &map_data.header.theater,
                &rules,
                overlay_grid,
                bridge_destroyability_mode,
                &scenario_descriptor,
                generated_techno_inits.as_ref().expect("accepted materialization replayed its generator journal"),
                |sim| {
                    let ruleset = &rules;
                    let launch = match_launch_descriptor
                        .as_ref()
                        .expect("generated fresh family has an offline launch");
                    initialize_skirmish_launch_houses(sim, &house_roster, ruleset, launch);
                },
            )?;
                                        }
                                    }

                                    let mut overlays_connected = staged_simulation
                                        .overlay_grid()
                                        .expect("populated scenario has live overlays")
                                        .occupied_entries();
                                    let resolved_terrain = resolved_terrain.expect(
                                "authored or generated materialization produced final terrain",
                            );

                                    Ok(FreshMapLoadStep::Continue(FreshMapLoadContinuation::new(
                                        "terrain-presentation",
                                        move |services| {

                                            let bridge_middle_tiles = theater_result.as_ref().and_then(
                                        crate::map::theater::BridgeMiddleTiles::from_theater,
                                    );
                                            let grid: TerrainGrid =
                                                terrain::build_terrain_grid_from_resolved(
                                                    &resolved_terrain,
                                                    bridge_middle_tiles,
                                                );
                                            services.progress.milestone(50)?;
                                            services.progress.milestone(55)?;
                                            services.progress.milestone(58)?;
                                            services.progress.milestone(60)?;
                                            let tile_atlas: Option<TileAtlas> =
                                                match &theater_result {
                                                    Some(td) => build_tile_atlas(
                                                        services.asset_manager,
                                                        &td.lookup,
                                                        &td.iso_palette,
                                                        td.extension,
                                                        &grid,
                                                        rules.combat_damage.terrain_deformation,
                                                        services.gpu,
                                                        services.batch,
                                                    ),
                                                    None => None,
                                                };

                                            services.progress.milestone(63)?;
                                            services.progress.milestone(65)?;
                                            services.progress.milestone(67)?;
                                            let (
                                                unit_palette,
                                                overlay_iso_palette,
                                                overlay_tiberium_palette,
                                            ) = match theater_result {
                                                Some(td) => (
                                                    Some(td.unit_palette),
                                                    Some(td.iso_palette),
                                                    Some(td.tiberium_palette),
                                                ),
                                                None => (None, None, None),
                                            };
                                            services.progress.milestone(68)?;
                                            services.progress.milestone(69)?;
                                            services.progress.milestone(70)?;

                                            services.progress.milestone(72)?;
                                            services.progress.milestone(74)?;
                                            services.progress.milestone(76)?;
                                            services.progress.milestone(78)?;
                                            Ok(FreshMapLoadStep::Continue(
                                                FreshMapLoadContinuation::new(
                                                    "launch-presentation",
                                                    move |services| {

                                                        staged_simulation
                                                            .intern_rule_type_ids(&rules);

                                                        staged_simulation
                                                            .resolve_type_handles(&rules);
                                                        staged_simulation.install_team_ai_registry(
                                                            &team_ai_registry,
                                                            team_ai_rules_at_read
                                                                .as_ref()
                                                                .unwrap_or(&rules),
                                                        );

                                                        if let (Some(launch), Some(projection)) = (
                                                            match_launch_descriptor.as_ref(),
                                                            scenario_prefix_projection.as_ref(),
                                                        ) {
                                                            apply_pre_fill_scenario_prefix_launch_session(
            &mut staged_simulation,
            &map_data,
            &house_roster,
            &rules,
            &resolved_terrain,
            launch,
            projection,
        );
                                                        }

                                                        if let Some(debug_units) =
                                                            parse_debug_spawn_units_env()
                                                            && let Some(owner) = debug_spawn_owner(
                                                                &staged_simulation,
                                                            )
                                                        {
                                                            let ruleset = &rules;

                                                            let (anchor_rx, anchor_ry): (u16, u16) = map_data
            .entities
            .iter()
            .find(|e| {
                e.category == crate::map::entities::EntityCategory::Structure
                    && e.owner.eq_ignore_ascii_case(&owner)
            })
            .map(|e| (e.cell_x, e.cell_y))
            .or_else(|| {
                waypoints::first_multiplayer_start(&map_data.waypoints).map(|wp| (wp.rx, wp.ry))
            })
            .or_else(|| map_data.cells.first().map(|c| (c.rx, c.ry)))
            .unwrap_or((50, 50));

                                                            let cells: Vec<(u16, u16)> = map_data
                                                                .cells
                                                                .iter()
                                                                .map(|c| (c.rx, c.ry))
                                                                .collect();
                                                            let mut free_cells =
                                                                cells_by_distance_from(
                                                                    &cells,
                                                                    (anchor_rx, anchor_ry),
                                                                )
                                                                .into_iter();
                                                            let requested: usize = debug_units
                                                                .iter()
                                                                .map(|(_, count)| *count)
                                                                .sum();
                                                            let mut placed_total = 0usize;
                                                            let mut placed_ids: Vec<u64> =
                                                                Vec::with_capacity(requested);
                                                            let mut placed_by_type: Vec<String> =
                                                                Vec::with_capacity(
                                                                    debug_units.len(),
                                                                );
                                                            for (type_id, count) in &debug_units {
                                                                let mut placed = 0usize;
                                                                for _ in 0..*count {
                                                                    let Some((rx, ry)) =
                                                                        free_cells.next()
                                                                    else {
                                                                        break;
                                                                    };
                                                                    if let Some(id) = staged_simulation
                                                            .spawn_object_with_map_overlays(
                                                                type_id,
                                                                &owner,
                                                                rx,
                                                                ry,
                                                                64,
                                                                ruleset,
                                                            )
                                                        {
                                                            placed += 1;
                                                            placed_ids.push(id);
                                                        }
                                                                }
                                                                placed_total += placed;
                                                                placed_by_type.push(format!(
                                                                    "{type_id}={placed}/{count}"
                                                                ));
                                                            }
                                                            let message = format!(
                                                                "Debug-spawned {placed_total} of {requested} unit(s) for owner={} near ({anchor_rx},{anchor_ry}): {}",
                                                                owner,
                                                                placed_by_type.join(" ")
                                                            );
                                                            if placed_total == 0 {
                                                                log::warn!(
                                                                    "{message} — no cell accepted a unit"
                                                                );
                                                            } else {
                                                                log::info!("{message}");
                                                            }

                                                            if let Some(march) =
                                                                parse_debug_spawn_march_env()
                                                            {
                                                                let destination = match march {
                                                                    DebugSpawnMarch::FarSide => {

                                                                        let (min_x, max_x) = cells.iter().fold(
                                                                (u16::MAX, 0u16),
                                                                |(lo, hi), &(x, _)| {
                                                                    (lo.min(x), hi.max(x))
                                                                },
                                                            );
                                                                        let (min_y, max_y) = cells.iter().fold(
                                                                (u16::MAX, 0u16),
                                                                |(lo, hi), &(_, y)| {
                                                                    (lo.min(y), hi.max(y))
                                                                },
                                                            );
                                                                        let far = |lo: u16, hi: u16, from: u16| -> u16 {
                        (i32::from(lo) + i32::from(hi) - i32::from(from)).clamp(0, 511) as u16
                    };
                                                                        (
                                                                            far(
                                                                                min_x, max_x,
                                                                                anchor_rx,
                                                                            ),
                                                                            far(
                                                                                min_y, max_y,
                                                                                anchor_ry,
                                                                            ),
                                                                        )
                                                                    }
                                                                    DebugSpawnMarch::Cell(
                                                                        rx,
                                                                        ry,
                                                                    ) => (rx, ry),
                                                                };
                                                                let ordered = crate::app::input::commands::schedule_stress_attack_moves(
                &mut staged_simulation,
                &owner,
                &placed_ids,
                destination,
            );
                                                                log::info!(
                                                                    "Debug stress march: {ordered} of {placed_total} object(s) queued to attack-move toward ({},{})",
                                                                    destination.0,
                                                                    destination.1
                                                                );
                                                            }
                                                        }

                                                        let prepared_manifest = crate::app::loading::init_helpers::prepare_presentation_manifest(
        &staged_simulation,
        services.asset_manager,
        services.gpu,
        services.batch,
        theater_ext,
        &map_data.header.theater,
        Some(&rules),
        &house_color_map,
        unit_palette.as_ref(),
        overlay_iso_palette.as_ref(),
    );

                                                        let (manifest, job) = prepared_manifest
                                                            .start_loading(services.gpu, services.batch)?;
                                                        let pending_atlases = Some(job);
                                                        let mut simulation =
                                                            Some(staged_simulation);

                                                        Ok(FreshMapLoadStep::Continue(
                                                            FreshMapLoadContinuation::new(
                                                                "overlays",
                                                                move |services| {

                                                                    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
                                                                    let match_types = simulation.as_ref().map(|sim| {
                                                                        crate::render::sprite_atlas_demand::sim_match_object_types(sim, &rules)
                                                                    });
                                                                    let overlay_assets =
                                                            build_overlay_presentation(
                                                                &overlays_connected,
                                                                &map_data.terrain_objects,
                                                                services.asset_manager,
                                                                services.gpu,
                                                                services.batch,
                                                                theater_ext,
                                                                &map_data.header.theater,
                                                                &rules,
                                                                overlay_iso_palette.as_ref(),
                                                                unit_palette.as_ref(),
                                                                overlay_tiberium_palette.as_ref(),
                                                                #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
                                                                match_types.as_ref(),
                                                            );

                                                                    Ok(FreshMapLoadStep::Continue(
                                                            FreshMapLoadContinuation::new(
                                                                "post-map",
                                                                move |services| {

                                                                    let rules_for_post_map = &rules;
                                                                    let (opening_view_cell, opening_view_coord) =
                                                                        if let Some(sim) =
                                                                            &mut simulation
                                                                        {
                                                                            let output = crate::sim::runtime::finalize_constructed_scenario(
            sim,
            &map_data,
            rules_for_post_map,
            &house_roster,
            rule_policy,
            match_launch_descriptor.as_ref(),
            startup.authored_campaign().map(|campaign| campaign.start.carry_over()),
        )?;
                                                                            if let LoadingStartup::AuthoredCampaignReplay { native_id_prefix, .. } = &startup {
            anyhow::ensure!(
                sim.native_identity_prefix_checkpoint() == Some(*native_id_prefix),
                "replay campaign native-ID prefix differs from the reconstructed House roster"
            );
        }
                                                                            if !output.navigation_published {
            log::error!("Initial navigation rebuild failed: resolved terrain is unavailable");
        }
                                                                            let connected_crates = connect_startup_crate_overlays(&mut overlays_connected, sim);
                                                                            if connected_crates != 0
                                                                            {
                                                                                log::info!(
                                                                                    "Connected {connected_crates} visible startup crate cell(s) to initial overlay presentation"
                                                                                );
                                                                            }
                                                                            (output.opening_view_cell, output.opening_view_coord)
                                                                        } else {
                                                                            (None, None)
                                                                        };

                                                                    let (camera_anchor_x, camera_anchor_y): (f32, f32) =
        if let Some([x, y, z]) = opening_view_coord {
            crate::util::lepton::absolute_leptons_to_screen(x, y, z)
        } else if let Some((rx, ry)) = opening_view_cell {

            let z = resolved_terrain.cell(rx, ry).map_or(0, |cell| cell.level);
            crate::app::input::camera::cell_centre_world_point(rx, ry, z)
        } else if let Some(start_wp) = waypoints::first_multiplayer_start(&map_data.waypoints) {
            let wp_z = resolved_terrain
                .cell(start_wp.rx, start_wp.ry)
                .map_or(0, |cell| cell.level);
            crate::app::input::camera::cell_centre_world_point(start_wp.rx, start_wp.ry, wp_z)
        } else {

            let (area_x, area_y, area_w, area_h) = crate::app::input::camera::tactical_scroll_rect(
                crate::map::playfield::PlayfieldBounds::from_map_header(&map_data.header),
            );
            (area_x + area_w / 2.0, area_y + area_h / 2.0)
        };
                                                                    let presentation = crate::app::loading::init_helpers::finish_presentation_assets(
        services.gpu,
        services.batch,
        services.asset_manager,
        simulation.as_ref().expect("freshly constructed simulation"),
        &rules,
        &resolved_terrain,
        &lighting_config,
        2,
        tile_atlas,
        manifest,
        overlay_assets,
        house_color_map,
        csf,
        Some(&map_data.ini),
    )?;

                                                                    services
                                                                        .progress
                                                                        .milestone(82)?;
                                                                    services
                                                                        .progress
                                                                        .milestone(86)?;
                                                                    services
                                                                        .progress
                                                                        .milestone(90)?;
                                                                    services
                                                                        .progress
                                                                        .milestone(93)?;
                                                                    services
                                                                        .progress
                                                                        .milestone(96)?;
                                                                    services
                                                                        .progress
                                                                        .milestone(98)?;

                                                                    let theater_name =
                                                                        map_data.header.theater;
                                                                    Ok(FreshMapLoadStep::Complete(Box::new(MapLoadResult {
        pending_atlases,
        scenario: ScenarioLoadInputs {
            campaign_names: None,
            startup,
            map_source,
            map_hash,
            basic: map_data.basic,
            ranking: map_data.ranking,
            terrain_grid: Some(grid),
            resolved_terrain: Some(resolved_terrain),
            simulation,
            overlays: overlays_connected,
            terrain_objects: map_data.terrain_objects,
            house_roster,
            rules: Some(rules),
            map_lighting_config: lighting_config,
            theater_name,
            theater_ext: theater_ext.to_string(),
            sandbox_full_visibility: false,
            opening_view_cell,
            camera_anchor_x,
            camera_anchor_y,
        },
        presentation,

        asset_manager: None,
    })))
                                                                },
                                                            ),
                                                        ))
                                                                },
                                                            ),
                                                        ))
                                                    },
                                                ),
                                            ))
                                        },
                                    )))
                                },
                            )))
                        },
                    )))
                },
            )))
        },
    )))
}

fn select_campaign_named_ini_for_full_init(
    asset_manager: &mut AssetManager,
    campaign: Option<&crate::app::match_bootstrap::PreparedCampaignStartup>,
    current_mode: crate::app::match_runtime::session::SessionMode,
) -> Result<Option<crate::rules::ini_parser::IniFile>> {
    if !matches!(
        current_mode,
        crate::app::match_runtime::session::SessionMode::Campaign
    ) {
        return Ok(None);
    }
    let Some(campaign) = campaign else {
        return Ok(None);
    };
    let mut name = PathBuf::from(campaign.scenario());
    name.set_extension("INI");
    let name = name.to_string_lossy();
    if asset_manager.resolve_ref(&name).is_none() {
        return Ok(None);
    }

    Ok(Some(
        crate::rules::retail_sources::select_ini(asset_manager, &name)
            .map_err(anyhow::Error::msg)?
            .ini,
    ))
}

fn select_tmcj4f_for_full_init(
    asset_manager: &mut AssetManager,
    game_mode: crate::app::match_runtime::session::SessionMode,
    the_team_enabled: bool,
) -> Result<Option<crate::rules::ini_parser::IniFile>> {
    if !should_read_tmcj4f(game_mode, the_team_enabled)
        || asset_manager.resolve_ref("TMCJ4F.INI").is_none()
    {
        return Ok(None);
    }

    crate::rules::retail_sources::select_ini(asset_manager, "TMCJ4F.INI")
        .map(|selected| Some(selected.ini))
        .map_err(anyhow::Error::msg)
}

pub(super) const fn should_read_tmcj4f(
    game_mode: crate::app::match_runtime::session::SessionMode,
    the_team_enabled: bool,
) -> bool {
    matches!(
        game_mode,
        crate::app::match_runtime::session::SessionMode::Skirmish
    ) && the_team_enabled
}

#[cfg(all(test, tests_app))]
#[path = "init_full_init_rules_gate_tests.rs"]
mod full_init_rules_gate_tests;

#[cfg(all(test, tests_app))]
mod random_map_retail_tests {

    use super::*;
    use crate::map::entities::EntityCategory;
    use crate::map::rmg::RmgOptions;

    struct SilentProgress;
    impl crate::app::loading::pump::LoadingProgressSink for SilentProgress {
        fn milestone(&mut self, _percent: u32) -> anyhow::Result<()> {
            Ok(())
        }
    }

    const RETAIL_MAP_TYPES: [i32; 4] = [1, 2, 3, 4];

    const RETAIL_WATER_AMOUNT: i32 = 50;
    const RETAIL_THEATERS: [i32; 2] = [0, 1];

    const MIN_REAL_TILES_PER_MAP: usize = 1_000;

    fn retail_dir() -> Option<PathBuf> {
        let dir = PathBuf::from(std::env::var("RA2_DIR").ok()?);
        dir.is_dir().then_some(dir)
    }

    fn write_seed(options: &RmgOptions, tag: &str) -> (PathBuf, String) {
        let dir = std::env::temp_dir().join(format!("jimao-rmg-retail-{tag}"));
        crate::util::file_system::create_dir_all(&dir).expect("scratch dir");
        let name = format!("{tag}.sed");
        crate::util::file_system::write(dir.join(&name), options.to_sed_bytes(false))
            .expect("write .SED");
        (dir, name)
    }

    #[test]
    #[ignore = "requires RA2_DIR with installed retail RA2/YR assets"]
    fn generated_maps_resolve_every_tile_against_retail_theaters() {
        let Some(ra2) = retail_dir() else {
            panic!("set RA2_DIR to the retail RA2/YR install directory");
        };

        let mut structures_placed = 0usize;
        let mut configurations = 0usize;
        for map_type in RETAIL_MAP_TYPES {
            for theater in RETAIL_THEATERS {
                configurations += 1;
                let tag = format!("t{map_type}-th{theater}");
                let options = RmgOptions {
                    map_type,
                    theater,
                    num_players: 4,
                    seed: 4242,

                    water_amount: RETAIL_WATER_AMOUNT,
                    ..Default::default()
                };
                let (seed_dir, seed_name) = write_seed(&options, &tag);

                let mut asset_manager = AssetManager::new(&ra2, MediaArchiveMode::STOCK_DIGITAL)
                    .expect("AssetManager::new");
                let audio = crate::rules::audio_sources::AudioDefinitions::select(&asset_manager);
                let mut native_rules = crate::rules::retail_sources::load_startup_rules(
                    &asset_manager,
                    std::sync::Arc::clone(audio.sounds()),
                    std::sync::Arc::clone(audio.eva()),
                )
                .expect("retail startup Rules");
                let initial = load_map_initial_with_assets(
                    seed_dir,
                    &mut asset_manager,
                    Some(&mut native_rules),
                    None,
                    Some(&seed_name),
                    None,
                    crate::app::match_runtime::session::SessionMode::Skirmish,
                    crate::rules::retail_sources::AiFile::GameFolder,
                    false,
                    None,
                    &mut SilentProgress,
                )
                .unwrap_or_else(|err| panic!("{tag}: the .SED branch failed: {err}"));

                assert!(
                    !initial.map_data.cells.is_empty(),
                    "{tag}: the generated map has no cells"
                );

                let theater_name = crate::map::rmg::emit::theater_name(theater);
                let data = crate::map::theater::load_theater(&mut asset_manager, theater_name)
                    .unwrap_or_else(|| panic!("{tag}: theater {theater_name} unavailable"));

                let real_tiles: Vec<i32> = initial
                    .map_data
                    .cells
                    .iter()
                    .map(|cell| cell.tile_index)
                    .filter(|index| *index >= 0)
                    .collect();
                assert!(
                    real_tiles.len() > MIN_REAL_TILES_PER_MAP,
                    "{tag}: only {} cell(s) carry a real tile — the resolvability \
                     check below would be vacuous",
                    real_tiles.len()
                );

                let mut unresolved: Vec<i32> = real_tiles
                    .iter()
                    .copied()
                    .filter(|index| !data.lookup.filename(*index).is_some_and(|f| !f.is_empty()))
                    .collect();
                unresolved.sort_unstable();
                unresolved.dedup();
                let mut distinct = real_tiles.clone();
                distinct.sort_unstable();
                distinct.dedup();
                println!(
                    "{tag}: {} cells, {} real tiles ({} distinct), {} unresolved",
                    initial.map_data.cells.len(),
                    real_tiles.len(),
                    distinct.len(),
                    unresolved.len()
                );
                assert!(
                    unresolved.is_empty(),
                    "{tag}: {} distinct tile index(es) do not resolve against {theater_name}: {:?}",
                    unresolved.len(),
                    unresolved
                );

                structures_placed += initial
                    .map_data
                    .entities
                    .iter()
                    .filter(|entity| entity.category == EntityCategory::Structure)
                    .count();
            }
        }

        assert!(
            structures_placed > 0,
            "no neutral tech building was placed on any retail configuration"
        );
        assert_eq!(
            configurations,
            RETAIL_MAP_TYPES.len() * RETAIL_THEATERS.len(),
            "the matrix did not visit every configuration"
        );
        println!(
            "{configurations} retail configurations checked, {structures_placed} neutral \
             structure(s) placed"
        );
    }
}

#[cfg(all(test, tests_app))]
mod milestone_order_tests {

    #[test]
    fn literal_milestones_never_fall_back() {
        let source = include_str!("init.rs");
        let values: Vec<u32> = source
            .match_indices("progress.milestone(")
            .filter_map(|(at, call)| {
                let rest = &source[at + call.len()..];
                rest[..rest.find(')')?].parse().ok()
            })
            .collect();
        assert!(values.len() > 20, "{values:?}");
        assert!(
            values.windows(2).all(|pair| pair[0] <= pair[1]),
            "{values:?}"
        );
    }
}

