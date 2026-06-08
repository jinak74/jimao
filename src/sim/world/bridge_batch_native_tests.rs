use crate::sim::pathfinding::zone_build::hierarchy::build_zone_hierarchy_with_query;
use crate::sim::pathfinding::zone_build::{
    assert_native_hierarchy_graphs, hierarchy_native_bounds, hierarchy_native_fixture,
};

struct BatchTrace<'a, 'world> {
    live: &'a mut LivePublication<'world>,
    queries: Vec<(i16, i16)>,
    recalcs: Vec<(i16, i16)>,
    patches: Vec<(i16, i16)>,
}

impl ZoneBatchHost for BatchTrace<'_, '_> {
    type Error = String;
    fn admitted(&mut self, coord: CellCoord) -> Result<bool, String> {
        self.queries.push(coord);
        ZoneBatchHost::admitted(self.live, coord)
    }
    fn clear_fine_zone(&mut self, coord: CellCoord) -> Result<(), String> {
        ZoneBatchHost::clear_fine_zone(self.live, coord)
    }
    fn recalc_at(&mut self, coord: CellCoord) -> Result<(), String> {
        assert_eq!(self.live.fine_zone(coord)?, 0, "clear must precede Recalc");
        let terrain = self.live.terrain();
        let actual = terrain
            .native_fixed_cell_index(coord.0, coord.1)
            .map(|i| {
                let cell = &terrain.cells()[i];
                (cell.rx as i16, cell.ry as i16)
            })
            .unwrap_or(coord);
        self.recalcs.push(actual);
        ZoneBatchHost::recalc_at(self.live, coord)
    }
    fn fine_zone(
        &self,
        coord: CellCoord,
    ) -> Result<crate::sim::pathfinding::zone_map::ZoneId, String> {
        ZoneBatchHost::fine_zone(self.live, coord)
    }
    fn patch_hierarchy(&mut self, coord: CellCoord) -> Result<(), String> {
        self.patches.push(coord);
        ZoneBatchHost::patch_hierarchy(self.live, coord)
    }
}

fn batch_coord(value: &serde_json::Value) -> CellCoord {
    (
        value[0].as_i64().unwrap() as i16,
        value[1].as_i64().unwrap() as i16,
    )
}

fn bridge_batch_simulation(case: &serde_json::Value) -> Simulation {
    let input = &case["input"];
    let label = input["name"].as_str().unwrap();
    let (mut base, mut terrain, records) = hierarchy_native_fixture(input);
    assert!(
        records.is_empty(),
        "current native batch fixtures have no bridge records"
    );
    let width = terrain.width();
    let bounds = hierarchy_native_bounds(input);
    for (row, values) in base
        .raw_zone_ids_by_row_mut_for_test()
        .iter_mut()
        .zip(case["initial"]["raw_rows"].as_array().unwrap())
    {
        *row = values
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_u64().unwrap() as crate::sim::pathfinding::zone_map::ZoneId)
            .collect();
    }
    crate::map::resolved_terrain::install_bridge_batch_test_catalog(
        &mut terrain,
        input["slope_recalc"].as_bool().unwrap_or(false),
    );
    let path = PathGrid::from_resolved_terrain(&terrain);
    let size = (
        input["size"][0].as_i64().unwrap() as i32,
        input["size"][1].as_i64().unwrap() as i32,
    );
    let mut zones = ZoneGrid::build_with_native_map_context(
        &path,
        &terrain,
        &records,
        Some(size),
        Some(bounds),
    );
    *zones.base_topology_mut_for_test() = base.clone();
    zones.replace_hierarchy(build_zone_hierarchy_with_query(
        &base,
        Some(&terrain),
        &records,
        width,
        width,
        &mut |x, y| {
            crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                (x, y),
                Some(bounds),
                Some(&terrain),
            )
        },
    ));
    assert_native_hierarchy_graphs(
        zones.hierarchy_for(MovementZone::Normal).unwrap(),
        &terrain,
        &case["initial"],
        label,
    );
    let mut sim = Simulation::with_seed(0x586990);
    *sim.playfield_bounds = Some(bounds);
    *sim.bridge_state = Some(BridgeRuntimeState::from_resolved_terrain_with_map_size(
        &terrain, true, 300, size,
    ));
    *sim.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(width, width));
    *sim.path_grid = Some(Arc::new(path));
    *sim.zone_grid = Some(zones.into());
    sim.install_resolved_terrain_for_new_map(terrain);
    sim
}
