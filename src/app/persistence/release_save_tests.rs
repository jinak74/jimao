use super::*;
use crate::map::source::test_support::TestDirectory;
use crate::rules::ini_parser::IniFile;
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::snapshot::scenario_resources::SavedScenarioResourcesRef;

const TUNNEL_FIXTURE: &str = "v0.3.9-tunnel";
const ALPHA_FIXTURE: &str = "v0.4.0-alpha";
const SEQUENCE_FIXTURE: &str = "v0.4.0-sequence";
const IMAGE_FIXTURE: &str = "main-eb05f451e-images";

fn prepare(
    repository: &SaveRepository,
    path: &std::path::Path,
    assets: &mut AssetManager,
    owner: &NativeRulesProcessOwner,
    main: &MainRng,
) -> PreparedSavedResources {
    let bytes = repository.read(path).unwrap();
    let view = SavedGamePreparationView {
        repository,
        current_simulation: None,
        frontend_main: main,
        rules_owner: owner,
        launch_dir: None,
        tile_cache: &TileVariantSelectorCache::default(),
        lighting: &crate::app::presentation::lighting::MatchLighting::default(),
        load_clock: &|| 1000,
    };
    let loaded = assets
        .prepare_saved_load(|assets| PreparedSavedGame::prepare_resources(&bytes, &view, assets))
        .unwrap_or_else(|error| panic!("restoring {}: {error}", path.display()));
    let header = GameSnapshot::read_header(&bytes).unwrap();
    if header.envelope_version == EXACT_OFFLINE_SAVE_ENVELOPE
        && header.rules_hash != crate::sim::snapshot::migration::CONVERTED_RULES_HASH
    {
        assert_eq!(loaded.resources.rules.simulation_config_hash(), header.rules_hash);
    }
    loaded
}

fn fixture_owner() -> NativeRulesProcessOwner {
    NativeRulesProcessOwner::from_cold_start_sources(
        IniFile::from_str("[VehicleTypes]\n0=APC\n[APC]\nStrength=100\nSpeed=4\n"),
        None,
        IniFile::from_str(""),
        Default::default(),
        Default::default(),
    )
    .unwrap()
}

fn keep_fixture_apcs_alive(sim: &mut Simulation) {
    assert!(sim.session().game_options().short_game);
    let player = sim.session().current_house().expect("saved APC house");
    let house = sim.houses_mut_for_test().get_mut(&player).unwrap();
    assert_eq!(house.tracking().buildings(), 0);
    house.make_multiplay_passive();
}

pub(super) fn resume_player_file(
    repository: &SaveRepository,
    source: &std::path::Path,
    assets: &mut AssetManager,
    owner: &mut NativeRulesProcessOwner,
    main: &MainRng,
    advance: impl FnOnce(&mut SimRuntime),
    verify: impl Fn(&Simulation),
) {
    let original = repository.read(source).unwrap();
    let header = GameSnapshot::read_metadata(&original).unwrap();
    let path = if header.is_compatible() {
        source.to_owned()
    } else {
        assert!(
            SaveRepository::can_migrate(&header),
            "{} is unavailable in the load menu",
            source.display()
        );
        let name = " 전역 / 이어하기? ";
        let path = repository.migrate_to_slot(source, name, None).unwrap();
        assert_eq!(path.parent(), Some(repository.directory()));
        let filename = path.file_name().unwrap().to_str().unwrap();
        let timestamp = filename
            .strip_prefix(&format!("save_전역 _ 이어하기__tick{}_", header.tick))
            .and_then(|name| name.strip_suffix(".bin"))
            .expect("ordinary new save filename");
        assert!(timestamp.parse::<u64>().is_ok());
        assert!(
            repository.read(source).unwrap() == original,
            "source changed during conversion"
        );
        let mut backups = std::fs::read_dir(repository.directory().join("backups")).unwrap();
        let backup = backups.next().unwrap().unwrap().path();
        assert!(backups.next().is_none());
        assert!(
            repository.read(&backup).unwrap() == original,
            "backup differs from source"
        );
        let converted = repository.read(&path).unwrap();
        let converted_header = GameSnapshot::read_header(&converted).unwrap();
        assert_eq!(converted_header.description, name);
        if matches!(
            header.layout,
            0xFD30_A463
                | 0x9BB2_0D64
                | 0xFD54_FFFF
                | 0xCADF_6067
                | 0xD6C7_5D57
                | 0xAFC7_F643
                | 0x82C3_2EA4
                | 0xF612_7DC1
        ) {

            let original_body =
                &original[crate::util::save_codec::serialize(&header).unwrap().len()..];
            let converted_body =
                &converted[crate::util::save_codec::serialize(&converted_header)
                    .unwrap()
                    .len()..];
            let mut source = original_body.iter().copied().peekable();
            for byte in converted_body {
                if source.next_if_eq(byte).is_none() {
                    assert_eq!(*byte, 0, "conversion changed the historical world");
                }
            }
            assert!(source.next().is_none(), "conversion truncated the world");
        }
        assert!(
            repository
                .browser_entries()
                .iter()
                .any(|(row, _)| { row.path == path && row.header.description == name })
        );
        path
    };
    let mut loaded = prepare(repository, &path, assets, owner, main);
    let dummy = SharedCellDummy::fresh();
    let selector = loaded.tile_cache.selector();
    let (mut simulation, presented) = loaded.world.into_committed(dummy.clone(), main);
    simulation.bind_tile_variant_selector(selector.clone());
    let template = loaded.resources.terrain_template.as_mut().unwrap();
    template.bind_shared_cell_dummy(dummy);
    template.bind_tile_variant_selector(selector);
    let mut runtime = SimRuntime {
        simulation,
        resources: loaded.resources.into(),
    };
    let mut input = crate::app::input::state::MatchInputState::new(Default::default());
    let mut gadgets = Default::default();
    loaded.local_view.commit_into(&mut input, &mut gadgets);
    let tab = crate::app::sidebar_projection::loaded_active_tab(presented.sidebar_order.as_ref());
    let mut sidebar = crate::app::sidebar_projection::SidebarProjectionState::default();
    sidebar.model.restore_order(presented.sidebar_order);
    let terrain = runtime.simulation.resolved_terrain().unwrap();
    let mut grid = crate::app::presentation::lighting::rebuild_lighting_grid_from_sim(
        terrain,
        loaded.map.lighting(),
        Some(&runtime.simulation),
        2,
    );
    grid.stage_saved_local_lighting(&loaded.lighting, loaded.scheme_normal_rgb);
    let mut lighting = crate::app::presentation::lighting::MatchLighting::default();
    lighting.install(
        grid,
        loaded.map.lighting().clone(),
        2,
        Some((terrain, &runtime.simulation)),
        None,
    );
    lighting.restore_anim_intensities(presented.anim_intensities);
    advance(&mut runtime);
    let sim = &runtime.simulation;
    let mut view = input
        .capture_saved_local_view(sim, &runtime.resources.rules, &gadgets)
        .unwrap();
    view.set_power_bar(loaded.power_bar_anim.saved());
    view.set_credits_counter(loaded.credits_counter);
    view.set_radar_housing(loaded.radar_housing);
    view.set_radar_events(loaded.radar_events.saved());
    let (cell_lighting, anim_intensities) = lighting.saved_at(sim);
    view.set_lighting(cell_lighting);
    let terrain = runtime
        .resources
        .terrain_template
        .as_ref()
        .unwrap()
        .capture_user_saved_template(sim.resolved_terrain().unwrap())
        .unwrap();
    let resources = SavedScenarioResourcesRef::capture(
        &runtime.resources,
        &loaded.processed_rules,
        owner.fixed_art().content_hash(),
        terrain,
        loaded.map,
    );
    let order = sidebar
        .model
        .saved_order()
        .map(|saved| saved.with_active_tab(tab.tab_index() as u8));
    let bytes = GameSnapshot::save_validated_with_presentation(
        sim,
        header.map_hash,
        runtime.resources.rules.simulation_config_hash(),
        "resumed",
        123,
        &presented.sinking_waterlines,
        &anim_intensities,
        order.as_ref(),
        presented.tactical_view.as_ref(),
        Some(&view),
        Some(&resources),
    )
    .unwrap();
    assert!(GameSnapshot::read_header(&bytes).unwrap().is_compatible());
    let path = repository.write_named("resumed.sav", &bytes).unwrap();
    owner.install_saved_scenario_rules(loaded.processed_rules);
    verify(
        &prepare(repository, &path, assets, owner, main)
            .world
            .simulation,
    );
}
