use super::{DEFAULT_SIM_SEED, Simulation};
use crate::sim::rng::SimRng;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::world::sim_state_access::initialize_random_number_system;
use crate::sim::world::sim_state_access::install_fresh_process_main;
use crate::sim::world::sim_state_access::install_mapgen_continuation;
use crate::sim::world::sim_state_access::install_session_admission;
use crate::sim::world::sim_state_access::install_session_mode;
use crate::sim::world::sim_state_access::install_terrain_load_advanced_scenario_rng;
use crate::sim::world::sim_state_access::install_variant_advanced_main_rng;
use crate::sim::world::sim_state_access::retain_process_state_for_load;
use crate::sim::world::sim_state_access::rng_state;
use crate::sim::world::sim_state_access::rng_views;

const RNG_INDEX_B_START: i32 = 0x67;

fn hex_nibble(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

fn decode_hex_fixture(text: &str) -> Vec<u8> {
    let mut nibbles = Vec::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_whitespace() {
            continue;
        }
        nibbles.push(hex_nibble(byte).expect("fixture contains non-hex data"));
    }
    assert_eq!(nibbles.len() % 2, 0, "fixture has an odd hex digit count");
    nibbles
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| (pair[0] << 4) | pair[1])
        .collect()
}

fn assert_native_rng_state(rng: &SimRng, native_hex: &str, label: &str) {
    let actual = decode_hex_fixture(&rng.native_state_hex());
    let expected = decode_hex_fixture(native_hex);
    assert_eq!(expected.len(), 0x3F4, "{label}: native Random object size");
    assert_eq!(actual[0], expected[0], "{label}: disabled byte");

    assert_eq!(
        &actual[4..],
        &expected[4..],
        "{label}: complete logical state"
    );
}

fn assert_native_rng_streams(sim: &Simulation, native: &serde_json::Value, label: &str) {
    let main = sim.main_rng.clone();
    for (name, rng) in [
        ("scenario", &sim.scenario_rng),
        ("main", &main),
        ("mapgen", &sim.mapgen_rng),
    ] {
        assert_native_rng_state(
            rng,
            native[name].as_str().unwrap(),
            &format!("{label}/{name}"),
        );
    }
}

fn tick(sim: &mut Simulation) {
    sim.advance_tick(&[], None, None, None, 67);
}

#[test]
fn both_streams_seed_byte_identically() {
    for &seed in &[0u64, 1, DEFAULT_SIM_SEED, u32::MAX as u64] {
        let sim = Simulation::with_seed(seed);
        assert_eq!(
            sim.scenario_rng.state(),
            sim.main_rng.state(),
            "scenario and main streams must seed byte-identically for seed {seed:#x}"
        );

        assert_eq!(sim.scenario_rng.index_b(), RNG_INDEX_B_START);
        assert_eq!(sim.main_rng.index_b(), RNG_INDEX_B_START);

        let fresh = SimRng::new(seed);
        assert_eq!(sim.scenario_rng.state(), fresh.state());
    }
}

#[test]
fn drawing_scenario_leaves_main_untouched() {
    let seed = 1234u64;
    let mut sim = Simulation::with_seed(seed);
    let fresh = SimRng::new(seed);
    let mapgen_before = sim.mapgen_rng.state();

    for _ in 0..32 {
        sim.scenario_rng.next_u32();
    }
    assert_eq!(
        sim.main_rng.state(),
        fresh.state(),
        "drawing only from the scenario stream must not advance main"
    );
    assert_ne!(
        sim.scenario_rng.state(),
        fresh.state(),
        "scenario stream must have advanced"
    );
    assert_eq!(
        sim.mapgen_rng.state(),
        mapgen_before,
        "drawing only from the scenario stream must not advance MapGen"
    );
}

#[test]
fn gsi_04_02_terrain_load_handoffs_install_scenario_and_main_independently() {
    let seed = 0x1234_5678u64;
    let mut sim = Simulation::with_seed(seed);
    let fresh = SimRng::new(seed).logical_state();

    let mut fill_scenario = SimRng::new(seed);
    for _ in 0..10 {
        let _ = fill_scenario.next_range_u32_inclusive(0, 3);
    }
    let expected_scenario = fill_scenario.logical_state();
    install_terrain_load_advanced_scenario_rng(&mut sim.scenario_rng, fill_scenario);
    assert_eq!(sim.scenario_rng.logical_state(), expected_scenario);
    assert_eq!(sim.main_rng.logical_state(), fresh);

    let mut selector_main = SimRng::new(seed);
    for _ in 0..128 {
        let _ = selector_main.next_u32();
    }
    let expected_main = selector_main.logical_state();
    install_variant_advanced_main_rng(&mut sim.main_rng, selector_main);
    assert_eq!(sim.scenario_rng.logical_state(), expected_scenario);
    assert_eq!(sim.main_rng.logical_state(), expected_main);
}

#[test]
fn scenario_accessors_route_to_the_scenario_stream() {
    let accessors: [(&str, fn(&mut Simulation) -> &mut SimRng); 3] = [
        ("bridge_rng", Simulation::bridge_rng),
        ("particle_rng", Simulation::particle_rng),
        ("superweapon_rng", Simulation::superweapon_rng),
    ];
    for (name, accessor) in accessors {
        let seed = 7u64;
        let mut sim = Simulation::with_seed(seed);
        let fresh = SimRng::new(seed);
        accessor(&mut sim).next_u32();
        assert_ne!(
            sim.scenario_rng.state(),
            fresh.state(),
            "{name} must advance the scenario stream"
        );
        assert_eq!(
            sim.main_rng.state(),
            fresh.state(),
            "{name} must NOT advance the main stream"
        );
    }
}

#[test]
fn offline_only_the_scenario_stream_reaches_the_state_hash() {
    let mut sim = Simulation::with_seed(99);
    let before = sim.state_hash();
    sim.main_rng.next_u32();
    assert_eq!(
        sim.state_hash(),
        before,
        "process-global Main state is outside the authoritative world hash"
    );

    let mut sim = Simulation::with_seed(99);
    let before_rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    let before_hash = sim.state_hash();
    sim.mapgen_rng.next_u32();
    let after_rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    assert_eq!(
        after_rng.scenario, before_rng.scenario,
        "advancing MapGen must not move the Scenario stream"
    );
    assert_eq!(
        after_rng.main, before_rng.main,
        "advancing MapGen must not move the Main stream"
    );
    assert_ne!(
        after_rng.mapgen, before_rng.mapgen,
        "the MapGen stream must advance"
    );
    assert_eq!(
        sim.state_hash(),
        before_hash,
        "process-global MapGen state is outside the authoritative world hash"
    );

    sim.scenario_rng.next_u32();
    assert_ne!(
        sim.state_hash(),
        before_hash,
        "advancing the scenario stream must change the world hash"
    );
}

#[test]
fn network_start_discards_local_mapgen_history() {
    use crate::sim::scenario_session::ScenarioGameMode;

    for mode in [ScenarioGameMode::Lan, ScenarioGameMode::Jol] {
        let mut cold = Simulation::with_seed(42);
        let mut warm = Simulation::with_seed(42);
        install_mapgen_continuation(&mut warm.mapgen_rng, SimRng::new(71).mapgen_continuation());
        warm.mapgen_rng.next_high_two_bits();
        install_session_mode(&mut cold.session, &mut cold.mapgen_rng, mode);
        install_session_mode(&mut warm.session, &mut warm.mapgen_rng, mode);
        assert_eq!(
            rng_state(&warm.scenario_rng, &warm.main_rng, &warm.mapgen_rng),
            rng_state(&cold.scenario_rng, &cold.main_rng, &cold.mapgen_rng)
        );
        assert_eq!(warm.state_hash(), cold.state_hash());

        warm.mapgen_rng.next_high_two_bits();
        let continued = rng_state(&warm.scenario_rng, &warm.main_rng, &warm.mapgen_rng).mapgen;
        install_session_mode(&mut warm.session, &mut warm.mapgen_rng, mode);
        assert_eq!(
            rng_state(&warm.scenario_rng, &warm.main_rng, &warm.mapgen_rng).mapgen,
            continued
        );
    }
}

#[test]
fn network_state_hash_includes_the_mapgen_cursor() {
    let mut sim = Simulation::with_seed(42);
    sim.install_session_mode(crate::sim::scenario_session::ScenarioGameMode::Lan);
    let before = sim.state_hash();
    sim.main_rng.next_u32();
    assert_eq!(
        sim.state_hash(),
        before,
        "local audio stays outside lockstep"
    );
    sim.mapgen_rng.next_high_two_bits();
    assert_ne!(
        sim.state_hash(),
        before,
        "bridge repair's cursor is shared state"
    );
}

#[test]
fn snapshot_load_resets_scenario_and_omits_process_globals() {
    let mut sim = Simulation::with_seed(0xABCD_1234);
    for _ in 0..11 {
        sim.scenario_rng.next_u32();
    }
    for _ in 0..7 {
        sim.main_rng.next_u32();
    }
    *sim.mapgen_rng = SimRng::new(99);
    for _ in 0..3 {
        sim.mapgen_rng.next_u32();
    }

    let scenario_before = sim.scenario_rng.state();
    let main_before = sim.main_rng.state();
    let mapgen_before = sim.mapgen_rng.state();
    let process_placeholder = SimRng::new(0).state();
    assert_ne!(scenario_before, process_placeholder);
    assert_ne!(main_before, process_placeholder);
    assert_ne!(mapgen_before, process_placeholder);

    let bytes = GameSnapshot::save(&sim, 0, 0, "rng_test", 0);
    let loaded = GameSnapshot::load(&bytes).expect("snapshot load");
    let restored = loaded.sim;

    assert_eq!(
        restored.scenario_rng.state(),
        process_placeholder,
        "native load reseeds Scenario->Random with zero after reading its saved bytes"
    );
    assert_eq!(
        restored.main_rng.state(),
        process_placeholder,
        "Main is process-global and must not be restored from Scenario data"
    );
    assert_eq!(
        restored.mapgen_rng.state(),
        process_placeholder,
        "MapGen is process-global and must not be restored from Scenario data"
    );
}

#[test]
fn determinism_both_streams_match_across_ticks() {
    let seed = DEFAULT_SIM_SEED;
    let mut sim_a = Simulation::with_seed(seed);
    let mut sim_b = Simulation::with_seed(seed);
    for _ in 0..40 {
        tick(&mut sim_a);
        tick(&mut sim_b);
        assert_eq!(
            sim_a.state_hash(),
            sim_b.state_hash(),
            "world hash must match each tick"
        );
        assert_eq!(
            sim_a.scenario_rng.state(),
            sim_b.scenario_rng.state(),
            "scenario streams must match each tick"
        );
        assert_eq!(
            sim_a.main_rng.state(),
            sim_b.main_rng.state(),
            "main streams must match each tick"
        );
    }
}

#[test]
fn production_in_scenario_load_retains_live_seed_main_and_mapgen() {
    let mut saved = Simulation::with_seed(0xABCD_1234);
    for _ in 0..11 {
        saved.scenario_rng.next_u32();
    }

    let saved_seed = saved.session.seed();
    let saved_scenario = saved.scenario_rng.state();
    let reset_scenario = SimRng::new(0).state();
    assert_ne!(saved_scenario, reset_scenario);
    let bytes = GameSnapshot::save(&saved, 0, 0, "rng_test", 0);

    let mut live = Simulation::with_seed(0x7654_3210);
    for _ in 0..3 {
        live.scenario_rng.next_u32();
    }
    for _ in 0..7 {
        live.main_rng.next_u32();
    }
    *live.mapgen_rng = SimRng::new(99);
    for _ in 0..3 {
        live.mapgen_rng.next_u32();
    }

    let live_seed = live.session.seed();
    assert_ne!(live_seed, saved_seed);
    let live_scenario = live.scenario_rng.state();
    let live_main = live.main_rng.state();
    let live_mapgen = live.mapgen_rng.state();

    let mut restored = GameSnapshot::load(&bytes).expect("snapshot load").sim;
    retain_process_state_for_load(
        &mut restored.substrate.raw_cell_occupation,
        &mut restored.session,
        &mut restored.main_rng,
        &mut restored.mapgen_rng,
        &mut restored.resolved_terrain,
        &mut restored.shared_cell_dummy,
        crate::sim::world::SnapshotProcessState::Live(&live),
    );
    assert_eq!(
        restored.scenario_rng.state(),
        reset_scenario,
        "Scenario must be reseeded with zero after its saved bytes are read"
    );
    assert_ne!(restored.scenario_rng.state(), saved_scenario);
    assert_ne!(restored.scenario_rng.state(), live_scenario);
    assert_eq!(
        restored.session.seed(),
        live_seed,
        "in-scenario load must retain the live process-global seed"
    );
    assert_eq!(
        restored.main_rng.state(),
        live_main,
        "Main must retain the live pre-load process cursor"
    );
    assert_eq!(
        restored.mapgen_rng.state(),
        live_mapgen,
        "MapGen must retain the live pre-load process cursor"
    );
}

#[test]
fn direct_reseed_updates_scenario_and_main_even_with_non_stock_rules() {
    use crate::rules::rule_policy::AllowWinTagsPolicy;
    use crate::sim::scenario_session::ScenarioGameMode;

    let mut sim = Simulation::with_seed(7);
    let mode = ScenarioGameMode::Skirmish;
    let policy = mode
        .stock_rule_policy(None)
        .with_allow_win_tags(AllowWinTagsPolicy::RequireClear);
    install_session_admission(&mut sim.session, &mut sim.mapgen_rng, mode, None, policy);
    for _ in 0..5 {
        sim.mapgen_rng.next_u32();
    }
    let before = sim.mapgen_rng.logical_state();
    initialize_random_number_system(
        &mut sim.session,
        &mut sim.scenario_rng,
        &mut sim.main_rng,
        99,
    );
    assert_eq!(sim.mapgen_rng.logical_state(), before);
    assert_eq!(sim.session.seed(), 99);
    assert_eq!(
        sim.scenario_rng.logical_state(),
        SimRng::new(99).logical_state()
    );
    assert_eq!(
        sim.main_rng.logical_state(),
        SimRng::new(99).logical_state()
    );
}

#[test]
fn in_scenario_load_retains_main_callback_draws_after_prepare_and_commit() {

    let process = crate::sim::rng::MainRng::new(0x2A61);
    let callback = process.draws();
    let live = Simulation::with_seed(0x2A61);
    let mut reference = SimRng::new(0x2A61);
    let bytes = GameSnapshot::save(&live, 0, 0, "main-capability", 0);
    let mut prepared = GameSnapshot::load(&bytes).unwrap().sim;
    retain_process_state_for_load(
        &mut prepared.substrate.raw_cell_occupation,
        &mut prepared.session,
        &mut prepared.main_rng,
        &mut prepared.mapgen_rng,
        &mut prepared.resolved_terrain,
        &mut prepared.shared_cell_dummy,
        super::SnapshotProcessState::Live(&live),
    );
    let scenario = prepared.scenario_rng.logical_state();
    let mapgen = prepared.mapgen_rng.logical_state();

    assert_eq!(prepared.main_rng.next_u32(), reference.next_u32());
    assert_eq!(
        live.main_rng.logical_state(),
        SimRng::new(0x2A61).logical_state()
    );
    assert_eq!(process.logical_state(), SimRng::new(0x2A61).logical_state());

    install_fresh_process_main(&prepared.main_rng, &process);
    assert_eq!(process.logical_state(), reference.logical_state());
    assert_eq!(prepared.main_rng.logical_state(), reference.logical_state());
    let mut world = reference.clone();
    drop(live);
    let (callback, late_draw) = std::thread::spawn(move || {
        let draw = callback.ranged(0, 4);
        (callback, draw)
    })
    .join()
    .unwrap();
    assert_eq!(late_draw, reference.next_range_i32_inclusive(0, 4));
    assert_eq!(callback.next_u32(), reference.next_u32());

    assert_eq!(prepared.main_rng.logical_state(), world.logical_state());
    assert_eq!(prepared.main_rng.next_u32(), world.next_u32());
    assert_eq!(prepared.main_rng.logical_state(), world.logical_state());
    assert_eq!(prepared.scenario_rng.logical_state(), scenario);
    assert_eq!(prepared.mapgen_rng.logical_state(), mapgen);
}
