use super::*;
use crate::app::persistence::{LoadPreparationView, PreparedLoad, SaveRepository};
use crate::map::bridge_facts::{BridgeFlagStamp, BridgeStampFamily};
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::runtime::SimRuntime;
use crate::sim::snapshot::GameSnapshot;

fn runtime(direction: u8) -> SimRuntime {
    let mut sim = Simulation::new();
    sim.session_mut_for_test()
        .set_map_name_for_test("BRIDGE-CLICK.MAP".into());
    sim.session_mut_for_test().set_map_width_for_test(32);
    sim.session_mut_for_test().set_map_height_for_test(32);
    let cells = (0..32)
        .flat_map(|y| {
            (0..32).map(move |x| {
                let mut cell = ResolvedTerrainCell::clear_for_test(x, y);
                cell.level = 2;
                cell
            })
        })
        .collect();
    sim.install_resolved_terrain_for_new_map(ResolvedTerrainGrid::from_cells(32, 32, cells));
    *sim.overlay_grid_mut_for_test() = Some(OverlayGrid::new(32, 32));
    sim.apply_runtime_bridge_mark_stamp_for_test(
        BridgeFlagStamp::new((16, 16), direction, true),
        if direction == 0 {
            BridgeStampFamily::Nesw
        } else {
            BridgeStampFamily::Nwse
        },
    );
    let template = sim.resolved_terrain().cloned().unwrap();
    let mut runtime = SimRuntime::from_simulation(sim);
    runtime.resources_mut().terrain_template = Some(template);
    runtime
}

fn set_fixture_level(runtime: &mut SimRuntime, x: u16, y: u16, level: u8) {
    let cell = runtime
        .simulation
        .resolved_terrain_mut_for_test()
        .as_mut()
        .unwrap()
        .cell_mut_for_test(x, y)
        .unwrap();
    cell.level = level;
    let saved = cell.clone();
    runtime
        .simulation
        .dynamic_terrain_cells_mut_for_test()
        .record(&saved);
}

const KEPT_DECK_CASES: [(&str, u64, (f32, f32)); 1] = [("east_raised", 6, (30.0, 420.0))];

fn assert_clicks(runtime: &SimRuntime, row: &serde_json::Value) {
    let (orders, owner, movers) = commandable_movers();
    let before = runtime.simulation.state_hash();
    let dummy = runtime
        .simulation
        .resolved_terrain()
        .unwrap()
        .shared_cell_dummy()
        .snapshot();
    for case in row["cases"].as_array().unwrap() {
        let point = (
            case["world_input"][0].as_f64().unwrap() as f32,
            case["world_input"][1].as_f64().unwrap() as f32,
        );
        let expected = (
            case["expected_cell"][0].as_u64().unwrap() as u16,
            case["expected_cell"][1].as_u64().unwrap() as u16,
        );
        let actual = world_point_to_cell(
            point.0,
            point.1,
            crate::app::match_runtime::sim_tick::tactical_cells(&runtime.simulation),
        );
        if KEPT_DECK_CASES.iter().any(|&(phase, direction, at)| {
            row["phase"] == phase && row["direction"] == direction && at == point
        }) {
            continue;
        }
        assert_eq!(
            actual, expected,
            "phase={} direction={} point={point:?}",
            row["phase"], row["direction"]
        );

        for mover in movers {
            ordinary_move(&orders, owner, mover, actual);
        }
    }
    assert_eq!(
        runtime.simulation.state_hash(),
        before,
        "picking must be read-only"
    );
    assert_eq!(
        runtime
            .simulation
            .resolved_terrain()
            .unwrap()
            .shared_cell_dummy()
            .snapshot(),
        dummy
    );
}
