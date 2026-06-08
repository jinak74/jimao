use crate::map::authored_overlay::NativeOverlayMapShape;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::tiberium_cell::{GerminatedCell, spread_cell_germinate_without_randomization};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::tiberium_type::TiberiumTypeRegistry;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct GeneratedCellAttributesReceipt {

    real_cells: u32,

    unallocated_cells: u32,

    germinated_cells: u32,

    tiberium_value_total: i32,
}

pub(super) fn finish_generated_ore(
    occupancy: &OccupancyGrid,
    terrain_objects: &TerrainObjectStore,
    ore_growth_config: &mut OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    terrain: Option<&ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    rules: &crate::rules::ruleset::RuleSet,
    overlay_registry: &OverlayTypeRegistry,
    basic: &crate::map::basic::BasicSection,
    native_rect: (u16, u16),
) -> Result<GeneratedCellAttributesReceipt, crate::rules::overlay_types::TiberiumImageError> {
    let queues = crate::sim::runtime::initialize_native_tiberium_queues(
        occupancy,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        terrain,
        overlay_grid.as_ref(),
        basic,
        rules,
        overlay_registry,
        native_rect,
    )?
    .expect("generated population installed its cell overlay grid");
    log::info!(
        "Initialized generated native tiberium queues before germination: {} growth, {} spread",
        queues.growth_entries,
        queues.spread_entries,
    );
    let receipt = run_generated_final_cell_attributes(
        terrain.expect("generated population installed its terrain"),
        overlay_grid
            .as_mut()
            .expect("generated population installed its cell overlay grid"),
        &rules.tiberium_types,
        overlay_registry,
        native_rect.0,
        native_rect.1,
    )?;
    log::info!(
        "Generated final InitCellAttributes(1): {} of {} real cells germinated (value total {})",
        receipt.germinated_cells,
        receipt.real_cells,
        receipt.tiberium_value_total,
    );
    if receipt.unallocated_cells != 0 {
        log::error!(
            "Generated final InitCellAttributes(1) reached {} unallocated iterator cells",
            receipt.unallocated_cells
        );
    }
    Ok(receipt)
}

fn resolve_real_cell(terrain: &ResolvedTerrainGrid, x: i16, y: i16) -> Option<(u16, u16)> {
    terrain.native_fixed_cell_index(x, y).and_then(|_| {
        terrain
            .cell_grid()
            .canonical_coord(i32::from(x), i32::from(y))
    })
}

fn run_generated_final_cell_attributes(
    terrain: &ResolvedTerrainGrid,
    overlay_grid: &mut OverlayGrid,
    tiberium_types: &TiberiumTypeRegistry,
    overlay_registry: &OverlayTypeRegistry,
    map_width: u16,
    map_height: u16,
) -> Result<GeneratedCellAttributesReceipt, crate::rules::overlay_types::TiberiumImageError> {
    let dummy = terrain.shared_cell_dummy();
    let mut receipt = GeneratedCellAttributesReceipt::default();
    let shape = NativeOverlayMapShape::new(i32::from(map_width), i32::from(map_height));
    for (x, y) in shape.recalc_cells() {
        let Some((rx, ry)) = resolve_real_cell(terrain, x, y) else {
            receipt.unallocated_cells += 1;
            continue;
        };
        receipt.real_cells += 1;
        let receiver_overlay_id = overlay_grid.cell(rx, ry).overlay_id;
        let germinated = {
            let overlay_grid: &OverlayGrid = overlay_grid;
            spread_cell_germinate_without_randomization(
                tiberium_types,
                overlay_registry,
                receiver_overlay_id,
                (x, y),
                |(nx, ny)| match resolve_real_cell(terrain, nx, ny) {
                    Some((nrx, nry)) => {
                        let neighbor = overlay_grid.cell(nrx, nry);
                        (neighbor.overlay_id, neighbor.overlay_data)
                    }
                    None => {
                        dummy.stamp_coord(i32::from(nx), i32::from(ny));
                        dummy.overlay_fields()
                    }
                },
            )?
        };
        let Some(GerminatedCell { density, value }) = germinated else {
            continue;
        };

        overlay_grid.write_cell_data(rx, ry, density);
        receipt.germinated_cells += 1;
        receipt.tiberium_value_total = receipt.tiberium_value_total.wrapping_add(value);
    }
    Ok(receipt)
}

#[cfg(all(test, tests_sim_t_z))]
mod tests {
    use super::*;
    use crate::map::tiberium_cell::ORE_DENSITY_BY_NEIGHBOR_COUNT;

    use crate::map::basic::BasicSection;
    use crate::map::resolved_terrain::ResolvedTerrainCell;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::world::Simulation;

    const STORAGE: u16 = 16;
    const MAP_WIDTH: u16 = 8;
    const MAP_HEIGHT: u16 = 8;

    fn flat_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
        ResolvedTerrainCell {
            speed_costs: crate::map::resolved_terrain::TEST_OPEN_SPEED_COSTS,
            base_speed_costs: crate::map::resolved_terrain::TEST_OPEN_SPEED_COSTS,
            ..crate::map::resolved_terrain::test_tiberium_cell(rx, ry)
        }
    }

    fn flat_terrain() -> ResolvedTerrainGrid {
        crate::map::resolved_terrain::test_grid(STORAGE, STORAGE, flat_cell)
    }

    const ORE: u8 = 0;
    const GEM: u8 = 27;
    const ROCK: u8 = 28;

    fn two_class_rules() -> (RuleSet, OverlayTypeRegistry) {
        let mut ini = String::from(
            "[General]\nTiberiumGrows=yes\nTiberiumSpreads=yes\n\
             [InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
             [Tiberiums]\n0=Riparius\n1=Cruentus\n\
             [Riparius]\nImage=1\nValue=25\nGrowth=2200\nGrowthPercentage=.06\n\
             Spread=2200\nSpreadPercentage=.06\n\
             [Cruentus]\nImage=2\nValue=50\nGrowth=2200\nGrowthPercentage=.06\n\
             Spread=2200\nSpreadPercentage=.06\n\
             [OverlayTypes]\n0=ORE\n",
        );
        for index in 1..GEM {
            ini.push_str(&format!("{index}=FILL{index}\n"));
        }
        ini.push_str(&format!(
            "{GEM}=GEM\n{ROCK}=ROCK\n[ORE]\nTiberium=yes\n[GEM]\nTiberium=yes\n[ROCK]\nIsARock=yes\n"
        ));
        let ini = IniFile::from_str(&ini);
        let ini = crate::rules::tiberium_type::with_tiberium_image_slots(&ini);
        let rules = RuleSet::from_ini(&ini).expect("germination rules");
        let registry = OverlayTypeRegistry::from_ini(&ini, None);
        assert_eq!(
            registry
                .tiberium_type_for_overlay(&rules.tiberium_types, GEM)
                .unwrap()
                .map(|id| id.0),
            Some(1),
            "the gem overlay must resolve to the second TiberiumClass"
        );
        (rules, registry)
    }

    fn painted_grid() -> OverlayGrid {
        let mut grid = OverlayGrid::new(STORAGE, STORAGE);
        for ry in 6..=9 {
            for rx in 6..=9 {
                grid.place_overlay(rx, ry, ORE, 5);
            }
        }
        grid.place_overlay(10, 7, GEM, 5);
        grid.place_overlay(10, 8, ROCK, 0);
        grid.place_overlay(12, 12, ORE, 5);

        grid.take_dirty_cells();
        grid
    }

    #[test]
    fn generated_pass_rewrites_every_resource_density_from_same_class_neighbours() {
        let (rules, registry) = two_class_rules();
        let terrain = flat_terrain();
        let mut grid = painted_grid();

        let receipt = run_generated_final_cell_attributes(
            &terrain,
            &mut grid,
            &rules.tiberium_types,
            &registry,
            MAP_WIDTH,
            MAP_HEIGHT,
        )
        .unwrap();

        let mut expected_total = 0i32;
        for ry in 6..=9u16 {
            for rx in 6..=9u16 {
                let on_x_edge = rx == 6 || rx == 9;
                let on_y_edge = ry == 6 || ry == 9;
                let expected = match (on_x_edge, on_y_edge) {
                    (true, true) => 4,
                    (true, false) | (false, true) => 7,
                    (false, false) => 11,
                };
                assert_eq!(
                    grid.cell(rx, ry).overlay_data,
                    expected,
                    "field cell ({rx},{ry})"
                );
                expected_total += (i32::from(expected) + 1) * 25;
            }
        }
        assert_eq!(
            grid.cell(10, 7).overlay_data,
            0,
            "the gem counts no ore neighbours"
        );
        expected_total += 50;
        assert_eq!(grid.cell(10, 8).overlay_data, 0, "the rock is untouched");
        assert_eq!(grid.cell(12, 12).overlay_data, 0, "isolated ore");
        expected_total += 25;
        assert_eq!(
            receipt,
            GeneratedCellAttributesReceipt {
                real_cells: u32::from(MAP_HEIGHT) * (2 * u32::from(MAP_WIDTH) - 1),
                unallocated_cells: 0,
                germinated_cells: 18,
                tiberium_value_total: expected_total,
            }
        );
        assert!(
            grid.take_dirty_cells().is_empty(),
            "a fresh-load density rewrite emits no runtime dirtiness"
        );
    }

    #[test]
    fn generated_pass_counts_the_shared_dummy_for_missing_neighbours_in_native_order() {
        let (rules, registry) = two_class_rules();
        let terrain = flat_terrain();
        let mut grid = OverlayGrid::new(STORAGE, STORAGE);

        grid.place_overlay(15, 9, ORE, 5);
        let dummy = terrain.shared_cell_dummy();
        dummy.set_overlay_fields(Some(ORE), 3);

        let receipt = run_generated_final_cell_attributes(
            &terrain,
            &mut grid,
            &rules.tiberium_types,
            &registry,
            MAP_WIDTH,
            MAP_HEIGHT,
        )
        .unwrap();

        assert_eq!(
            grid.cell(15, 9).overlay_data,
            ORE_DENSITY_BY_NEIGHBOR_COUNT[3]
        );
        assert_eq!(receipt.germinated_cells, 1);
        assert_eq!(
            receipt.tiberium_value_total,
            (i32::from(ORE_DENSITY_BY_NEIGHBOR_COUNT[3]) + 1) * 25
        );
        assert_eq!(
            terrain.dummy_cell_requested_coord(),
            (16, 10),
            "the SE miss is the last stamp in N, NE, E, SE, S, SW, W, NW order"
        );
        assert_eq!(
            dummy.overlay_fields(),
            (Some(0), 3),
            "germination never writes the dummy's identity or state"
        );
    }

    #[test]
    fn generated_queues_are_seeded_before_germination_and_left_alone() {
        let (rules, registry) = two_class_rules();
        let mut sim = Simulation::with_seed(0x0C_0001);
        sim.install_resolved_terrain_for_new_map(flat_terrain());
        let mut grid = painted_grid();

        grid.cell_mut_for_test(7, 7).overlay_data = 0;
        let scenario_before = sim.scenario_rng.state();
        let main_before = sim.main_rng.state();
        let basic = BasicSection::default();
        sim.session.set_tiberium_grows_flag_for_test(true);
        sim.session.set_tiberium_spreads_flag_for_test(true);

        *sim.overlay_grid = Some(grid);
        let receipt = finish_generated_ore(
            &sim.substrate.occupancy,
            &sim.terrain_objects,
            &mut sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            sim.resolved_terrain.as_ref(),
            &mut sim.overlay_grid,
            &rules,
            &registry,
            &basic,
            (MAP_WIDTH, MAP_HEIGHT),
        )
        .unwrap();
        assert_eq!(sim.overlay_grid().unwrap().cell(7, 7).overlay_data, 11);
        assert_eq!(receipt.germinated_cells, 18);
        let class = &sim.ore_growth_state.native_tiberium_state().classes[0];
        assert!(
            class.growth_bitmap.contains(&(7, 7)),
            "queue kept painted density"
        );
        assert!(!class.spread_bitmap.contains(&(7, 7)));
        assert_eq!(sim.scenario_rng.state(), scenario_before);
        assert_eq!(sim.main_rng.state(), main_before);
    }
}
