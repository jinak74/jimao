use super::Simulation;
use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_flat_cell};
use crate::map::waypoints::Waypoint;
use crate::sim::world::sim_state_access::effective_shared_cell_dummy;
use crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map;
use crate::sim::world::trigger_camera::trigger_waypoint_coord;
use crate::sim::world::trigger_camera::trigger_waypoint_location;
use serde_json::{Value, json};
use std::collections::HashMap;

#[test]
fn eleven_original_waypoint_location_controls_keep_receiver_identity_and_signed_height() {
    for (request, real, level, slope, flags, point) in [
        ((12, 17), Some((12, 17)), 0, 0, 0, [3200, 4480, 0]),
        ((12, 17), Some((12, 17)), 2, 1, 0, [3200, 4480, 260]),
        ((12, 17), Some((12, 17)), 2, 0, 0x100, [3200, 4480, 624]),
        ((12, 17), Some((12, 17)), 2, 0, 0x400, [3200, 4480, 624]),
        ((512, 0), Some((0, 1)), 2, 0, 0, [128, 384, 208]),
        ((512, 0), Some((0, 1)), 2, 0, 0x100, [128, 384, 624]),
        ((-1, -1), None, -3, 0, 0, [-128, -128, -311]),
        ((-1, -1), None, -3, 0, 0x400, [-128, -128, 105]),
        (
            (32767, -32768),
            None,
            127,
            15,
            0,
            [8388480, -8388480, 13312],
        ),
        (
            (-32768, 32767),
            None,
            -128,
            4,
            0x500,
            [-8388480, 8388480, -12843],
        ),
        ((12, 17), Some((12, 17)), -3, 0, 0, [3200, 4480, -311]),
    ] {
        let mut terrain = crate::map::resolved_terrain::test_grid(32, 32, test_flat_cell);
        terrain.test_set_native_allocated_cells(&real.into_iter().collect::<Vec<_>>());
        let identity = if let Some((x, y)) = real {
            terrain.cell_mut_for_test(x, y).unwrap().slope_type = slope;
            terrain.native_cell_identity((x as i16, y as i16))
        } else {
            terrain.shared_cell_dummy().set_level_slope(level, slope);
            NativeCellIdentity::Dummy
        };
        terrain.write_native_cell_level(identity, level as u8);
        terrain.write_native_cell_flags(identity, flags);
        let mut sim = Simulation::with_seed(7);
        install_resolved_terrain_for_new_map(
            &mut sim.terrain_objects,
            &mut sim.houses,
            &mut sim.movement_pass_cache,
            &mut sim.resolved_terrain,
            &mut sim.shared_cell_dummy,
            &mut sim.real_cell_bridge_flags_0x1180,
            &mut sim.dynamic_terrain_cells,
            &mut sim.ice_cracks,
            terrain,
        );
        sim.session.install_waypoints(&HashMap::from([(
            7,
            Waypoint {
                index: 7,
                rx: request.0 as u16,
                ry: request.1 as u16,
            },
        )]));
        let rng = sim.scenario_rng.native_state_hex();
        assert_eq!(
            trigger_waypoint_location(&sim.session, sim.resolved_terrain.as_ref(), 7),
            Some(point),
            "{request:?} {real:?}"
        );
        assert_eq!(sim.scenario_rng.native_state_hex(), rng);
        if real.is_none() {
            assert_eq!(
                effective_shared_cell_dummy(sim.resolved_terrain.as_ref(), &sim.shared_cell_dummy)
                    .snapshot()
                    .coord,
                request
            );
        }
    }
}
