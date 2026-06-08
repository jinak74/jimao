use super::*;
use crate::map::resolved_terrain::DynamicTerrainCellState;
use crate::sim::snapshot::GameSnapshot;

#[test]
fn retained_pavement_restore_preserves_damaged_radar_colors_and_validity() {
    use crate::map::resolved_terrain::RadarColorMetadata;
    for valid in [false, true] {
        let mut cell = crate::sim::world::lifecycle_tests::common_raw_terrain_cell(0, 0, 0, false);
        cell.final_tile_index = 42;
        cell.has_damaged_data = true;
        cell.radar_left = [1, 2, 3];
        cell.radar_right = [4, 5, 6];
        let mut initial = ResolvedTerrainGrid::from_cells(1, 1, vec![cell]);
        initial.test_set_radar_color_valid(0, 0, false);
        let damaged = RadarColorMetadata {
            left: [100, 110, 120],
            right: [130, 140, 150],
            valid,
        };
        initial.test_set_damaged_radar_metadata(0, 0, damaged);
        let mut live = initial.clone();
        let native = live.native_cell_identity((0, 0));
        live.write_pavement_flags(
            native,
            live.native_cell_flags(native) | crate::map::bridge_pavement::DAMAGED_PAVEMENT,
        );
        let saved = DynamicTerrainCellState::capture(live.cell(0, 0).unwrap());
        assert!(initial.apply_dynamic_cell_state(0, 0, &saved));
        assert_eq!(initial.current_tile_radar_metadata(0, 0), Some(damaged));
        assert!(
            !initial.radar_color_valid(0, 0),
            "pristine sparse validity must also survive scalar restore"
        );
    }
}
