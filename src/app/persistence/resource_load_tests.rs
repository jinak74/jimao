use super::*;
use crate::map::source::{LoadedMap, test_support::TestDirectory};
use crate::rules::ini_parser::IniFile;
use crate::rules::retail_ini_fixture::{retail_assets, retail_rules_owner};
use crate::sim::rng::SimRng;
use crate::sim::snapshot::saved_local_view::{SavedLocalView, SavedLocalViewError, SavedPowerBar};
use crate::sim::snapshot::scenario_resources::SavedScenarioResourcesRef;
use crate::util::save_codec;

const LOAD_CLOCK_MS: u64 = 16_000;
const SAVED_ELAPSED_BUCKETS: u32 = 180;
const MISSING_FOLLOW_ID: u64 = 0xBAD_F011;

#[cfg(not(any(feature = "phobos", feature = "jimx")))]
#[test]
#[ignore = "requires JIMAO_VERIFY_PLAYER_SAVE and its matching RA2_DIR"]
fn external_player_save_resumes_and_saves_again() {
    crate::test_fixture::on_game_stack(|| {
        let source =
            std::env::var_os("JIMAO_VERIFY_PLAYER_SAVE").expect("set the input save path");
        let bytes = std::fs::read(&source).expect("read player save");
        let header = GameSnapshot::read_metadata(&bytes).expect("read player save header");
        let directory = TestDirectory::new("external-player-save");
        let repository = SaveRepository::at(directory.path().to_owned());
        let copy = repository.write_named("input.sav", &bytes).unwrap();
        drop(bytes);
        let (_, mut assets) = retail_assets().expect("set RA2_DIR to the matching assets");
        let mut owner = retail_rules_owner(&assets);
        let player = std::cell::Cell::new(None);
        super::release_save_tests::resume_player_file(
            &repository,
            &copy,
            &mut assets,
            &mut owner,
            &MainRng::new(1),
            |runtime| {
                let session = runtime.simulation.session();
                assert_eq!(session.map_name(), header.map_name);
                assert_eq!(session.tick(), header.tick);
                player.set(Some(session.current_house().expect("saved player House")));
                let due = runtime.simulation.take_due_commands();
                runtime
                    .advance_frame_for_tooling(&due, 67)
                    .expect("advance resumed game");
                assert_eq!(runtime.simulation.session().tick(), header.tick + 1);
            },
            |sim| {
                assert_eq!(sim.session().map_name(), header.map_name);
                assert_eq!(sim.session().tick(), header.tick + 1);
                assert_eq!(sim.session().current_house(), player.get());
            },
        );
    });
}

fn map_text(theater: &str, strength: i32, size: u32) -> String {

    format!(
        "[Map]\nTheater={theater}\nSize=0,0,{size},{size}\n\
         LocalSize=0,0,{size},{size}\n\
         [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n\
         [Basic]\nName=Saved {theater} resource fixture\nNewINIFormat=4\n\
         [MTNK]\nStrength={strength}\n\
         [Waypoints]\n7=5005\n\
         [Houses]\n0=Americans\n[Americans]\nColor=Gold\nCountry=Americans\n\
         [Lighting]\nAmbient=0.7\nRed=0.6\nGreen=0.8\nBlue=0.9\nGround=0.125\n"
    )
}

fn bound_saved_world(
    loaded: LoadedMap,
    name: &str,
    assets: &mut AssetManager,
    owner: &mut NativeRulesProcessOwner,
    mode: &IniFile,
    cache: &mut TileVariantSelectorCache,
) -> (SimRuntime, SavedMapMetadata, String) {
    let map = loaded.map;
    let theater = theater::load_scenario_theater(assets, &map.header.theater, &map.ini, false)
        .unwrap()
        .expect("retail saved-world theater");
    let (mut rules, _, fixed_art, _) = owner
        .load_scenario(
            crate::rules::process_owner::NativeScenarioRulesPrefix::NonCampaign(Some(mode)),
            &map.ini,
        )
        .expect("retail Rules/Battle plus authored map")
        .into_parts();
    init_helpers::bind_rules_art_metadata(
        &mut rules,
        &fixed_art,
        assets,
        theater.extension,
        &map.header.theater,
    );
    let overlay_registry = rules.overlay_registry();
    let mut simulation = super::super::tests::load_fixture_simulation(false);
    let terrain = {
        let (mut fill_rng, main_rng) = simulation.terrain_load_draws();
        let mut main_draw = || main_rng.next_u32();
        let mut selector = cache.begin_load(&mut main_draw);
        let mut fill_draw = |min, max| fill_rng.next_range_u32_inclusive(min, max);
        ResolvedTerrainGrid::build_with_variant_selector(
            &map,
            Some(&theater),
            Some(assets),
            Some(&rules.terrain_rules),
            Some(overlay_registry),
            Some(&rules.terrain_object_types),
            true,
            rules.general.cliff_back_impassability,
            &mut fill_draw,
            &mut selector,
        )
    };
    let roots =
        crate::map::resolved_terrain::scheduler_anim_roots(&rules, terrain.tile_animations());
    init_helpers::bind_rules_asset_closure(
        &mut rules,
        &roots,
        &[],
        assets,
        theater.extension,
        &map.header.theater,
        crate::rules::terrain_asset_catalog::TerrainAssetLoadPhase::Saved,
    )
    .expect("retail simulation asset closure");
    let roster =
        crate::map::houses::parse_house_roster(&map.ini, &rules.color_schemes, Some(&rules));
    let lighting = crate::map::lighting::parse_lighting(&map.ini);

    let mut campaign_names = crate::rules::campaign_loading::CampaignScenarioNames::default();
    campaign_names.apply_ini(
        &IniFile::from_str("[saved.map]\nUIName=NAME:SAVED\n"),
        "saved.map",
        &crate::assets::csf_file::test_csf(&[
            ("NAME:SAVED", "Retained mission name"),
            ("NAME:SAVEDSav", "Retained save title"),
        ]),
    );
    let metadata = SavedMapMetadata::capture(
        map.ini.content_hash(),
        &loaded.source,
        &map.basic,
        &map.ranking,
        &campaign_names,
        &map.terrain_objects,
        &roster,
        &roster.color_map(),
        &lighting,
        SAVED_ELAPSED_BUCKETS,
        Some("Saved player"),
        [6, -2],
        true,
    );

    simulation.pause_scenario_for_test(0);
    simulation.pause_scenario_for_test(0);
    simulation
        .session_mut_for_test()
        .set_map_name_for_test(name.into());
    simulation
        .session_mut_for_test()
        .install_waypoints(&map.waypoints);
    simulation
        .session_mut_for_test()
        .set_theater_for_test(map.header.theater.clone());
    simulation
        .session_mut_for_test()
        .set_map_width_for_test(terrain.width());
    simulation
        .session_mut_for_test()
        .set_map_height_for_test(terrain.height());
    simulation.session_mut_for_test().set_tick_for_test(91);
    simulation
        .session_mut_for_test()
        .set_binary_frame_for_test(92);
    simulation.session_mut_for_test().set_lighting_for_test(
        crate::sim::scenario_session::ScenarioLightingState::from_map(
            &crate::map::lighting::parse_lighting_profiles(&map.ini),
        ),
    );
    simulation.install_playfield_from_map_header(&map.header);
    *simulation.overlay_grid_mut_for_test() = Some(crate::sim::overlay_grid::OverlayGrid::new(
        terrain.width(),
        terrain.height(),
    ));
    simulation.install_resolved_terrain_for_new_map(terrain.clone());
    let clear = theater.rmg_tiles.clear_tile.expect("retail ClearTile");
    assert!(
        theater.lookup.variant_count(clear) > 0,
        "fixture reaches the native variant selector"
    );
    let clear_file = theater
        .lookup
        .filename(i32::from(clear))
        .unwrap()
        .to_owned();
    (
        SimRuntime {
            simulation,
            resources: SimResources {
                rules,
                terrain_template: Some(terrain),
            }
            .into(),
        },
        metadata,
        clear_file,
    )
}

fn saved_radar_for_fixture() -> crate::sim::snapshot::saved_local_view::SavedRadarEvents {
    let mut saved = crate::render::radar::saved_radar_fixture();

    let offset = saved.last_advanced_frame.unwrap() - 91;
    saved.last_advanced_frame = Some(91);
    for event in &mut saved.events {
        event.created_frame -= offset;
        event.phase_started_frame = event.phase_started_frame.map(|frame| frame - offset);
    }
    saved
}

fn lookup(assets: &AssetManager, name: &str) -> Option<(String, i32, Vec<u8>)> {
    assets.resolve_ref(name).map(|source| {
        (
            source.source_archive.to_owned(),
            source.entry_id,
            source.bytes.to_vec(),
        )
    })
}

fn assert_next_fill_reads_no_saved_theater(
    prepared: &PreparedSavedResources,
    process_cache: &TileVariantSelectorCache,
) {
    assert_ne!(prepared.theater.rmg_tiles.water_set, Some(0));
    let mut adopted = process_cache.detached();
    adopted
        .adopt_prepared(prepared.tile_cache.detached())
        .unwrap();
    let mut main = || panic!("Fill must not draw Main");
    let mut next_map = adopted.begin_load(&mut main);
    let mut first_variant = |_, _| 0;
    assert_eq!(next_map.draw_fill_tile_index(false, &mut first_variant), 0);
    assert_eq!(
        next_map.draw_fill_tile_index(true, &mut first_variant),
        0,
        "next map Water Fill must not read the loaded theater",
    );
}

struct IncomingSave {
    root: std::path::PathBuf,
    assets: AssetManager,
    owner: NativeRulesProcessOwner,
    mode: IniFile,
    directory: TestDirectory,
    source_path: std::path::PathBuf,
    warm_cache: TileVariantSelectorCache,
    incoming: SimRuntime,
    map: SavedMapMetadata,
    incoming_file: String,
    rules_hash: u64,
    bytes: Vec<u8>,
    bad_follow: Vec<u8>,
    bad_rules: Vec<u8>,
    incoming_lookup: (String, i32, Vec<u8>),
    repository: SaveRepository,
}
