use super::*;
use crate::map::entities::{EntityCategory, MapEntity};
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::pathfinding::PathGrid;
use crate::sim::replay::{ReplayHeader, ReplayLog, ReplayRunner};
use crate::sim::world::sim_frame_upkeep::hash_state_every;
use crate::sim::world::sim_navigation_rebuild::rebuild_dynamic_navigation;
use std::collections::BTreeSet;

const BRIDGE_HARNESS_SEED: u64 = 0x0B21_D6E5_C0DE;
const BRIDGE_HARNESS_TICKS: u64 = 200;
const BRIDGE_HARNESS_TICK_MS: u32 = 67;

const GRID_W: u16 = 64;
const GRID_H: u16 = 64;

const SPAN_Y: u16 = 20;

const APPROACH_LEVEL: u8 = 4;

const GORGE_LEVEL: u8 = 0;

const APPROACH_A_X: u16 = 14;

const ENTRY_RAMP_X: u16 = 15;

const DECK_FIRST_X: u16 = 16;
const DECK_LAST_X: u16 = 23;

const EXIT_RAMP_X: u16 = 24;

const APPROACH_B_X: u16 = 25;

const HIGH_BRIDGE_SET_START: u16 = 1000;

const HIGH_BRIDGE_EW_OFFSET: u16 = 6;
const HIGH_BRIDGE_EW_SUB_TILE: u8 = 4;

const MIN_DISTINCT_DECK_CELLS: usize = 6;

fn bridge_harness_final_hash(ares: bool) -> u64 {
    if ares {
        0xA06F_A011_54C1_FA40
    } else {
        0x0D31_C373_DA29_2EB6
    }
}

fn bridge_ini() -> IniFile {

    IniFile::from_str(
        "[Clear]\nFoot=100%\nTrack=100%\nWheel=100%\nHover=100%\nFloat=0%\nAmphibious=100%\nBuildable=yes\n\n\
         [Road]\nTrack=100%\n\n\
         [InfantryTypes]\n0=E1\n\n\
         [VehicleTypes]\n0=MTNK\n\n\
         [AircraftTypes]\n\n\
         [BuildingTypes]\n\n\
         [E1]\nImage=GI\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\nStrength=125\nArmor=flak\nSpeed=4\nPrimary=M60\n\n\
         [MTNK]\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nStrength=300\nArmor=heavy\nSpeed=6\nPrimary=105mm\n\n\
         [M60]\nDamage=25\nROF=20\nRange=5\nWarhead=SA\n\n\
         [105mm]\nDamage=65\nROF=50\nRange=6\nWarhead=AP\n\n\
         [SA]\nVerses=100%,100%,100%,90%,70%,25%,100%,25%,25%,0%,0%\n\n\
         [AP]\nVerses=100%,100%,90%,75%,75%,75%,60%,30%,20%,0%,0%\n",
    )
}

fn bridge_rules() -> RuleSet {
    let ini = bridge_ini();

    let art = IniFile::from_str(crate::rules::retail_ini_fixture::GI_ART_EXCERPT);
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    rules
}

fn is_gorge_column(x: u16) -> bool {
    (DECK_FIRST_X..=DECK_LAST_X).contains(&x)
}

fn bridge_grid() -> PathGrid {
    let mut grid = PathGrid::new(GRID_W, GRID_H);
    for y in 0..GRID_H {
        for x in 0..GRID_W {
            if is_gorge_column(x) {

                grid.set_cell_for_test(x, y, GORGE_LEVEL, false, false);
                grid.set_blocked(x, y, true);
            } else {

                grid.set_cell_for_test(x, y, APPROACH_LEVEL, false, false);
            }
        }
    }

    for ramp_x in [ENTRY_RAMP_X, EXIT_RAMP_X] {
        grid.set_bridge_cell_decoupled_for_test(
            ramp_x,
            SPAN_Y,
            APPROACH_LEVEL,
            false,
            true,
            APPROACH_LEVEL,
            true,
        );
    }

    for x in DECK_FIRST_X..=DECK_LAST_X {
        grid.set_bridge_cell_decoupled_for_test(
            x,
            SPAN_Y,
            GORGE_LEVEL,
            true,
            true,
            APPROACH_LEVEL,
            true,
        );
    }

    grid
}

fn bridge_resolved_terrain(
    grid: &PathGrid,
    rules: &RuleSet,
) -> crate::map::resolved_terrain::ResolvedTerrainGrid {
    use crate::map::bridge_facts::{
        BRIDGE_FLAG_STRUCTURAL, BRIDGE_FLAG_TRANSITION, BridgeCellFacts,
    };
    use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
    use crate::rules::terrain_rules::LandType;
    let clear_costs = rules
        .terrain_rules
        .semantics_for_land_type(LandType::Clear.as_index())
        .expect("fixture authors Clear terrain costs")
        .speed_costs;
    let mut cells = Vec::with_capacity(usize::from(GRID_W) * usize::from(GRID_H));
    for ry in 0..GRID_H {
        for rx in 0..GRID_W {
            let path = grid.cell(rx, ry).unwrap();
            let flags = if path.bridge_structural {
                BRIDGE_FLAG_STRUCTURAL
            } else {
                0
            } | if path.transition {
                BRIDGE_FLAG_TRANSITION
            } else {
                0
            };
            let mut cell = ResolvedTerrainCell {
                level: path.ground_level,
                tileset_index: None,
                speed_costs: clear_costs,
                ground_walk_blocked: !path.ground_walkable,
                base_ground_walk_blocked: !path.ground_walkable,
                base_build_blocked: !path.ground_walkable,
                base_speed_costs: clear_costs,

                has_bridge_deck: path.bridge_walkable && flags & BRIDGE_FLAG_STRUCTURAL != 0,
                bridge_walkable: path.bridge_walkable,
                bridge_transition: path.transition,
                bridge_deck_level: path.bridge_deck_level,
                bridge_facts: BridgeCellFacts {
                    raw_flags: flags,
                    ..Default::default()
                },
                ..crate::map::resolved_terrain::test_flat_cell(rx, ry)
            };

            if ry == SPAN_Y && (rx == ENTRY_RAMP_X || rx == EXIT_RAMP_X) {
                cell.final_tile_index = i32::from(HIGH_BRIDGE_SET_START + HIGH_BRIDGE_EW_OFFSET);
                cell.final_sub_tile = HIGH_BRIDGE_EW_SUB_TILE;
            }
            cells.push(cell);
        }
    }
    let mut terrain = ResolvedTerrainGrid::from_cells(GRID_W, GRID_H, cells);
    terrain.test_set_high_bridge_set_starts(Some(HIGH_BRIDGE_SET_START), None);
    terrain
}

fn unit(owner: &str, type_id: &str, cx: u16, cy: u16, cat: EntityCategory) -> MapEntity {
    MapEntity {
        owner: owner.to_string(),
        type_id: type_id.to_string(),
        health: 256,
        cell_x: cx,
        cell_y: cy,
        facing: 64,
        category: cat,
        sub_cell: 0,
        veterancy: Some(0),
        high: false,
        mission: None,
        recruitable_a: true,
        recruitable_b: true,
        group: -1,
        follows: None,
        structure_columns: Default::default(),
        structure_ai_sellable: false,
        structure_ai_repairable: false,
        structure_online: true,
        trigger_tag: None,
    }
}

fn seed_bridge_scenario(sim: &mut Simulation, rules: &RuleSet) {
    *sim.resolved_terrain = Some(bridge_resolved_terrain(&bridge_grid(), rules));

    *sim.playfield_bounds = Some(crate::map::playfield::PlayfieldBounds::from_raw_local_size(
        16,
        64,
        [2, 2, 12, 56],
    ));

    *sim.playfield_size_height = Some(64);
    *sim.bridge_state = Some(
        crate::sim::bridge_state::BridgeRuntimeState::from_resolved_terrain_with_map_size(
            sim.resolved_terrain.as_ref().unwrap(),
            true,
            rules.bridge_rules.strength,
            (16, 64),
        ),
    );
    let records = sim.bridge_state.as_ref().unwrap().endpoint_records();
    assert_eq!(records.len(), 1, "one high-bridge record: {records:?}");
    assert!(records[0].is_high() && records[0].active);
    assert_eq!(
        (records[0].endpoint_a, records[0].endpoint_b),
        ((ENTRY_RAMP_X, SPAN_Y), (EXIT_RAMP_X, SPAN_Y))
    );
    assert!(rebuild_dynamic_navigation(
        sim.playfield_bounds(),
        &sim.substrate.entities,
        &sim.interner,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &mut sim.structure_navigation_cells,
        sim.resolved_terrain.as_ref(),
        sim.bridge_state.as_ref(),
        sim.overlay_grid.as_ref(),
        rules
    ));
    for (rx, ry) in (APPROACH_A_X..=APPROACH_B_X)
        .map(|rx| (rx, SPAN_Y))
        .chain(std::iter::once((58, 58)))
    {
        assert!(
            crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                (i32::from(rx), i32::from(ry)),
                *sim.playfield_bounds,
                sim.resolved_terrain.as_ref(),
            ),
            "fixture actor/route cell ({rx},{ry}) must be in the native playfield"
        );
    }
    sim.spawn_from_map(
        &[
            unit(
                "Americans",
                "MTNK",
                APPROACH_A_X,
                SPAN_Y,
                EntityCategory::Unit,
            ),
            unit("Soviet", "E1", 58, 58, EntityCategory::Infantry),
        ],
        Some(rules),
    );
    assert!(
        sim.substrate.entities.get(TANK_ID).is_some(),
        "fixture tank must pass normal resolved-terrain constructor admission"
    );
}

const TANK_ID: u64 = 1;

fn bridge_script() -> Vec<(u64, Command)> {
    vec![(
        2,
        Command::Move {
            entity_id: TANK_ID,
            target_rx: APPROACH_B_X,
            target_ry: SPAN_Y,
        },
    )]
}

fn due_commands(sim: &Simulation, script: &[(u64, Command)], tick: u64) -> Vec<CommandEnvelope> {
    let owner = sim.interner.get("Americans").expect("Americans interned");
    script
        .iter()
        .filter(|(t, _)| *t == tick + 1)
        .map(|(t, c)| CommandEnvelope::new(owner, *t, c.clone()))
        .collect()
}

#[derive(Debug, Clone, Copy)]
struct CrossingFrame {
    tick: u64,
    cell: (u16, u16),
    z: u8,
    on_bridge: bool,
    terrain_level: i16,
    structural: bool,
}

impl CrossingFrame {

    fn expected_z(&self) -> i16 {
        self.terrain_level
            + if self.on_bridge {
                crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS as i16
            } else {
                0
            }
    }

    fn holds_invariant(&self) -> bool {
        i16::from(self.z as i8) == self.expected_z()
    }
}

#[test]
fn bridge_crossing_replay_is_deterministic_and_baseline_stable() {
    let rules = bridge_rules();
    let grid = bridge_grid();
    let script = bridge_script();

    let mut rec = Simulation::with_seed(BRIDGE_HARNESS_SEED);
    hash_state_every(&mut rec.state_hash_interval, std::num::NonZeroU64::MIN);
    let mut diagnostic = super::global_parity_harness_tests::replay_diagnostic_file("bridge");
    let mut seed = || seed_bridge_scenario(&mut rec, &rules);
    let (_, seed_draws) = if diagnostic.is_some() {
        crate::sim::rng::trace_draws(seed)
    } else {
        (seed(), Vec::new())
    };
    super::global_parity_harness_tests::record_replay_diagnostic(
        &mut diagnostic,
        &rec,
        None,
        &[],
        &seed_draws,
    );
    let mut log = ReplayLog::new(ReplayHeader {
        version: 1,
        pixel_conversion_bounds: rec.session.pixel_conversion_bounds(),
        tick_hz: 15,
        seed: BRIDGE_HARNESS_SEED,
        map_name: "bridge_parity_harness".to_string(),
        rules_hash: 0,
    });

    let mut frames: Vec<CrossingFrame> = Vec::with_capacity(BRIDGE_HARNESS_TICKS as usize);
    let mut order_accepted_path: Option<usize> = None;
    for tick in 0..BRIDGE_HARNESS_TICKS {
        let due = due_commands(&rec, &script, tick);
        let mut advance = || {
            rec.advance_tick(
                &due,
                Some(&rules),
                Some(&grid),
                None,
                BRIDGE_HARNESS_TICK_MS,
            )
        };
        let (result, draws) = if diagnostic.is_some() {
            crate::sim::rng::trace_draws(advance)
        } else {
            (advance(), Vec::new())
        };
        super::global_parity_harness_tests::record_replay_diagnostic(
            &mut diagnostic,
            &rec,
            Some(&result),
            &due,
            &draws,
        );
        let entity = rec
            .substrate
            .entities
            .get(TANK_ID)
            .expect("the crossing tank must stay alive for the whole run");

        if order_accepted_path.is_none()
            && crate::sim::movement::motion_query::is_moving(&entity) == Some(true)
            && !entity.navigation.path_replay().directions().is_empty()
        {
            order_accepted_path = Some(entity.navigation.path_replay().directions().len() + 1);
        }
        let cell = (entity.position.rx(), entity.position.ry());
        let facts = grid
            .cell(cell.0, cell.1)
            .copied()
            .unwrap_or_else(|| panic!("the tank left the path grid at {cell:?}"));
        frames.push(CrossingFrame {
            tick,
            cell,
            z: entity.position.z(),
            on_bridge: entity.on_bridge(),
            terrain_level: facts.signed_level(),
            structural: facts.has_structural_bridge(),
        });
        log.record_tick(tick, due, result.state_hash);
    }

    let visited: Vec<(u16, u16)> = {
        let mut seen: Vec<(u16, u16)> = Vec::new();
        for frame in &frames {
            if seen.last() != Some(&frame.cell) {
                seen.push(frame.cell);
            }
        }
        seen
    };
    println!(
        "[bridge parity] ordered path nodes: {order_accepted_path:?}; cells visited: {visited:?}"
    );

    let mut previous: Option<(u16, u16)> = None;
    for frame in &frames {
        if previous == Some(frame.cell) {
            continue;
        }
        previous = Some(frame.cell);
        println!(
            "  tick {:4} cell {:?} z={} on_bridge={} terrain={} deck={} expect_z={}",
            frame.tick,
            frame.cell,
            frame.z,
            frame.on_bridge,
            frame.terrain_level,
            frame.structural,
            frame.expected_z(),
        );
    }

    assert!(
        order_accepted_path.is_some(),
        "the ordinary Command::Move onto the span was never turned into a path — \
         a player could not cross at all. Cells visited: {visited:?}"
    );

    assert!(
        frames.iter().any(|f| f.on_bridge),
        "on_bridge never became true — BridgeStateUpdate::Set never fired, so the \
         tank did not enter the span. Cells visited: {visited:?}"
    );

    let deck_cells: BTreeSet<(u16, u16)> = frames
        .iter()
        .filter(|f| f.structural)
        .map(|f| f.cell)
        .collect();
    assert!(
        deck_cells.len() >= MIN_DISTINCT_DECK_CELLS,
        "the tank stood on only {} distinct structural deck cell(s), need at least \
         {MIN_DISTINCT_DECK_CELLS}: {deck_cells:?}. Cells visited: {visited:?}",
        deck_cells.len(),
    );

    for frame in frames.iter().filter(|f| f.structural) {
        assert!(
            frame.on_bridge,
            "on structural deck cell {:?} the tank was not marked on_bridge: {frame:?}",
            frame.cell
        );
        assert_eq!(
            i16::from(frame.z as i8),
            frame.terrain_level + crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS as i16,
            "deck height broke at {:?}: z must be terrain + deck levels: {frame:?}",
            frame.cell
        );
        assert_ne!(
            i16::from(frame.z as i8),
            i16::from(GORGE_LEVEL as i8),
            "the tank dropped to the gorge floor under the span at {:?}: {frame:?}",
            frame.cell
        );
    }

    let violations: Vec<&CrossingFrame> = frames.iter().filter(|f| !f.holds_invariant()).collect();
    assert!(
        violations.is_empty(),
        "position.z left the native height model on {} frame(s); first: {:?}",
        violations.len(),
        violations.first(),
    );

    let last = frames.last().copied().expect("at least one frame recorded");
    assert_eq!(
        last.cell,
        (APPROACH_B_X, SPAN_Y),
        "the tank never reached the far approach; it ended at {:?}. Cells visited: {visited:?}",
        last.cell
    );
    assert!(
        !last.on_bridge,
        "the tank is still flagged on_bridge on the far approach: {last:?}"
    );

    let arrived = rec.substrate.entities.get(TANK_ID).unwrap();
    assert!(
        arrived.navigation.nav_com().is_none(),
        "arrival must clear NavCom"
    );
    assert!(
        arrived
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .destination()
            .is_none(),
        "arrival must clear the class destination"
    );
    assert!(
        arrived
            .locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .unwrap()
            .head_to()
            .is_none(),
        "arrival must retire the paid track head"
    );
    assert!(
        crate::sim::movement::motion_query::is_moving(&arrived) != Some(true),
        "arrival must retire the completed path"
    );

    let mut rep = Simulation::with_seed(BRIDGE_HARNESS_SEED);
    seed_bridge_scenario(&mut rep, &rules);
    let replayed = ReplayRunner::run_fixture_with_overlay_registry(
        &mut rep,
        &log,
        Some(&rules),
        Some(&grid),
        None,
        BRIDGE_HARNESS_TICK_MS,
    );
    assert_eq!(
        replayed.len(),
        log.ticks.len(),
        "replay tick count must match record"
    );
    for (i, h) in replayed.iter().enumerate() {
        assert_eq!(
            *h, log.ticks[i].state_hash,
            "intra-run determinism: replay tick {i} hash must equal the recorded hash"
        );
    }

    assert_eq!(
        rec.scenario_rng.logical_state(),
        rep.scenario_rng.logical_state()
    );
    assert_eq!(rec.main_rng.logical_state(), rep.main_rng.logical_state());
    assert_eq!(
        rec.mapgen_rng.logical_state(),
        rep.mapgen_rng.logical_state()
    );
    println!(
        "[bridge parity] final_hash={:016X}",
        replayed
            .last()
            .unwrap()
            .expect("every replayed frame hashes")
    );
    assert_eq!(
        (
            rep.scenario_rng.state(),
            rep.main_rng.state(),
            rep.mapgen_rng.state()
        ),
        (

            0xBC80_136B_FB95_59C6,
            0x9C68_CC8B_9F2C_82ED,
            0x1CE8_1848_7043_6163
        ),
        "bridge absolute RNG states changed",
    );
    let final_hash = replayed
        .last()
        .expect("at least one tick replayed")
        .expect("every replayed frame hashes");
    super::global_parity_harness_tests::print_replay_summary("bridge", &rep);
    assert_eq!(
        final_hash,
        bridge_harness_final_hash(rules.ares()),
        "committed bridge-harness baseline drifted. Do not paste the observed value \
         until the tripwires above are still green and you can say which behavior \
         moved; this constant is a Rust-vs-prior-Rust ratchet, not gamemd evidence"
    );
}
