use std::path::PathBuf;

use crate::headless_scenario::{self, SIM_TICK_MS};
use crate::map::resolved_terrain::{BridgeDirection, ResolvedTerrainGrid};
use crate::rules::locomotor_type::MovementZone;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::house_state::HouseState;
use crate::sim::pathfinding::PathGrid;
use crate::sim::runtime::SimRuntime;
use crate::sim::world::TickLane;

const SEED: u32 = 0x0B21_D6E5;

const MAX_TICKS: u64 = 2000;

#[path = "hills_native_integration_tests.rs"]
mod hills_native_integration_tests;

#[path = "bridge_restamp_retail_probe.rs"]
mod bridge_restamp_retail_probe;
#[path = "bridge_tile_retail_probe.rs"]
mod bridge_tile_retail_probe;

#[path = "bridge_retail_power_fixture.rs"]
mod bridge_retail_power_fixture;

#[path = "sov01_bridge_retail_tests.rs"]
mod sov01_bridge_retail_tests;

fn retail_dir() -> Option<PathBuf> {
    let dir = match std::env::var("RA2_DIR") {
        Ok(value) if !value.trim().is_empty() => PathBuf::from(value),
        _ => match crate::test_fixture::game_config() {
            Ok(config) => config.paths.ra2_dir,
            Err(_) => return None,
        },
    };
    dir.is_dir().then_some(dir)
}

#[derive(Debug, Clone)]
struct HighBridgeSpan {

    approach_a: (u16, u16),

    approach_b: (u16, u16),

    deck: Vec<(u16, u16)>,

    deck_terrain_level: u8,

    approach_level: u8,
    step: (i32, i32),
}

const STEPS: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

fn offset(cell: (u16, u16), step: (i32, i32)) -> Option<(u16, u16)> {
    let x = i32::from(cell.0) + step.0;
    let y = i32::from(cell.1) + step.1;
    (x >= 0 && y >= 0).then_some((x as u16, y as u16))
}

fn find_high_bridge_span(grid: &PathGrid) -> Option<HighBridgeSpan> {
    let mut best: Option<HighBridgeSpan> = None;
    for y in 0..grid.height() {
        for x in 0..grid.width() {
            let Some(first) = grid.cell(x, y) else {
                continue;
            };
            if !first.bridge_structural {
                continue;
            }
            let deck_terrain_level = first.ground_level;
            let Some(approach_level) = deck_terrain_level.checked_add(4) else {
                continue;
            };
            for step in STEPS {

                let back = (-step.0, -step.1);
                let Some(approach_a) = offset((x, y), back) else {
                    continue;
                };
                let Some(cell_a) = grid.cell(approach_a.0, approach_a.1) else {
                    continue;
                };
                if cell_a.bridge_structural
                    || !cell_a.ground_walkable
                    || cell_a.ground_level != approach_level
                {
                    continue;
                }
                let mut deck = vec![(x, y)];
                let mut cursor = (x, y);
                while let Some(next) = offset(cursor, step) {
                    let Some(cell) = grid.cell(next.0, next.1) else {
                        break;
                    };
                    if !cell.bridge_structural || cell.ground_level != deck_terrain_level {
                        break;
                    }
                    deck.push(next);
                    cursor = next;
                }
                let Some(approach_b) = offset(cursor, step) else {
                    continue;
                };
                let Some(cell_b) = grid.cell(approach_b.0, approach_b.1) else {
                    continue;
                };
                if cell_b.bridge_structural
                    || !cell_b.ground_walkable
                    || cell_b.ground_level != approach_level
                {
                    continue;
                }
                let candidate = HighBridgeSpan {
                    approach_a,
                    approach_b,
                    deck_terrain_level,
                    approach_level,
                    step,
                    deck,
                };
                if best
                    .as_ref()
                    .is_none_or(|current| candidate.deck.len() > current.deck.len())
                {
                    best = Some(candidate);
                }
            }
        }
    }
    best
}

#[derive(Debug, Clone, Copy)]
struct TickRow {
    tick: u64,
    cell: (u16, u16),
    z: u8,
    on_bridge: bool,
    terrain_level: u8,
    structural: bool,
    bridge_walkable: bool,

    transition: bool,

    low_tube: bool,
    stored_deck_level: u8,

    loco_layer: crate::sim::movement::locomotor::MovementLayer,

    prefix_z: u8,
}

impl TickRow {

    fn expected_z(&self) -> i16 {
        i16::from(self.terrain_level as i8)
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

fn print_inventory(grid: &PathGrid, span: &HighBridgeSpan) {
    let structural = (0..grid.height())
        .flat_map(|y| (0..grid.width()).map(move |x| (x, y)))
        .filter(|(x, y)| grid.cell(*x, *y).is_some_and(|c| c.bridge_structural))
        .count();
    println!(
        "path grid {}x{}, {structural} structural high-bridge cell(s)",
        grid.width(),
        grid.height()
    );
    println!(
        "span: approach_a {:?} (level {}) -> {} deck cell(s) at terrain level {} -> approach_b {:?} (level {}), step {:?}",
        span.approach_a,
        span.approach_level,
        span.deck.len(),
        span.deck_terrain_level,
        span.approach_b,
        span.approach_level,
        span.step,
    );

    let mut walkable_under = 0usize;
    for cell in &span.deck {
        let facts = grid.cell(cell.0, cell.1).expect("deck cell in bounds");
        if facts.ground_walkable {
            walkable_under += 1;
        }
        println!(
            "  deck {:?}: ground_level={} bridge_deck_level={} structural={} walkable={} transition={} ground_walkable={}",
            cell,
            facts.ground_level,
            facts.bridge_deck_level,
            facts.bridge_structural,
            facts.bridge_walkable,
            facts.transition,
            facts.ground_walkable,
        );
    }
    println!(
        "  UNDER-SPAN: {}/{} deck cells report ground_walkable — {}",
        walkable_under,
        span.deck.len(),
        if walkable_under == 0 {
            "nothing can drive beneath this span"
        } else {
            "an under-span route exists here (matrix gap 1 fixture)"
        }
    );
}

fn print_tick_table(rows: &[TickRow]) {
    println!(
        "\ntick  cell        z  on_bridge  terrain  deck?  walkable  lowtube  stored_deck  layer   prefix_z  expect_z  ok"
    );
    for row in rows {
        println!(
            "{:5} ({:3},{:3}) {:3}  {:9}  {:7}  {:5}  {:8}  {:7}  {:11}  {:6}  {:8}  {:8}  {}",
            row.tick,
            row.cell.0,
            row.cell.1,
            row.z,
            row.on_bridge,
            row.terrain_level,
            row.structural,
            row.bridge_walkable,
            row.low_tube,
            row.stored_deck_level,
            format!("{:?}", row.loco_layer),
            row.prefix_z,
            row.expected_z(),
            if row.holds_invariant() { "ok" } else { "FAIL" },
        );
    }
}

fn prepare_commanding_house(scenario: &mut crate::headless_scenario::HeadlessScenario) -> String {
    let sim = &mut scenario.runtime.simulation;
    let existing: Vec<String> = sim
        .houses
        .keys()
        .map(|id| sim.interner.resolve(*id).to_string())
        .collect();
    println!("map roster houses: {existing:?}");
    let name = existing
        .iter()
        .find(|name| !name.eq_ignore_ascii_case("Neutral") && !name.eq_ignore_ascii_case("Special"))
        .cloned()
        .unwrap_or_else(|| {
            let name = "Americans".to_string();
            let id = sim.interner.intern(&name);
            sim.houses
                .register(HouseState::new(id, 0, None, true, 10_000, 10));
            name
        });
    for house in sim.houses.values_mut() {
        house.set_multiplay_passive_for_test(true);
    }
    name
}

fn diagnose_rejected_order(
    scenario: &mut crate::headless_scenario::HeadlessScenario,
    owner_name: &str,
    entity_id: u64,
    start_cell: (u16, u16),
    approach_a: (u16, u16),
    approach_b: (u16, u16),
    deck: &[(u16, u16)],
) {

    struct SpanView<'a> {
        approach_a: (u16, u16),
        approach_b: (u16, u16),
        deck: &'a [(u16, u16)],
    }
    let span = SpanView {
        approach_a,
        approach_b,
        deck,
    };

    println!("--- order from {start_cell:?} rejected; diagnosing ---");
    println!(
        "owner match: {}",
        scenario.sim().entity_owned_by_id(owner_name, entity_id)
    );
    println!(
        "order_actor_admits: {}",
        scenario.sim().order_actor_admits(entity_id)
    );

    {
        use crate::rules::locomotor_type::MovementZone;
        use crate::sim::movement::locomotor::MovementLayer;

        let sim = scenario.sim();
        let entity = sim.entities().get(entity_id).expect("tank present");
        let speed_type = entity.locomotor.as_ref().map(|loco| loco.speed_type());
        let movement_zone = entity.locomotor.as_ref().map(|loco| loco.movement_zone());
        println!(
            "in_playfield={} speed_type={:?} movement_zone={:?}",
            entity.in_playfield(),
            speed_type,
            movement_zone
        );
        println!(
            "zone_grid: {}, resolved_terrain: {}, playfield_bounds: {:?}",
            sim.zone_grid.is_some(),
            sim.resolved_terrain.is_some(),
            sim.playfield_bounds().is_some(),
        );
        if let Some(zones) = sim
            .zone_grid
            .as_ref()
            .and_then(|grid| grid.map_for(movement_zone.unwrap_or(MovementZone::Normal)))
        {
            let show = |cell: (u16, u16)| {
                format!(
                    "{cell:?} ground={:?} bridge={:?}",
                    zones.zone_at(cell.0, cell.1, MovementLayer::Ground),
                    zones.zone_at(cell.0, cell.1, MovementLayer::Bridge)
                )
            };
            println!("  zones: approach_a {}", show(span.approach_a));
            for cell in span.deck.iter().take(4) {
                println!("         deck       {}", show(*cell));
            }
            println!("         approach_b {}", show(span.approach_b));
        }
    }

    let SimRuntime {
        simulation,
        resources,
    } = &mut scenario.runtime;
    let applied = simulation.apply_command(
        owner_name,
        &Command::Move {
            entity_id,
            target_rx: span.approach_b.0,
            target_ry: span.approach_b.1,
        },
        Some(&resources.rules),
    );
    println!("direct apply_command(Move) -> {applied}");
    println!(
        "NavCom and route length after direct apply: {:?}",
        simulation.entities().get(entity_id).map(|entity| (
            entity.navigation.nav_com(),
            entity.navigation.path_replay().route_cells().len()
        ))
    );
}

fn route_reinstalled(
    previous: &crate::sim::components::FootPathQueue,
    current: &crate::sim::components::FootPathQueue,
) -> bool {
    if current.directions() == previous.directions() {
        return current.cursor() < previous.cursor();
    }
    let mut cleared = previous.clone();
    cleared.clear_live_head();
    current.directions() != cleared.directions() || current.cursor() < previous.cursor()
}

fn accepted_route(
    scenario: &crate::headless_scenario::HeadlessScenario,
    entity_id: u64,
) -> Option<Vec<(u16, u16)>> {
    let entity = scenario.sim().entities().get(entity_id)?;
    entity.navigation.nav_com()?;
    Some(entity.navigation.path_replay().route_cells())
}

fn issue_ordinary_move(
    scenario: &mut crate::headless_scenario::HeadlessScenario,
    owner_name: &str,
    entity_id: u64,
    target: (u16, u16),
) -> bool {
    assert!(scenario.sim().path_grid().is_some(), "navigation published");
    let SimRuntime {
        simulation,
        resources,
    } = &mut scenario.runtime;
    simulation.apply_command(
        owner_name,
        &Command::Move {
            entity_id,
            target_rx: target.0,
            target_ry: target.1,
        },
        Some(&resources.rules),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OrderSource {

    Move,

    AttackMove,
}

impl OrderSource {
    fn command(self, entity_id: u64, target: (u16, u16)) -> Command {
        match self {
            OrderSource::Move => Command::Move {
                entity_id,
                target_rx: target.0,
                target_ry: target.1,
            },
            OrderSource::AttackMove => Command::AttackMove {
                entity_id,
                target: None,
                destination: Some(crate::sim::combat::TargetKind::Cell(target.0, target.1)),
            },
        }
    }
}

fn drive_across_high_bridge(map_file: &str, unit_type: &str, expect_crossing: bool) {
    drive_across_high_bridge_with_order(map_file, unit_type, expect_crossing, OrderSource::Move);
}

fn drive_across_high_bridge_with_order(
    map_file: &str,
    unit_type: &str,
    expect_crossing: bool,
    order_source: OrderSource,
) {
    let Some(retail) = retail_dir() else {
        eprintln!("SKIPPED: no retail root (set RA2_DIR or provide config.toml)");
        return;
    };

    let _ = crate::util::logging::init_stderr_logger("warn");

    let mut scenario = match headless_scenario::load(&retail, map_file, SEED) {
        Ok(scenario) => scenario,
        Err(error) => panic!("load {map_file}: {error}"),
    };
    println!(
        "loaded {map_file} ({}x{}, theater {})",
        scenario.sim().session.map_width(),
        scenario.sim().session.map_height(),
        scenario.map.header.theater,
    );

    let span = {
        let grid = scenario
            .sim()
            .path_grid()
            .expect("headless load publishes navigation");
        let Some(span) = find_high_bridge_span(grid) else {
            panic!(
                "{map_file} exposes no high-bridge span: no structural deck run is entered and \
                 left through cells exactly four levels above it"
            );
        };
        print_inventory(grid, &span);
        span
    };
    assert!(
        span.deck.len() >= 3,
        "a two-cell span proves nothing about mid-span behaviour; found {} deck cell(s)",
        span.deck.len()
    );

    let owner_name = prepare_commanding_house(&mut scenario);
    println!("commanding house: {owner_name}");
    bridge_retail_power_fixture::prepare_powered_mover(
        &mut scenario,
        &owner_name,
        unit_type,
        span.approach_a,
    );

    let start_candidates = [
        span.approach_a,
        offset(span.approach_a, (-span.step.0, -span.step.1)).unwrap_or(span.approach_a),
    ];
    let mut entity_id = None;
    let mut start_cell = span.approach_a;
    for candidate in start_candidates {
        let SimRuntime {
            simulation,
            resources,
        } = &mut scenario.runtime;
        if let Some(id) = simulation.spawn_object(
            unit_type,
            &owner_name,
            candidate.0,
            candidate.1,
            0,
            &resources.rules,
        ) {
            entity_id = Some(id);
            start_cell = candidate;
            break;
        }
    }
    let entity_id = entity_id.unwrap_or_else(|| {
        panic!("could not place a {unit_type} on either approach cell {start_candidates:?}")
    });

    {
        let SimRuntime {
            simulation,
            resources,
        } = &mut scenario.runtime;
        simulation.resolve_type_handles(&resources.rules);
    }
    {
        let entity = scenario
            .sim()
            .entities()
            .get(entity_id)
            .expect("spawned tank present");
        println!(
            "spawned {unit_type} id={entity_id} at {start_cell:?} z={} on_bridge={}",
            entity.position.z(),
            entity.on_bridge()
        );
    }

    let owner_id = scenario
        .sim()
        .interner
        .get(&owner_name)
        .expect("owner interned");
    let execute_tick = scenario.sim().session.tick() + 1;
    println!("order source: {order_source:?} -> {:?}", span.approach_b);
    let order = CommandEnvelope::new(
        owner_id,
        execute_tick,
        order_source.command(entity_id, span.approach_b),
    );
    scenario
        .runtime
        .advance_frame(
            &[order],
            SIM_TICK_MS,
            TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("fixture frame must complete");

    let ordered_path = accepted_route(&scenario, entity_id);
    match &ordered_path {
        Some(path) => println!(
            "move order accepted: {} node(s) {:?} -> {:?}",
            path.len(),
            path.first(),
            path.last()
        ),
        None => {

            diagnose_rejected_order(
                &mut scenario,
                &owner_name,
                entity_id,
                start_cell,
                span.approach_a,
                span.approach_b,
                &span.deck,
            );
            panic!(
                "the ordinary Command::Move to {:?} was REFUSED — a player cannot cross this \
                 span at all. See the diagnosis above; the bridge-deck exemption from the \
                 zone-hierarchy corridor gate (sim::pathfinding::core) is the first thing to \
                 check.",
                span.approach_b
            );
        }
    }

    let mut rows: Vec<TickRow> = Vec::new();
    let mut idle_frames = 0u32;
    for _ in 0..MAX_TICKS {
        scenario.tick();
        let sim = scenario.sim();
        let Some(entity) = sim.entities().get(entity_id) else {
            panic!("the tank vanished mid-crossing");
        };
        let cell = (entity.position.rx(), entity.position.ry());
        let facts = sim
            .path_grid()
            .and_then(|grid| grid.cell(cell.0, cell.1))
            .copied();
        let Some(facts) = facts else {
            panic!("tank left the path grid at {cell:?}");
        };
        let loco_layer = entity.movement_layer_or_ground();
        rows.push(TickRow {
            tick: sim.session.tick(),
            cell,
            z: entity.position.z(),
            on_bridge: entity.on_bridge(),
            terrain_level: facts.ground_level,
            structural: facts.bridge_structural,
            bridge_walkable: facts.bridge_walkable,
            transition: facts.transition,
            low_tube: facts.low_bridge_tube_cell,
            stored_deck_level: facts.bridge_deck_level,
            loco_layer,
            prefix_z: facts.effective_cell_z_for_layer(loco_layer),
        });
        if crate::sim::movement::motion_query::is_moving(&entity) != Some(true) {
            idle_frames += 1;
            if idle_frames >= 30 {
                break;
            }
        } else {
            idle_frames = 0;
        }
        if cell == span.approach_b {
            break;
        }
    }

    print_tick_table(&rows);

    let last = rows.last().copied().expect("at least one frame observed");
    println!(
        "\n{} frame(s) recorded, last cell {:?} (target {:?})",
        rows.len(),
        last.cell,
        span.approach_b
    );

    let deck_frames: Vec<&TickRow> = rows.iter().filter(|row| row.structural).collect();
    if deck_frames.is_empty() {

        let control_goal = offset(start_cell, (-span.step.0 * 3, -span.step.1 * 3))
            .unwrap_or((start_cell.0, start_cell.1));
        let issued = issue_ordinary_move(&mut scenario, &owner_name, entity_id, control_goal);
        println!("control move away from the bridge to {control_goal:?} issued -> {issued}");
        let mut control_cells = Vec::new();
        for _ in 0..300 {
            scenario.tick();
            if let Some(entity) = scenario.sim().entities().get(entity_id) {
                let cell = (entity.position.rx(), entity.position.ry());
                if control_cells.last() != Some(&cell) {
                    control_cells.push(cell);
                }
            }
        }
        println!("control move visited: {control_cells:?}");
        if !expect_crossing {

            assert!(
                control_cells.len() > 1,
                "the control move away from the bridge also failed, so this says nothing                  specific about the bridge: {control_cells:?}"
            );
            println!(
                "DEFECT CHARACTERIZED: {unit_type} accepted an order onto the span and never                  left {start_cell:?} in {} frames, yet moved {} cell(s) on ordinary ground in                  the control. The height invariant held on every observed frame, but no deck                  frame exists, so this run contributes nothing to the deck-height question.",
                rows.len(),
                control_cells.len() - 1,
            );
            let violations: Vec<&TickRow> =
                rows.iter().filter(|row| !row.holds_invariant()).collect();
            assert!(
                violations.is_empty(),
                "off-bridge height invariant broke: {violations:?}"
            );
            return;
        }
    }
    assert!(
        !deck_frames.is_empty(),
        "the tank never stood on a structural deck cell — it did not cross the bridge, \
         so this run says nothing about deck height. Cells visited: {:?}",
        rows.iter().map(|row| row.cell).collect::<Vec<_>>()
    );
    let visited_deck: std::collections::BTreeSet<(u16, u16)> =
        deck_frames.iter().map(|row| row.cell).collect();
    println!(
        "stood on {} of {} deck cell(s): {:?}",
        visited_deck.len(),
        span.deck.len(),
        visited_deck
    );

    let violations: Vec<&TickRow> = rows.iter().filter(|row| !row.holds_invariant()).collect();
    assert!(
        violations.is_empty(),
        "position.z left the native model on {} frame(s); first: {:?} (expected z {}, got {})",
        violations.len(),
        violations[0],
        violations[0].expected_z(),
        violations[0].z,
    );

    for row in &deck_frames {
        assert!(
            row.on_bridge,
            "on structural deck cell {:?} the tank was not marked on_bridge: {row:?}",
            row.cell
        );
        assert_eq!(
            i16::from(row.z as i8),
            i16::from(row.terrain_level as i8)
                + crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS as i16,
            "tank is not at deck height on {:?}: {row:?}",
            row.cell
        );
        assert_ne!(
            row.z, span.deck_terrain_level,
            "tank dropped to the terrain under the bridge at {:?}: {row:?}",
            row.cell
        );
    }

    let bridgehead_frames: Vec<&TickRow> = deck_frames
        .iter()
        .filter(|row| row.transition)
        .copied()
        .collect();
    let bridgehead_cells: std::collections::BTreeSet<(u16, u16)> =
        bridgehead_frames.iter().map(|row| row.cell).collect();
    assert!(
        !bridgehead_frames.is_empty(),
        "no frame stood on a `0x200` bridgehead/transition cell, so this run settles nothing \
         about the ramp rows; deck cells visited: {visited_deck:?}"
    );
    for row in &bridgehead_frames {
        assert!(
            row.on_bridge,
            "on bridgehead cell {:?} the mover was not marked on_bridge: {row:?}",
            row.cell
        );
        assert_eq!(
            i16::from(row.z as i8),
            i16::from(row.terrain_level as i8)
                + crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS as i16,
            "the mover is not at deck height on bridgehead cell {:?}: {row:?}",
            row.cell
        );
    }
    println!(
        "BRIDGEHEAD (0x200): {} frame(s) over {} distinct transition cell(s) of {} deck cell(s); \
         the step ONTO each was admitted and held deck height",
        bridgehead_frames.len(),
        bridgehead_cells.len(),
        span.deck.len(),
    );

    let mid_span: Vec<&TickRow> = deck_frames
        .iter()
        .filter(|row| row.cell != span.deck[0] && row.cell != *span.deck.last().unwrap())
        .copied()
        .collect();
    assert!(
        !mid_span.is_empty(),
        "the tank only ever touched the span's end cells; mid-span behaviour is what the \
         report is about"
    );
    println!("{} mid-span frame(s) all at deck height", mid_span.len());

    let last = rows.last().copied().expect("at least one frame recorded");
    assert_eq!(
        last.cell,
        span.approach_b,
        "the mover never reached the far approach {:?}; it stopped at {:?} after {} frame(s)",
        span.approach_b,
        last.cell,
        rows.len()
    );

    let discriminating: Vec<&TickRow> = rows.iter().filter(|row| row.prefix_z != row.z).collect();
    if discriminating.is_empty() {
        println!(
            "\nDISCRIMINATION: NONE. On all {} frames the pre-fix formula \
             `effective_cell_z_for_layer(loco.layer)` yields the same z as the fixed \
             `signed_level() + (on_bridge ? 4 : 0)`. This route does NOT reproduce the \
             reported symptom and does NOT distinguish the two implementations — it only \
             shows the fix did not break an ordinary crossing.",
            rows.len()
        );
    } else {
        println!(
            "\nDISCRIMINATION: {} of {} frames differ from the pre-fix formula; first {:?}",
            discriminating.len(),
            rows.len(),
            discriminating[0]
        );
    }
    let ground_layer_on_deck = rows
        .iter()
        .filter(|row| {
            row.structural
                && row.loco_layer == crate::sim::movement::locomotor::MovementLayer::Ground
        })
        .count();
    println!(
        "frames on a deck cell whose live A* layer was Ground (the C1 trigger): {ground_layer_on_deck}"
    );
}

#[derive(Debug, Clone)]
struct LowBridgeSpan {

    approach_a: (u16, u16),

    approach_b: (u16, u16),

    deck: Vec<(u16, u16)>,

    water_gap: Vec<(u16, u16)>,
    approach_a_level: u8,
    approach_b_level: u8,
    step: (i32, i32),
}

fn is_low_deck_cell(terrain: &ResolvedTerrainGrid, cell: (u16, u16)) -> bool {
    terrain.cell(cell.0, cell.1).is_some_and(|c| {
        c.bridge_layer
            .as_ref()
            .is_some_and(|layer| layer.direction == BridgeDirection::Low)
    })
}

fn is_water_backed_low_deck(terrain: &ResolvedTerrainGrid, cell: (u16, u16)) -> bool {
    is_low_deck_cell(terrain, cell)
        && terrain.cell(cell.0, cell.1).is_some_and(|c| {
            c.base_land_type == crate::rules::terrain_rules::LandType::Water.as_index()
        })
}

fn find_low_bridge_span(terrain: &ResolvedTerrainGrid, grid: &PathGrid) -> Option<LowBridgeSpan> {
    find_low_bridge_spans(terrain, grid).into_iter().next()
}

fn find_low_bridge_spans(terrain: &ResolvedTerrainGrid, grid: &PathGrid) -> Vec<LowBridgeSpan> {
    let mut seen: std::collections::BTreeSet<((u16, u16), (u16, u16))> =
        std::collections::BTreeSet::new();
    let mut spans = Vec::new();
    for span in enumerate_low_bridge_spans(terrain, grid) {
        let first = span.deck[0];
        let last = *span.deck.last().expect("non-empty run");
        let key = (first.min(last), first.max(last));
        if seen.insert(key) {
            spans.push(span);
        }
    }
    spans.sort_by_key(|span| (std::cmp::Reverse(span.deck.len()), span.deck[0]));
    spans
}

fn enumerate_low_bridge_spans(
    terrain: &ResolvedTerrainGrid,
    grid: &PathGrid,
) -> Vec<LowBridgeSpan> {
    let mut found = Vec::new();
    for y in 0..terrain.height() {
        for x in 0..terrain.width() {
            if !is_low_deck_cell(terrain, (x, y)) {
                continue;
            }
            for step in STEPS {
                let back = (-step.0, -step.1);
                let Some(approach_a) = offset((x, y), back) else {
                    continue;
                };
                if is_low_deck_cell(terrain, approach_a) {
                    continue;
                }
                let Some(cell_a) = grid.cell(approach_a.0, approach_a.1) else {
                    continue;
                };
                if !cell_a.ground_walkable {
                    continue;
                }
                let mut deck = vec![(x, y)];
                let mut cursor = (x, y);
                while let Some(next) = offset(cursor, step) {
                    if !is_low_deck_cell(terrain, next) {
                        break;
                    }
                    deck.push(next);
                    cursor = next;
                }
                let Some(approach_b) = offset(cursor, step) else {
                    continue;
                };
                if is_low_deck_cell(terrain, approach_b) {
                    continue;
                }
                let Some(cell_b) = grid.cell(approach_b.0, approach_b.1) else {
                    continue;
                };
                if !cell_b.ground_walkable {
                    continue;
                }
                let water_gap = deck
                    .iter()
                    .copied()
                    .filter(|cell| is_water_backed_low_deck(terrain, *cell))
                    .collect();
                let candidate = LowBridgeSpan {
                    approach_a,
                    approach_b,
                    deck,
                    water_gap,
                    approach_a_level: cell_a.ground_level,
                    approach_b_level: cell_b.ground_level,
                    step,
                };
                found.push(candidate);
            }
        }
    }
    found
}

fn print_low_inventory(terrain: &ResolvedTerrainGrid, grid: &PathGrid, span: &LowBridgeSpan) {
    println!(
        "span: approach_a {:?} (level {}) -> {} low deck cell(s) -> approach_b {:?} (level {}), \
         step {:?}; {} of the deck cells sit on pre-overlay Water: {:?}",
        span.approach_a,
        span.approach_a_level,
        span.deck.len(),
        span.approach_b,
        span.approach_b_level,
        span.step,
        span.water_gap.len(),
        span.water_gap,
    );
    let mut cells: Vec<(u16, u16)> = vec![span.approach_a];
    cells.extend(span.deck.iter().copied());
    cells.push(span.approach_b);
    for cell in cells {
        let Some(rt) = terrain.cell(cell.0, cell.1) else {
            println!("  {cell:?}: NOT IN RESOLVED TERRAIN");
            continue;
        };
        let Some(pc) = grid.cell(cell.0, cell.1) else {
            println!("  {cell:?}: NOT IN PATH GRID");
            continue;
        };
        let role = if is_low_deck_cell(terrain, cell) {
            "deck"
        } else {
            "appr"
        };
        println!(
            "  {role} {cell:?}: layer={:?} lvl={} rt_deck_lvl={} rt_has_deck={} rt_bridge_walkable={} \
             tube={:?} tube_src={:?} yr_land={} land={} base_land={} base_blocked={} water={} zone={} \
             | path: gw={} bw={} struct={} trans={} lowtube={} g_lvl={} deck_lvl={}",
            rt.bridge_layer.as_ref().map(|b| b.direction),
            rt.level,
            rt.bridge_deck_level,
            rt.has_bridge_deck,
            rt.bridge_walkable,
            rt.tube_index.map(|t| t.0),
            rt.tube_index
                .and_then(|t| terrain.tube(t))
                .map(|t| t.source),
            rt.land_type,
            rt.land_type,
            rt.base_land_type,
            rt.base_ground_walk_blocked,
            rt.land_type == crate::rules::terrain_rules::LandType::Water.as_index(),
            rt.zone_type,
            pc.ground_walkable,
            pc.bridge_walkable,
            pc.bridge_structural,
            pc.transition,
            pc.low_bridge_tube_cell,
            pc.ground_level,
            pc.bridge_deck_level,
        );
    }
}

fn assert_low_span_invariant(rows: &[TickRow], deck_frames: &[&TickRow]) {
    let violations: Vec<&TickRow> = rows.iter().filter(|row| !row.holds_invariant()).collect();
    assert!(
        violations.is_empty(),
        "position.z left the native model on {} frame(s); first: {:?} (expected z {}, got {})",
        violations.len(),
        violations[0],
        violations[0].expected_z(),
        violations[0].z,
    );
    for row in deck_frames {
        assert!(
            !row.on_bridge,
            "a LOW deck cell {:?} set on_bridge; there is no deck plane over a low span, so \
             SetHeight would lift the mover four levels above flat ground: {row:?}",
            row.cell
        );
        assert!(
            !row.structural,
            "a low deck cell {:?} reported bridge_structural; the low overlays get no \
             SetBridgeDirection stamp: {row:?}",
            row.cell
        );
        assert_eq!(
            i16::from(row.z as i8),
            i16::from(row.terrain_level as i8),
            "the mover is not at ground height on low deck cell {:?}: {row:?}",
            row.cell
        );
        assert_eq!(
            row.stored_deck_level, row.terrain_level,
            "the stored per-cell deck level on low cell {:?} is not the ground level: {row:?}",
            row.cell
        );
    }
}

fn drive_across_low_bridge(map_file: &str, unit_type: &str) {
    let Some(retail) = retail_dir() else {
        eprintln!("SKIPPED: no retail root (set RA2_DIR or provide config.toml)");
        return;
    };
    let _ = crate::util::logging::init_stderr_logger("warn");

    let mut scenario = match headless_scenario::load(&retail, map_file, SEED) {
        Ok(scenario) => scenario,
        Err(error) => panic!("load {map_file}: {error}"),
    };
    println!(
        "loaded {map_file} ({}x{}, theater {})",
        scenario.sim().session.map_width(),
        scenario.sim().session.map_height(),
        scenario.map.header.theater,
    );

    let span = {
        let sim = scenario.sim();
        let terrain = sim
            .resolved_terrain
            .as_ref()
            .expect("headless load keeps resolved terrain");
        let grid = sim.path_grid().expect("headless load publishes navigation");
        let Some(span) = find_low_bridge_span(terrain, grid) else {
            panic!("{map_file} exposes no low-bridge span");
        };
        print_low_inventory(terrain, grid, &span);
        span
    };
    assert!(
        span.deck.len() >= 3,
        "a two-cell span proves nothing about mid-span behaviour; found {} deck cell(s)",
        span.deck.len()
    );

    let owner_name = prepare_commanding_house(&mut scenario);
    println!("commanding house: {owner_name}");
    bridge_retail_power_fixture::prepare_powered_mover(
        &mut scenario,
        &owner_name,
        unit_type,
        span.approach_a,
    );

    let start_candidates = [
        span.approach_a,
        offset(span.approach_a, (-span.step.0, -span.step.1)).unwrap_or(span.approach_a),
    ];
    let mut entity_id = None;
    let mut start_cell = span.approach_a;
    for candidate in start_candidates {
        let SimRuntime {
            simulation,
            resources,
        } = &mut scenario.runtime;
        if let Some(id) = simulation.spawn_object(
            unit_type,
            &owner_name,
            candidate.0,
            candidate.1,
            0,
            &resources.rules,
        ) {
            entity_id = Some(id);
            start_cell = candidate;
            break;
        }
    }
    let entity_id = entity_id.unwrap_or_else(|| {
        panic!("could not place a {unit_type} on either approach cell {start_candidates:?}")
    });
    {
        let SimRuntime {
            simulation,
            resources,
        } = &mut scenario.runtime;
        simulation.resolve_type_handles(&resources.rules);
    }
    let movement_zone = {
        let entity = scenario
            .sim()
            .entities()
            .get(entity_id)
            .expect("spawned mover present");
        let zone = entity
            .locomotor
            .as_ref()
            .map(|loco| loco.movement_zone())
            .expect("spawned mover has a locomotor");
        println!(
            "spawned {unit_type} id={entity_id} at {start_cell:?} z={} on_bridge={} zone={zone:?}",
            entity.position.z(),
            entity.on_bridge()
        );
        zone
    };

    let water_is_an_obstacle = !matches!(
        movement_zone,
        MovementZone::Amphibious
            | MovementZone::AmphibiousCrusher
            | MovementZone::AmphibiousDestroyer
            | MovementZone::Water
            | MovementZone::WaterBeach
    );

    let owner_id = scenario
        .sim()
        .interner
        .get(&owner_name)
        .expect("owner interned");
    let execute_tick = scenario.sim().session.tick() + 1;
    let order = CommandEnvelope::new(
        owner_id,
        execute_tick,
        Command::Move {
            entity_id,
            target_rx: span.approach_b.0,
            target_ry: span.approach_b.1,
        },
    );
    scenario
        .runtime
        .advance_frame(
            &[order],
            SIM_TICK_MS,
            TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("fixture frame must complete");

    match accepted_route(&scenario, entity_id) {
        Some(path) => println!(
            "move order accepted: {} node(s) {:?} -> {:?}",
            path.len(),
            path.first(),
            path.last()
        ),
        None => {
            diagnose_rejected_order(
                &mut scenario,
                &owner_name,
                entity_id,
                start_cell,
                span.approach_a,
                span.approach_b,
                &span.deck,
            );
            panic!(
                "the ordinary Command::Move to {:?} was REFUSED — a player cannot cross this low \
                 span at all. See the diagnosis above.",
                span.approach_b
            );
        }
    }

    let mut rows: Vec<TickRow> = Vec::new();
    let mut idle_frames = 0u32;
    for _ in 0..MAX_TICKS {
        scenario.tick();
        let sim = scenario.sim();
        let Some(entity) = sim.entities().get(entity_id) else {
            panic!("the mover vanished mid-crossing");
        };
        let cell = (entity.position.rx(), entity.position.ry());
        let facts = sim
            .path_grid()
            .and_then(|grid| grid.cell(cell.0, cell.1))
            .copied();
        let Some(facts) = facts else {
            panic!("the mover left the path grid at {cell:?}");
        };
        let loco_layer = entity.movement_layer_or_ground();
        rows.push(TickRow {
            tick: sim.session.tick(),
            cell,
            z: entity.position.z(),
            on_bridge: entity.on_bridge(),
            terrain_level: facts.ground_level,
            structural: facts.bridge_structural,
            bridge_walkable: facts.bridge_walkable,
            transition: facts.transition,
            low_tube: facts.low_bridge_tube_cell,
            stored_deck_level: facts.bridge_deck_level,
            loco_layer,
            prefix_z: facts.effective_cell_z_for_layer(loco_layer),
        });
        if crate::sim::movement::motion_query::is_moving(&entity) != Some(true) {
            idle_frames += 1;
            if idle_frames >= 30 {
                break;
            }
        } else {
            idle_frames = 0;
        }
        if cell == span.approach_b {
            break;
        }
    }

    print_tick_table(&rows);
    let last = rows.last().copied().expect("at least one frame observed");
    println!(
        "\n{} frame(s) recorded, last cell {:?} (target {:?})",
        rows.len(),
        last.cell,
        span.approach_b
    );

    let terrain = scenario
        .sim()
        .resolved_terrain
        .as_ref()
        .expect("headless load keeps resolved terrain");

    let deck_frames: Vec<&TickRow> = rows
        .iter()
        .filter(|row| is_low_deck_cell(terrain, row.cell))
        .collect();
    assert!(
        !deck_frames.is_empty(),
        "the {unit_type} never stood on a low deck cell — it did not cross the span, so this run \
         says nothing about low-span movement. Cells visited: {:?}",
        rows.iter().map(|row| row.cell).collect::<Vec<_>>()
    );
    let visited_deck: std::collections::BTreeSet<(u16, u16)> =
        deck_frames.iter().map(|row| row.cell).collect();
    println!(
        "stood on {} low deck cell(s) ({} of the {} in the discovered lane): {:?}",
        visited_deck.len(),
        visited_deck
            .iter()
            .filter(|cell| span.deck.contains(cell))
            .count(),
        span.deck.len(),
        visited_deck
    );

    assert!(
        !span.water_gap.is_empty(),
        "this span has no pre-overlay water under it, so crossing it says nothing about \
         bridges; deck {:?}",
        span.deck
    );
    let axis = |cell: (u16, u16)| if span.step.0 != 0 { cell.0 } else { cell.1 };
    let gap_axis: std::collections::BTreeSet<u16> =
        span.water_gap.iter().copied().map(axis).collect();
    let covered_axis: std::collections::BTreeSet<u16> = visited_deck
        .iter()
        .copied()
        .filter(|cell| is_water_backed_low_deck(terrain, *cell))
        .map(axis)
        .collect();
    if water_is_an_obstacle {
        let uncovered: Vec<u16> = gap_axis.difference(&covered_axis).copied().collect();
        assert!(
            uncovered.is_empty(),
            "the mover was never over the river at {uncovered:?} along the travel axis; the span \
             bridges water at {gap_axis:?} and the mover only covered {covered_axis:?}"
        );
        println!(
            "spanned the whole {}-wide water gap at axis positions {gap_axis:?}",
            gap_axis.len()
        );
    } else {

        assert!(
            !covered_axis.is_empty(),
            "the {unit_type} ({movement_zone:?}) never stood on a water-backed deck cell, so it \
             did not use the span at all; the span bridges water at {gap_axis:?}"
        );
        println!(
            "NOTE: {unit_type} is {movement_zone:?} and crosses open water unaided, so full \
             water-gap coverage is NOT required of it. Covered {} of the {} axis positions: \
             {covered_axis:?}",
            covered_axis.len(),
            gap_axis.len(),
        );
    }

    assert_low_span_invariant(&rows, &deck_frames);

    let mid_span: Vec<&TickRow> = deck_frames
        .iter()
        .filter(|row| row.cell != span.deck[0] && row.cell != *span.deck.last().unwrap())
        .copied()
        .collect();
    assert!(
        !mid_span.is_empty(),
        "the mover only ever touched the span's end cells; mid-span behaviour is the row"
    );
    println!("{} mid-span frame(s) all at ground height", mid_span.len());

    assert_eq!(
        last.cell,
        span.approach_b,
        "the mover never reached the far approach {:?}; it stopped at {:?} after {} frame(s)",
        span.approach_b,
        last.cell,
        rows.len()
    );

    let tube_frames = rows.iter().filter(|row| row.low_tube).count();
    println!(
        "frames on a cell carrying the TubeClass low-bridge marker: {tube_frames} of {}",
        rows.len()
    );
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn tank_crosses_lostlake_low_bridge_at_ground_height() {
    drive_across_low_bridge("Lostlake.mmx", "MTNK");
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn infantry_crosses_lostlake_low_bridge_at_ground_height() {
    drive_across_low_bridge("Lostlake.mmx", "E1");
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn hover_tank_crosses_lostlake_low_bridge_at_ground_height() {
    drive_across_low_bridge("Lostlake.mmx", "ROBO");
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn tank_crosses_killer_low_bridge_at_ground_height() {
    drive_across_low_bridge("Killer.mmx", "MTNK");
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn infantry_crosses_killer_low_bridge_at_ground_height() {
    drive_across_low_bridge("Killer.mmx", "E1");
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn hover_tank_crosses_killer_low_bridge_at_ground_height() {
    drive_across_low_bridge("Killer.mmx", "ROBO");
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn tank_crosses_bay_of_pigs_high_bridge_at_deck_height() {
    drive_across_high_bridge("BayOPigs.mmx", "MTNK", true);
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn tank_crosses_hills_high_bridge_at_deck_height() {
    drive_across_high_bridge("Hills.mmx", "MTNK", true);
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn hover_tank_crosses_bay_of_pigs_high_bridge_at_deck_height() {
    drive_across_high_bridge("BayOPigs.mmx", "ROBO", true);
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn hover_tank_crosses_hills_high_bridge_at_deck_height() {
    drive_across_high_bridge("Hills.mmx", "ROBO", true);
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn infantry_crosses_bay_of_pigs_high_bridge_at_deck_height() {
    drive_across_high_bridge("BayOPigs.mmx", "E1", true);
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn infantry_crosses_hills_high_bridge_at_deck_height() {
    drive_across_high_bridge("Hills.mmx", "E1", true);
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn tank_attack_moved_across_bay_of_pigs_high_bridge_crosses() {
    drive_across_high_bridge_with_order("BayOPigs.mmx", "MTNK", true, OrderSource::AttackMove);
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn tank_attack_moved_across_hills_high_bridge_crosses() {
    drive_across_high_bridge_with_order("Hills.mmx", "MTNK", true, OrderSource::AttackMove);
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn hover_tank_attack_moved_across_bay_of_pigs_high_bridge_crosses() {
    drive_across_high_bridge_with_order("BayOPigs.mmx", "ROBO", true, OrderSource::AttackMove);
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn infantry_attack_moved_across_hills_high_bridge_crosses() {
    drive_across_high_bridge_with_order("Hills.mmx", "E1", true, OrderSource::AttackMove);
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn tank_repathing_around_a_deck_blocker_stays_on_the_bridge_layer() {
    let Some(retail) = retail_dir() else {
        eprintln!("SKIPPED: no retail root (set RA2_DIR or provide config.toml)");
        return;
    };
    let _ = crate::util::logging::init_stderr_logger("warn");

    let map_file = "BayOPigs.mmx";
    let mut scenario = match headless_scenario::load(&retail, map_file, SEED) {
        Ok(scenario) => scenario,
        Err(error) => panic!("load {map_file}: {error}"),
    };
    let span = {
        let grid = scenario.sim().path_grid().expect("navigation published");
        find_high_bridge_span(grid).unwrap_or_else(|| panic!("{map_file} exposes no span"))
    };
    let owner_name = prepare_commanding_house(&mut scenario);
    assert!(
        span.deck.len() >= 6,
        "{map_file}: a {}-cell deck leaves no room to park ahead of the crosser",
        span.deck.len()
    );
    let park_index = span.deck.len() - 3;
    let park_cell = span.deck[park_index];
    println!(
        "span {:?}..{:?}, blocker parks at {park_cell:?}",
        span.deck.first(),
        span.deck.last(),
    );

    let crosser = {
        let SimRuntime {
            simulation,
            resources,
        } = &mut scenario.runtime;
        simulation
            .spawn_object(
                "MTNK",
                &owner_name,
                span.approach_a.0,
                span.approach_a.1,
                0,
                &resources.rules,
            )
            .expect("crosser placed on the near approach")
    };
    {
        let SimRuntime {
            simulation,
            resources,
        } = &mut scenario.runtime;
        simulation.resolve_type_handles(&resources.rules);
    }
    assert!(
        issue_ordinary_move(&mut scenario, &owner_name, crosser, span.approach_b),
        "the crosser's ordinary Move across the span was refused"
    );
    scenario.tick();
    let planned = scenario
        .sim()
        .entities()
        .get(crosser)
        .filter(|entity| crate::sim::movement::motion_query::is_moving(&entity) == Some(true))

        .map(|entity| {
            entity
                .navigation
                .path_replay()
                .installed_cells(span.approach_a)
        })
        .unwrap_or_default();
    assert!(
        planned.contains(&park_cell),
        "the crosser's route over the empty deck misses {park_cell:?}: {planned:?}"
    );

    let far_bank = offset(span.approach_b, span.step).expect("a cell past the far approach");
    let blocker = {
        let SimRuntime {
            simulation,
            resources,
        } = &mut scenario.runtime;
        simulation
            .spawn_object(
                "MTNK",
                &owner_name,
                far_bank.0,
                far_bank.1,
                0,
                &resources.rules,
            )
            .expect("blocker placed past the far approach")
    };
    {
        let SimRuntime {
            simulation,
            resources,
        } = &mut scenario.runtime;
        simulation.resolve_type_handles(&resources.rules);
    }
    assert!(
        issue_ordinary_move(&mut scenario, &owner_name, blocker, park_cell),
        "the blocker's ordinary Move onto the deck at {park_cell:?} was refused"
    );

    type BlockerParked = (u64, u8, bool, bool, u8, (u16, u16));
    let mut blocker_parked: Option<BlockerParked> = None;

    let mut rows: Vec<TickRow> = Vec::new();
    let mut path_rebuilds = 0usize;
    let mut rebuilds_while_on_deck = 0usize;
    let mut ground_layer_deck_frames: Vec<TickRow> = Vec::new();
    let mut previous_route = scenario
        .sim()
        .entities()
        .get(crosser)
        .expect("crosser present")
        .navigation
        .path_replay()
        .clone();
    let mut idle_frames = 0u32;
    for _ in 0..MAX_TICKS {
        scenario.tick();
        let sim = scenario.sim();
        let Some(entity) = sim.entities().get(crosser) else {
            panic!("the crosser vanished");
        };
        let cell = (entity.position.rx(), entity.position.ry());
        let Some(facts) = sim
            .path_grid()
            .and_then(|grid| grid.cell(cell.0, cell.1))
            .copied()
        else {
            panic!("the crosser left the path grid at {cell:?}");
        };
        let loco_layer = entity.movement_layer_or_ground();
        let row = TickRow {
            tick: sim.session.tick(),
            cell,
            z: entity.position.z(),
            on_bridge: entity.on_bridge(),
            terrain_level: facts.ground_level,
            structural: facts.bridge_structural,
            bridge_walkable: facts.bridge_walkable,
            transition: facts.transition,
            low_tube: facts.low_bridge_tube_cell,
            stored_deck_level: facts.bridge_deck_level,
            loco_layer,
            prefix_z: facts.effective_cell_z_for_layer(loco_layer),
        };
        rows.push(row);
        if blocker_parked.is_none()
            && let Some(parked) = sim.entities().get(blocker).filter(|parked| {
                (parked.position.rx(), parked.position.ry()) == park_cell
                    && crate::sim::movement::motion_query::is_moving(&parked) != Some(true)
            })
        {
            let deck = sim
                .path_grid()
                .and_then(|grid| grid.cell(park_cell.0, park_cell.1))
                .copied()
                .expect("the park cell is on the path grid");
            blocker_parked = Some((
                sim.session.tick(),
                parked.position.z(),
                parked.on_bridge(),
                deck.bridge_structural,
                deck.ground_level,
                cell,
            ));
        }

        if row.structural
            && row.loco_layer != crate::sim::movement::locomotor::MovementLayer::Bridge
        {
            ground_layer_deck_frames.push(row);
        }
        if crate::sim::movement::motion_query::is_moving(&entity) == Some(true) {
            let route = entity.navigation.path_replay();
            if route_reinstalled(&previous_route, route) {
                path_rebuilds += 1;
                if row.structural {
                    rebuilds_while_on_deck += 1;
                }
            }
            previous_route = route.clone();
            idle_frames = 0;
        } else {
            idle_frames += 1;
            if idle_frames >= 30 {
                break;
            }
        }
        if cell == span.approach_b {
            break;
        }
    }
    print_tick_table(&rows);

    let deck_frames: Vec<&TickRow> = rows.iter().filter(|row| row.structural).collect();
    let last = *rows.last().expect("crosser recorded frames");
    println!(
        "\ncrosser: {} frame(s), {} on the deck, last {:?}; {path_rebuilds} path rebuild(s), \
         {rebuilds_while_on_deck} of them while standing on a stamped cell",
        rows.len(),
        deck_frames.len(),
        last.cell,
    );

    let (parked_tick, parked_z, parked_on_bridge, parked_structural, parked_level, crosser_then) =
        blocker_parked.unwrap_or_else(|| panic!("the blocker never parked on {park_cell:?}"));
    println!(
        "blocker parked on {park_cell:?} at tick {parked_tick}: z={parked_z} \
         on_bridge={parked_on_bridge}; the crosser was on {crosser_then:?}"
    );
    assert!(
        parked_structural && parked_on_bridge,
        "the blocker stopped on {park_cell:?} without being on the deck"
    );
    assert_eq!(
        i16::from(parked_z as i8),
        i16::from(parked_level as i8) + crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS as i16,
        "a track TERMINATING on a deck cell left the mover off deck height"
    );
    assert!(
        span.deck
            .iter()
            .position(|&deck_cell| deck_cell == crosser_then)
            .is_none_or(|index| index + 2 <= park_index)
            && crosser_then != span.approach_b,
        "the blocker parked only when the crosser was already on {crosser_then:?}"
    );
    let violations: Vec<&TickRow> = rows.iter().filter(|row| !row.holds_invariant()).collect();
    assert!(
        violations.is_empty(),
        "position.z left the native model on {} frame(s); first {:?}",
        violations.len(),
        violations[0],
    );
    assert!(
        !deck_frames.is_empty(),
        "the crosser never reached the deck, so the blocker was never in front of it on the \
         bridge layer; cells visited {:?}",
        rows.iter().map(|row| row.cell).collect::<Vec<_>>()
    );
    assert!(
        ground_layer_deck_frames.is_empty(),
        "the crosser drove {} stamped-cell frame(s) on the GROUND layer — a repath \
         re-planned the route against the riverbed under the span: {:?}",
        ground_layer_deck_frames.len(),
        ground_layer_deck_frames,
    );
    assert!(
        rebuilds_while_on_deck > 0,
        "no path rebuild happened while the crosser stood on a stamped cell, so \
         a blocked repath was never exercised on a deck and this run settles nothing \
         ({path_rebuilds} rebuild(s) total)"
    );
    for row in &deck_frames {
        assert!(
            row.on_bridge,
            "deck frame without on_bridge during the blocked crossing: {row:?}"
        );
    }
    println!(
        "T2-03: {rebuilds_while_on_deck} on-deck repath(s), 0 Ground-layered frames on stamped \
         cells, last cell {:?} (target {:?})",
        last.cell, span.approach_b
    );
}

#[derive(Debug, Clone)]
struct CollapseGap {

    approach: (u16, u16),

    near_stubs: Vec<(u16, u16)>,

    gap: Vec<(u16, u16)>,

    far_stub: (u16, u16),
    deck_level: u8,
    step: (i32, i32),
}

fn find_collapse_gap(grid: &PathGrid) -> Option<CollapseGap> {
    let mut best: Option<CollapseGap> = None;
    for y in 0..grid.height() {
        for x in 0..grid.width() {
            let Some(first) = grid.cell(x, y) else {
                continue;
            };
            if !first.bridge_structural {
                continue;
            }
            let deck_level = first.bridge_deck_level;
            let ground = first.ground_level;
            if i16::from(deck_level)
                != i16::from(ground) + crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS as i16
            {
                continue;
            }
            for step in STEPS {

                let Some(approach) = offset((x, y), (-step.0, -step.1)) else {
                    continue;
                };
                let Some(cell_a) = grid.cell(approach.0, approach.1) else {
                    continue;
                };
                if cell_a.bridge_structural
                    || !cell_a.ground_walkable
                    || cell_a.ground_level != deck_level
                {
                    continue;
                }

                let mut near_stubs = vec![(x, y)];
                let mut cursor = (x, y);
                while let Some(next) = offset(cursor, step) {
                    match grid.cell(next.0, next.1) {
                        Some(cell) if cell.bridge_structural && cell.ground_level == ground => {
                            near_stubs.push(next);
                            cursor = next;
                        }
                        _ => break,
                    }
                }

                let mut gap: Vec<(u16, u16)> = Vec::new();
                let mut probe = cursor;
                let far_stub = loop {
                    let Some(next) = offset(probe, step) else {
                        break None;
                    };
                    let Some(cell) = grid.cell(next.0, next.1) else {
                        break None;
                    };
                    if cell.bridge_structural {
                        break (cell.ground_level == ground
                            && cell.bridge_deck_level == deck_level)
                            .then_some(next);
                    }
                    if cell.ground_level != ground || gap.len() >= 8 {
                        break None;
                    }
                    gap.push(next);
                    probe = next;
                };
                let (Some(far_stub), false) = (far_stub, gap.is_empty()) else {
                    continue;
                };
                let candidate = CollapseGap {
                    approach,
                    near_stubs,
                    gap,
                    far_stub,
                    deck_level,
                    step,
                };
                if best
                    .as_ref()
                    .is_none_or(|current| candidate.gap.len() > current.gap.len())
                {
                    best = Some(candidate);
                }
            }
        }
    }
    best
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn tank_ordered_across_the_deadman_collapse_gap_never_drives_into_it() {
    let Some(retail) = retail_dir() else {
        eprintln!("SKIPPED: no retail root (set RA2_DIR or provide config.toml)");
        return;
    };
    let _ = crate::util::logging::init_stderr_logger("warn");

    let map_file = "Deadman.mmx";
    let mut scenario = match headless_scenario::load(&retail, map_file, SEED) {
        Ok(scenario) => scenario,
        Err(error) => panic!("load {map_file}: {error}"),
    };
    let gap = {
        let grid = scenario.sim().path_grid().expect("navigation published");
        find_collapse_gap(grid).unwrap_or_else(|| {
            panic!("{map_file} exposes no author-placed collapse gap; the fixture has changed")
        })
    };
    println!(
        "{map_file}: approach {:?} -> stubs {:?} -> GAP {:?} -> far stub {:?}, deck level {}, \
         step {:?}",
        gap.approach, gap.near_stubs, gap.gap, gap.far_stub, gap.deck_level, gap.step,
    );
    assert!(
        !gap.gap.is_empty(),
        "an empty gap is an intact span, not a collapse"
    );

    let owner_name = prepare_commanding_house(&mut scenario);
    let entity_id = {
        let SimRuntime {
            simulation,
            resources,
        } = &mut scenario.runtime;
        simulation
            .spawn_object(
                "MTNK",
                &owner_name,
                gap.approach.0,
                gap.approach.1,
                0,
                &resources.rules,
            )
            .unwrap_or_else(|| panic!("could not place an MTNK on {:?}", gap.approach))
    };
    {
        let SimRuntime {
            simulation,
            resources,
        } = &mut scenario.runtime;
        simulation.resolve_type_handles(&resources.rules);
    }
    let owner_id = scenario
        .sim()
        .interner
        .get(&owner_name)
        .expect("owner interned");
    let execute_tick = scenario.sim().session.tick() + 1;
    scenario
        .runtime
        .advance_frame(
            &[CommandEnvelope::new(
                owner_id,
                execute_tick,
                Command::Move {
                    entity_id,
                    target_rx: gap.far_stub.0,
                    target_ry: gap.far_stub.1,
                },
            )],
            SIM_TICK_MS,
            TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("fixture frame must complete");
    let accepted = accepted_route(&scenario, entity_id).map(|path| (path.len(), path));
    println!(
        "ordinary Command::Move {:?} -> {:?} (across the gap): {}",
        gap.approach,
        gap.far_stub,
        match &accepted {
            Some((len, path)) => format!("ACCEPTED, {len} node(s), {path:?}"),
            None => "REFUSED".to_string(),
        }
    );

    let rows = record_until(&mut scenario, entity_id, gap.far_stub);
    print_tick_table(&rows);

    let violations: Vec<&TickRow> = rows.iter().filter(|row| !row.holds_invariant()).collect();
    assert!(
        violations.is_empty(),
        "position.z left the native model on {} frame(s); first {:?}",
        violations.len(),
        violations.first(),
    );

    let gap_cells: std::collections::BTreeSet<(u16, u16)> = gap.gap.iter().copied().collect();
    let in_the_gap: Vec<&TickRow> = rows
        .iter()
        .filter(|row| gap_cells.contains(&row.cell))
        .collect();
    for row in &in_the_gap {
        assert!(
            !row.on_bridge,
            "the mover stood in the collapse gap at {:?} carrying on_bridge — it drove onto a \
             deck that is not there: {row:?}",
            row.cell
        );
        assert_ne!(
            i16::from(row.z as i8),
            i16::from(row.terrain_level as i8)
                + crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS as i16,
            "the mover sat at deck height inside the collapse gap at {:?}: {row:?}",
            row.cell
        );
    }

    let last = rows.last().copied().expect("frames recorded");
    let arrived = last.cell == gap.far_stub;
    println!(
        "\nT2-09: order {}; {} frame(s); {} frame(s) inside the gap (all at ground level, \
         off-bridge); last cell {:?}; arrived at the far stub: {arrived}",
        if accepted.is_some() {
            "ACCEPTED"
        } else {
            "REFUSED"
        },
        rows.len(),
        in_the_gap.len(),
        last.cell,
    );
    if arrived {

        let deck_frames = rows.iter().filter(|row| row.structural).count();
        println!(
            "  arrived by a route with {deck_frames} stamped-cell frame(s) and \
             {} gap frame(s)",
            in_the_gap.len()
        );
    }
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn tank_cannot_cross_a_destroyed_shrapnel_low_bridge() {
    let Some(retail) = retail_dir() else {
        eprintln!("SKIPPED: no retail root (set RA2_DIR or provide config.toml)");
        return;
    };
    let _ = crate::util::logging::init_stderr_logger("warn");

    const DESTROYED_LOW_OVERLAYS: [u8; 2] = [0x64, 0x65];

    let map_file = "Shrapnel.mmx";
    let mut scenario = match headless_scenario::load(&retail, map_file, SEED) {
        Ok(scenario) => scenario,
        Err(error) => panic!("load {map_file}: {error}"),
    };
    let (span, destroyed) = {
        let sim = scenario.sim();
        let terrain = sim
            .resolved_terrain
            .as_ref()
            .expect("headless load keeps resolved terrain");
        let grid = sim.path_grid().expect("navigation published");
        let destroyed: std::collections::BTreeSet<(u16, u16)> = (0..terrain.height())
            .flat_map(|y| (0..terrain.width()).map(move |x| (x, y)))
            .filter(|(x, y)| {
                sim.overlay_grid()
                    .expect("headless load keeps the overlay grid")
                    .cell(*x, *y)
                    .overlay_id
                    .is_some_and(|id| DESTROYED_LOW_OVERLAYS.contains(&id))
            })
            .collect();
        assert!(
            !destroyed.is_empty(),
            "{map_file} carries no 0x64/0x65 low-bridge cell; the fixture has changed"
        );
        println!("destroyed low-bridge cells: {destroyed:?}");

        let span = find_low_bridge_spans(terrain, grid)
            .into_iter()
            .find(|span| span.deck.iter().any(|cell| destroyed.contains(cell)))
            .unwrap_or_else(|| {
                panic!("no straight low run on {map_file} contains a destroyed cell")
            });
        print_low_inventory(terrain, grid, &span);
        (span, destroyed)
    };
    let on_route: Vec<(u16, u16)> = span
        .deck
        .iter()
        .copied()
        .filter(|cell| destroyed.contains(cell))
        .collect();
    println!(
        "chosen span {:?} -> {:?} ({} deck cell(s)); {} destroyed cell(s) on it: {on_route:?}; \
         water-backed deck cells: {:?}",
        span.approach_a,
        span.approach_b,
        span.deck.len(),
        on_route.len(),
        span.water_gap,
    );

    let owner_name = prepare_commanding_house(&mut scenario);
    let entity_id = {
        let SimRuntime {
            simulation,
            resources,
        } = &mut scenario.runtime;
        simulation
            .spawn_object(
                "MTNK",
                &owner_name,
                span.approach_a.0,
                span.approach_a.1,
                0,
                &resources.rules,
            )
            .unwrap_or_else(|| panic!("could not place an MTNK on {:?}", span.approach_a))
    };
    {
        let SimRuntime {
            simulation,
            resources,
        } = &mut scenario.runtime;
        simulation.resolve_type_handles(&resources.rules);
    }
    let owner_id = scenario
        .sim()
        .interner
        .get(&owner_name)
        .expect("owner interned");
    let execute_tick = scenario.sim().session.tick() + 1;
    scenario
        .runtime
        .advance_frame(
            &[CommandEnvelope::new(
                owner_id,
                execute_tick,
                Command::Move {
                    entity_id,
                    target_rx: span.approach_b.0,
                    target_ry: span.approach_b.1,
                },
            )],
            SIM_TICK_MS,
            TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("fixture frame must complete");
    let accepted = accepted_route(&scenario, entity_id).map(|path| path.len());
    println!("ordinary Command::Move across the destroyed strip: path={accepted:?}");

    let rows = record_until(&mut scenario, entity_id, span.approach_b);
    print_tick_table(&rows);

    let deck_frames: Vec<&TickRow> = rows
        .iter()
        .filter(|row| span.deck.contains(&row.cell))
        .collect();
    assert_low_span_invariant(&rows, &deck_frames);

    let destroyed_frames: Vec<&TickRow> = rows
        .iter()
        .filter(|row| destroyed.contains(&row.cell))
        .collect();
    let destroyed_visited: std::collections::BTreeSet<(u16, u16)> =
        destroyed_frames.iter().map(|row| row.cell).collect();
    let last = rows.last().copied().expect("frames recorded");
    println!(
        "\nT2-10: order {}; {} frame(s); {} frame(s) on a DESTROYED (0x64/0x65) cell over water, \
         covering {:?}; last cell {:?} (target {:?})",
        if accepted.is_some() {
            "ACCEPTED"
        } else {
            "REFUSED"
        },
        rows.len(),
        destroyed_frames.len(),
        destroyed_visited,
        last.cell,
        span.approach_b,
    );

    assert!(
        destroyed_frames.is_empty(),
        "the tank drove onto a destroyed (0x64/0x65) low-bridge cell over water: {:?}",
        destroyed_visited,
    );

    let first_destroyed_on_route = *on_route.first().expect("a destroyed cell on the route");
    let near_edge = offset(first_destroyed_on_route, (-span.step.0, -span.step.1))
        .expect("the cell before the break is in bounds");
    assert!(
        rows.iter().all(|row| row.cell == span.approach_a),
        "the tank left its approach {:?} on an order the zone test drops; cells visited {:?}",
        span.approach_a,
        rows.iter().map(|row| row.cell).collect::<Vec<_>>(),
    );
    let tank = scenario.sim().entities().get(entity_id).expect("the tank");
    assert!(
        tank.locomotor
            .as_ref()
            .and_then(|l| l.selected_drive_runtime())
            .and_then(|r| r.retained())
            .is_some_and(|drive| drive.destination().is_none()),
        "the zone test did not clear the Drive destination"
    );

    assert!(
        span.water_gap.contains(&near_edge) && span.water_gap.contains(&first_destroyed_on_route),
        "the near edge {near_edge:?} and the break {first_destroyed_on_route:?} are not both \
         water-backed, so this run does not isolate the damage overlay: {:?}",
        span.water_gap,
    );

    assert_ne!(
        last.cell, span.approach_b,
        "the tank completed the crossing over a destroyed low bridge"
    );
    println!(
        "T2-10: the break at {first_destroyed_on_route:?} splits the zone; the first Process \
         dropped the order and the tank stayed at {:?}.",
        span.approach_a
    );
}

#[derive(Debug, Clone)]
struct UnderSpanTransect {

    through: (u16, u16),

    perp: (i32, i32),

    band: Vec<(u16, u16)>,

    under_a: Option<(u16, u16)>,

    under_b: Option<(u16, u16)>,

    deck_terrain_level: u8,
}

const UNDER_APPROACH_MARGIN: i32 = 2;

fn build_under_span_transect(
    grid: &PathGrid,
    span: &HighBridgeSpan,
    through: (u16, u16),
) -> UnderSpanTransect {

    let perp = (span.step.1, span.step.0);
    let level = span.deck_terrain_level;

    let mut band = vec![through];

    let mut back = Vec::new();
    let mut cursor = through;
    while let Some(next) = offset(cursor, (-perp.0, -perp.1)) {
        match grid.cell(next.0, next.1) {
            Some(cell) if cell.bridge_structural => {
                back.push(next);
                cursor = next;
            }
            _ => break,
        }
    }
    let band_start = cursor;
    back.reverse();
    back.append(&mut band);
    band = back;
    let mut cursor = through;
    while let Some(next) = offset(cursor, perp) {
        match grid.cell(next.0, next.1) {
            Some(cell) if cell.bridge_structural => {
                band.push(next);
                cursor = next;
            }
            _ => break,
        }
    }
    let band_end = cursor;

    let endpoint = |from: (u16, u16), dir: (i32, i32)| -> Option<(u16, u16)> {
        let cell = offset(
            from,
            (dir.0 * UNDER_APPROACH_MARGIN, dir.1 * UNDER_APPROACH_MARGIN),
        )?;
        let facts = grid.cell(cell.0, cell.1)?;
        (!facts.bridge_structural && facts.ground_level == level).then_some(cell)
    };

    UnderSpanTransect {
        through,
        perp,
        band,
        under_a: endpoint(band_start, (-perp.0, -perp.1)),
        under_b: endpoint(band_end, perp),
        deck_terrain_level: level,
    }
}

struct UnderSpanRun {
    span: HighBridgeSpan,
    cut: UnderSpanTransect,
    start_cell: (u16, u16),
    order_accepted: bool,
    rows: Vec<TickRow>,
}

impl UnderSpanRun {

    fn deck_frames(&self) -> Vec<&TickRow> {
        self.rows
            .iter()
            .filter(|row| row.structural && row.on_bridge)
            .collect()
    }

    fn under_frames(&self) -> Vec<&TickRow> {
        self.rows
            .iter()
            .filter(|row| row.structural && !row.on_bridge)
            .collect()
    }
}

fn assert_under_span_invariant(frames: &[&TickRow]) {
    for row in frames {
        assert!(
            !row.on_bridge,
            "under-span frame on {:?} carries on_bridge: {row:?}",
            row.cell
        );
        assert_eq!(
            i16::from(row.z as i8),
            i16::from(row.terrain_level as i8),
            "under-span frame on {:?} is not at the cell's own ground level: {row:?}",
            row.cell
        );
        assert_ne!(
            i16::from(row.z as i8),
            i16::from(row.terrain_level as i8)
                + crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS as i16,
            "under-span frame on {:?} sits at deck height: {row:?}",
            row.cell
        );
    }
}

fn record_until(
    scenario: &mut crate::headless_scenario::HeadlessScenario,
    entity_id: u64,
    goal: (u16, u16),
) -> Vec<TickRow> {
    let mut rows: Vec<TickRow> = Vec::new();
    let mut idle_frames = 0u32;
    for _ in 0..MAX_TICKS {
        scenario.tick();
        let sim = scenario.sim();
        let Some(entity) = sim.entities().get(entity_id) else {
            panic!("the mover vanished mid-run");
        };
        let cell = (entity.position.rx(), entity.position.ry());
        let Some(facts) = sim
            .path_grid()
            .and_then(|grid| grid.cell(cell.0, cell.1))
            .copied()
        else {
            panic!("the mover left the path grid at {cell:?}");
        };
        let loco_layer = entity.movement_layer_or_ground();
        if entity.category() == crate::map::entities::EntityCategory::Infantry
            && facts.bridge_structural
            && !entity.on_bridge()
        {
            use crate::sim::movement::locomotor::MovementLayer;
            let occupation = sim
                .occupancy()
                .get(cell.0, cell.1)
                .expect("infantry has a live cell list");
            let slot = occupation
                .infantry(MovementLayer::Ground)
                .find_map(|(id, slot)| (id == entity_id).then_some(slot))
                .expect("under-span infantry must occupy a ground subcell");
            assert!(super::bump_crush::FUNCTIONAL_SUB_CELLS.contains(&slot));
            assert!(
                !occupation
                    .infantry(MovementLayer::Bridge)
                    .any(|(id, _)| id == entity_id)
            );
            assert_eq!(loco_layer, MovementLayer::Ground);
            let world_xy = super::ground_pose::position_world_xy(&entity.position);
            assert_eq!(
                entity.position.exact_z_leptons(),
                Some(
                    crate::util::lepton::ground_height_leptons(
                        facts.ground_level,
                        facts.slope_type,
                        world_xy[0],
                        world_xy[1]
                    )
                    .expect("retail ground slope")
                ),
                "Walk must keep the ground surface Z under the span"
            );
        }
        rows.push(TickRow {
            tick: sim.session.tick(),
            cell,
            z: entity.position.z(),
            on_bridge: entity.on_bridge(),
            terrain_level: facts.ground_level,
            structural: facts.bridge_structural,
            bridge_walkable: facts.bridge_walkable,
            transition: facts.transition,
            low_tube: facts.low_bridge_tube_cell,
            stored_deck_level: facts.bridge_deck_level,
            loco_layer,
            prefix_z: facts.effective_cell_z_for_layer(loco_layer),
        });
        if crate::sim::movement::motion_query::is_moving(&entity) != Some(true) {
            idle_frames += 1;
            if idle_frames >= 30 {
                break;
            }
        } else {
            idle_frames = 0;
        }
        if cell == goal {
            break;
        }
    }
    rows
}

fn order_under_high_span(map_file: &str, unit_type: &str) -> Option<UnderSpanRun> {
    let retail = retail_dir()?;
    let _ = crate::util::logging::init_stderr_logger("warn");

    let mut scenario = match headless_scenario::load(&retail, map_file, SEED) {
        Ok(scenario) => scenario,
        Err(error) => panic!("load {map_file}: {error}"),
    };

    let (span, cut) = {
        let grid = scenario.sim().path_grid().expect("navigation published");
        let span = find_high_bridge_span(grid)
            .unwrap_or_else(|| panic!("{map_file} exposes no high-bridge span"));
        let through = span.deck[span.deck.len() / 2];
        let cut = build_under_span_transect(grid, &span, through);
        (span, cut)
    };
    println!(
        "{map_file}: span {:?}..{:?} (terrain level {}), band {:?}..{:?}, under_a={:?} under_b={:?}",
        span.deck.first(),
        span.deck.last(),
        cut.deck_terrain_level,
        cut.band.first(),
        cut.band.last(),
        cut.under_a,
        cut.under_b,
    );
    let (Some(under_a), Some(under_b)) = (cut.under_a, cut.under_b) else {
        println!(
            "{map_file}: no valley-floor cell at terrain level {} on both sides of the band; \
             an under-span order is not expressible on this geometry",
            cut.deck_terrain_level
        );
        return None;
    };

    let owner_name = prepare_commanding_house(&mut scenario);
    bridge_retail_power_fixture::prepare_powered_mover(
        &mut scenario,
        &owner_name,
        unit_type,
        under_a,
    );
    let mut entity_id = None;
    let mut start_cell = under_a;
    for candidate in [
        under_a,
        offset(under_a, (-cut.perp.0, -cut.perp.1)).unwrap_or(under_a),
    ] {
        let SimRuntime {
            simulation,
            resources,
        } = &mut scenario.runtime;
        if let Some(id) = simulation.spawn_object(
            unit_type,
            &owner_name,
            candidate.0,
            candidate.1,
            0,
            &resources.rules,
        ) {
            entity_id = Some(id);
            start_cell = candidate;
            break;
        }
    }
    let Some(entity_id) = entity_id else {
        println!(
            "{map_file}: a {unit_type} cannot be placed on the valley floor at {under_a:?}; \
             this locomotor cannot reach the underside of this span at all"
        );
        return None;
    };
    {
        let SimRuntime {
            simulation,
            resources,
        } = &mut scenario.runtime;
        simulation.resolve_type_handles(&resources.rules);
    }
    {
        let entity = scenario
            .sim()
            .entities()
            .get(entity_id)
            .expect("spawned mover present");
        println!(
            "spawned {unit_type} id={entity_id} at {start_cell:?} z={} on_bridge={}",
            entity.position.z(),
            entity.on_bridge()
        );
    }

    let owner_id = scenario
        .sim()
        .interner
        .get(&owner_name)
        .expect("owner interned");
    let execute_tick = scenario.sim().session.tick() + 1;
    scenario
        .runtime
        .advance_frame(
            &[CommandEnvelope::new(
                owner_id,
                execute_tick,
                Command::Move {
                    entity_id,
                    target_rx: under_b.0,
                    target_ry: under_b.1,
                },
            )],
            SIM_TICK_MS,
            TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("fixture frame must complete");
    let path = accepted_route(&scenario, entity_id).map(|path| path.len());
    println!("ordinary Command::Move {start_cell:?} -> {under_b:?}: path={path:?}");
    if path.is_none() {
        diagnose_rejected_order(
            &mut scenario,
            &owner_name,
            entity_id,
            start_cell,
            under_a,
            under_b,
            &cut.band,
        );
    }

    let rows = if path.is_some() {
        record_until(&mut scenario, entity_id, under_b)
    } else {
        Vec::new()
    };
    print_tick_table(&rows);
    Some(UnderSpanRun {
        span,
        cut,
        start_cell,
        order_accepted: path.is_some(),
        rows,
    })
}

fn judge_under_span_run(run: &UnderSpanRun, unit_type: &str, map_file: &str) {
    let under = run.under_frames();
    let deck = run.deck_frames();

    assert_under_span_invariant(&under);
    let visited: std::collections::BTreeSet<(u16, u16)> =
        run.rows.iter().map(|row| row.cell).collect();
    println!(
        "\n{map_file}/{unit_type}: span {:?}..{:?} at terrain level {}, band {} cell(s) wide; \
         {} frame(s) from {:?}; {} under-span frame(s), {} deck frame(s); \
         visited {} distinct cell(s), last {:?}",
        run.span.deck.first(),
        run.span.deck.last(),
        run.span.deck_terrain_level,
        run.cut.band.len(),
        run.rows.len(),
        run.start_cell,
        under.len(),
        deck.len(),
        visited.len(),
        run.rows.last().map(|row| row.cell),
    );
    if !under.is_empty() {
        println!(
            "UNDER-SPAN OBSERVED on {:?}",
            under
                .iter()
                .map(|row| row.cell)
                .collect::<std::collections::BTreeSet<_>>()
        );
    }

    let violations: Vec<&TickRow> = run
        .rows
        .iter()
        .filter(|row| !row.holds_invariant())
        .collect();
    assert!(
        violations.is_empty(),
        "position.z left the native model on {} frame(s); first: {:?}",
        violations.len(),
        violations.first(),
    );
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn tank_ordered_under_hills_high_bridge_crosses_all_four_ground_lanes() {
    let Some(run) = order_under_high_span("Hills.mmx", "MTNK") else {
        return;
    };
    judge_under_span_run(&run, "MTNK", "Hills.mmx");
    assert_eq!(run.start_cell, (87, 71));
    assert_eq!(run.cut.under_b, Some((87, 78)));
    assert_eq!(run.cut.band, vec![(87, 73), (87, 74), (87, 75), (87, 76)]);
    assert!(
        run.order_accepted,
        "ordinary Move beneath the span must be accepted"
    );
    assert_eq!(run.rows.last().map(|row| row.cell), run.cut.under_b);
    assert!(
        run.deck_frames().is_empty(),
        "the route must stay beneath the deck"
    );
    let under_cells: std::collections::BTreeSet<_> =
        run.under_frames().iter().map(|row| row.cell).collect();
    for cell in &run.cut.band {
        assert!(
            under_cells.contains(cell),
            "under-span route skipped lane {cell:?}"
        );
    }
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn infantry_ordered_under_hills_high_bridge_crosses_all_four_ground_lanes() {
    if retail_dir().is_none() {
        return;
    }
    let run =
        order_under_high_span("Hills.mmx", "E1").expect("E1 must spawn beside the Hills span");
    judge_under_span_run(&run, "E1", "Hills.mmx");
    assert_eq!(run.start_cell, (87, 71));
    assert_eq!(run.cut.under_b, Some((87, 78)));
    assert_eq!(run.cut.band, vec![(87, 73), (87, 74), (87, 75), (87, 76)]);
    assert!(
        run.order_accepted,
        "ordinary Move beneath the span must be accepted"
    );
    assert_eq!(run.rows.last().map(|row| row.cell), run.cut.under_b);
    assert!(
        run.deck_frames().is_empty(),
        "the route must stay beneath the deck"
    );
    let under_cells: std::collections::BTreeSet<_> =
        run.under_frames().iter().map(|row| row.cell).collect();
    for cell in &run.cut.band {
        assert!(
            under_cells.contains(cell),
            "under-span route skipped lane {cell:?}"
        );
    }
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn hover_tank_ordered_under_bay_of_pigs_high_bridge_crosses_all_four_ground_lanes() {
    let Some(run) = order_under_high_span("BayOPigs.mmx", "ROBO") else {
        return;
    };
    judge_under_span_run(&run, "ROBO", "BayOPigs.mmx");
    assert_eq!(run.start_cell, (108, 143));
    assert_eq!(run.cut.under_b, Some((115, 143)));
    assert_eq!(
        run.cut.band,
        vec![(110, 143), (111, 143), (112, 143), (113, 143)]
    );
    assert!(
        run.order_accepted,
        "ordinary Move beneath the span must be accepted"
    );
    assert_eq!(run.rows.last().map(|row| row.cell), run.cut.under_b);
    assert!(
        run.deck_frames().is_empty(),
        "the route must stay beneath the deck"
    );
    let under_cells: std::collections::BTreeSet<_> =
        run.under_frames().iter().map(|row| row.cell).collect();
    for cell in &run.cut.band {
        assert!(
            under_cells.contains(cell),
            "under-span route skipped lane {cell:?}"
        );
    }
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn ship_ordered_under_bay_of_pigs_high_bridge_crosses_all_four_lanes() {
    if retail_dir().is_none() {
        return;
    }
    let run = order_under_high_span("BayOPigs.mmx", "DEST")
        .expect("DEST must spawn on the riverbed beside the BayOPigs span");
    judge_under_span_run(&run, "DEST", "BayOPigs.mmx");
    assert_eq!(run.start_cell, (108, 143));
    assert_eq!(run.cut.under_b, Some((115, 143)));
    assert_eq!(
        run.cut.band,
        vec![(110, 143), (111, 143), (112, 143), (113, 143)]
    );
    assert!(
        run.order_accepted,
        "ordinary Move beneath the span must be accepted"
    );
    assert_eq!(run.rows.last().map(|row| row.cell), run.cut.under_b);
    assert!(
        run.deck_frames().is_empty(),
        "the route must stay beneath the deck"
    );
    let under_cells: std::collections::BTreeSet<_> =
        run.under_frames().iter().map(|row| row.cell).collect();
    for cell in &run.cut.band {
        assert!(
            under_cells.contains(cell),
            "under-span route skipped lane {cell:?}"
        );
    }
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn tank_cannot_reach_the_riverbed_beside_bay_of_pigs_high_bridge() {
    let Some(retail) = retail_dir() else {
        eprintln!("SKIPPED: no retail root (set RA2_DIR or provide config.toml)");
        return;
    };
    use crate::rules::locomotor_type::SpeedType;

    let scenario =
        headless_scenario::load(&retail, "BayOPigs.mmx", SEED).expect("BayOPigs.mmx loads");
    let sim = scenario.sim();
    let grid = sim.path_grid().expect("navigation published");
    let span = find_high_bridge_span(grid).expect("BayOPigs exposes a high span");
    let cut = build_under_span_transect(grid, &span, span.deck[span.deck.len() / 2]);
    let (under_a, under_b) = (
        cut.under_a.expect("west riverbed cell"),
        cut.under_b.expect("east riverbed cell"),
    );
    for cell in [under_a, under_b] {
        let rt = sim
            .resolved_terrain
            .as_ref()
            .and_then(|t| t.cell(cell.0, cell.1))
            .expect("riverbed cell resolved");

        let track_row = rt.speed_costs.cost_for_speed_type(SpeedType::Track);
        println!(
            "riverbed {cell:?}: Track row {track_row:?} water={} zone_type={}",
            rt.land_type == crate::rules::terrain_rules::LandType::Water.as_index(),
            rt.zone_type,
        );
        assert_eq!(
            track_row,
            Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            "the riverbed at {cell:?} has a nonzero Track row; T1-13 now has a BayOPigs arm \
             and this test must be replaced by a real run"
        );
    }
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn deck_and_ground_under_one_high_bridge_cell_are_separate_occupancy_planes() {
    let Some(retail) = retail_dir() else {
        eprintln!("SKIPPED: no retail root (set RA2_DIR or provide config.toml)");
        return;
    };
    let _ = crate::util::logging::init_stderr_logger("warn");

    let mut scenario =
        headless_scenario::load(&retail, "Hills.mmx", SEED).expect("Hills.mmx loads");
    let (span, cut) = {
        let grid = scenario.sim().path_grid().expect("navigation published");
        let span = find_high_bridge_span(grid).expect("Hills exposes a high span");
        let through = span.deck[span.deck.len() / 2];
        let cut = build_under_span_transect(grid, &span, through);
        (span, cut)
    };

    let shared = cut.through;
    let exit = cut.under_b.expect("south valley cell");
    println!(
        "shared cell {shared:?} (terrain level {}, deck level {}); deck mover enters from {:?}, \
         under mover leaves to {exit:?}",
        cut.deck_terrain_level,
        cut.deck_terrain_level + crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS as u8,
        span.approach_a,
    );

    let owner_name = prepare_commanding_house(&mut scenario);

    let deck_id = {
        let SimRuntime {
            simulation,
            resources,
        } = &mut scenario.runtime;
        simulation
            .spawn_object(
                "MTNK",
                &owner_name,
                span.approach_a.0,
                span.approach_a.1,
                0,
                &resources.rules,
            )
            .expect("MTNK placed on the west approach")
    };
    {
        let SimRuntime {
            simulation,
            resources,
        } = &mut scenario.runtime;
        simulation.resolve_type_handles(&resources.rules);
    }
    assert!(
        issue_ordinary_move(&mut scenario, &owner_name, deck_id, shared),
        "the ordinary Move onto the deck was refused"
    );
    let deck_rows = record_until(&mut scenario, deck_id, shared);
    let deck_last = *deck_rows.last().expect("deck mover recorded frames");
    println!(
        "deck mover finished at {:?} z={} on_bridge={}",
        deck_last.cell, deck_last.z, deck_last.on_bridge
    );
    assert_eq!(
        deck_last.cell, shared,
        "the deck mover did not reach the shared cell"
    );
    assert!(deck_last.on_bridge, "the deck mover is not on the deck");
    assert_eq!(
        i16::from(deck_last.z as i8),
        i16::from(deck_last.terrain_level as i8)
            + crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS as i16,
        "the deck mover is not at deck height: {deck_last:?}"
    );

    let under_id = {
        let SimRuntime {
            simulation,
            resources,
        } = &mut scenario.runtime;
        simulation.spawn_object("MTNK", &owner_name, shared.0, shared.1, 0, &resources.rules)
    };
    let Some(under_id) = under_id else {
        println!(
            "a second MTNK could NOT be placed on {shared:?} while the deck above it is \
             occupied — the two planes are not independently occupiable through spawn"
        );
        return;
    };
    let (under_z, under_on_bridge) = {
        let entity = scenario
            .sim()
            .entities()
            .get(under_id)
            .expect("under mover present");
        (entity.position.z(), entity.on_bridge())
    };
    println!("under mover placed on {shared:?}: z={under_z} on_bridge={under_on_bridge}");

    let deck_still = scenario
        .sim()
        .entities()
        .get(deck_id)
        .expect("deck mover still present");
    assert_eq!(
        (deck_still.position.rx(), deck_still.position.ry()),
        shared,
        "placing a mover under the deck displaced the mover on it"
    );
    assert!(
        deck_still.on_bridge(),
        "placing a mover under the deck cleared the deck mover's on_bridge flag"
    );
    assert_eq!(
        i16::from(under_z as i8),
        i16::from(cut.deck_terrain_level as i8),
        "the under mover is not at the cell's own ground level"
    );
    assert!(!under_on_bridge, "the under mover carries on_bridge");
    assert_ne!(
        under_z,
        deck_still.position.z(),
        "the two movers share one height on one cell"
    );

    assert!(
        issue_ordinary_move(&mut scenario, &owner_name, under_id, exit),
        "the ordinary Move out from under the span was refused"
    );
    let rows = record_until(&mut scenario, under_id, exit);
    print_tick_table(&rows);
    let under_frames: Vec<&TickRow> = rows.iter().filter(|row| row.structural).collect();
    println!(
        "{} frame(s) leaving the underside, {} of them on a stamped cell; last {:?}",
        rows.len(),
        under_frames.len(),
        rows.last().map(|row| row.cell),
    );
    assert!(
        !under_frames.is_empty(),
        "the under mover never occupied a stamped cell, so nothing about the under-span state \
         was observed"
    );
    assert_under_span_invariant(&under_frames);
    let violations: Vec<&TickRow> = rows.iter().filter(|row| !row.holds_invariant()).collect();
    assert!(
        violations.is_empty(),
        "position.z left the native model on {} frame(s); first: {:?}",
        violations.len(),
        violations.first(),
    );

    let deck_end = scenario
        .sim()
        .entities()
        .get(deck_id)
        .expect("deck mover survived the under mover's drive");
    println!(
        "deck mover after the under drive: cell ({},{}) z={} on_bridge={}",
        deck_end.position.rx(),
        deck_end.position.ry(),
        deck_end.position.z(),
        deck_end.on_bridge()
    );
    assert_eq!(
        (deck_end.position.rx(), deck_end.position.ry()),
        shared,
        "the deck mover moved while a unit drove out from underneath it"
    );
    assert!(
        deck_end.on_bridge(),
        "the deck mover lost on_bridge while a unit drove out from underneath it"
    );
}
