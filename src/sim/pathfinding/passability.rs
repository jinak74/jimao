use crate::rules::locomotor_type::MovementZone;

pub use crate::rules::terrain_rules::{LandType, tmp_terrain_to_land_type};

pub const PASS_OK: u8 = 1;
pub const PASS_BLOCKED: u8 = 2;
#[cfg(any(test, feature = "test-support"))]
pub const PASS_OUTSIDE_SENTINEL: u8 = 3;

pub const ZONE_LAYER_COUNT: usize = 13;

pub const TERRAIN_TYPE_COUNT: usize = 8;

pub const MOVEMENT_ZONE_PASSABILITY: [[u8; TERRAIN_TYPE_COUNT]; ZONE_LAYER_COUNT] = [

    [1, 2, 2, 2, 2, 2, 2, 3],

    [1, 1, 2, 2, 2, 2, 2, 3],

    [1, 1, 1, 2, 2, 2, 2, 3],

    [1, 1, 1, 1, 1, 1, 2, 3],

    [1, 1, 2, 1, 1, 2, 2, 3],

    [1, 2, 2, 1, 1, 2, 2, 3],

    [1, 1, 1, 2, 2, 2, 1, 3],

    [1, 2, 2, 2, 2, 1, 2, 3],

    [1, 1, 1, 2, 2, 1, 2, 3],

    [1, 1, 1, 1, 1, 1, 1, 3],

    [2, 2, 2, 2, 1, 2, 2, 3],

    [2, 2, 2, 1, 1, 2, 2, 3],

    [1, 1, 1, 2, 2, 2, 2, 3],
];

pub fn is_passable_for_zone(reduced_zone_type: u8, mz: MovementZone) -> bool {
    if reduced_zone_type as usize >= TERRAIN_TYPE_COUNT {
        return false;
    }
    let Some(layer) = mz.matrix_row() else {
        return false;
    };
    MOVEMENT_ZONE_PASSABILITY[layer][reduced_zone_type as usize] == PASS_OK
}

#[cfg(any(test, feature = "test-support"))]
pub fn passability_value(zone_layer: usize, reduced_zone_type: u8) -> u8 {
    if zone_layer >= ZONE_LAYER_COUNT || reduced_zone_type as usize >= TERRAIN_TYPE_COUNT {
        return PASS_OUTSIDE_SENTINEL;
    }
    MOVEMENT_ZONE_PASSABILITY[zone_layer][reduced_zone_type as usize]
}

pub fn combine_team_movement_zones(first: MovementZone, second: MovementZone) -> MovementZone {
    let (Some(first_row), Some(second_row)) = (first.matrix_row(), second.matrix_row()) else {
        return MovementZone::Invalid;
    };
    let first_values = MOVEMENT_ZONE_PASSABILITY[first_row];
    let second_values = MOVEMENT_ZONE_PASSABILITY[second_row];
    let mut best = MovementZone::Invalid;
    let mut best_score = 0_u8;

    for (candidate_index, candidate_values) in MOVEMENT_ZONE_PASSABILITY.iter().enumerate() {
        let mut valid = true;
        let mut score = 0_u8;
        for column in 0..TERRAIN_TYPE_COUNT {
            let candidate = candidate_values[column];
            let first = first_values[column];
            let second = second_values[column];
            if (first == PASS_BLOCKED || second == PASS_BLOCKED) && candidate == PASS_OK {
                valid = false;
                break;
            }
            if first == PASS_OK && second == PASS_OK && candidate == PASS_OK {
                score += 1;
            }
        }
        if valid && score > best_score {
            best_score = score;
            best = MovementZone::all_ground()[candidate_index];
        }
    }

    best
}

#[cfg(all(test, any(tests_sim_pathfinding, tests_sim_movement)))]
mod tests {
    use super::*;

    const VERIFIED_NATIVE_ROWS: [[u8; TERRAIN_TYPE_COUNT]; ZONE_LAYER_COUNT] = [
        [1, 2, 2, 2, 2, 2, 2, 3],
        [1, 1, 2, 2, 2, 2, 2, 3],
        [1, 1, 1, 2, 2, 2, 2, 3],
        [1, 1, 1, 1, 1, 1, 2, 3],
        [1, 1, 2, 1, 1, 2, 2, 3],
        [1, 2, 2, 1, 1, 2, 2, 3],
        [1, 1, 1, 2, 2, 2, 1, 3],
        [1, 2, 2, 2, 2, 1, 2, 3],
        [1, 1, 1, 2, 2, 1, 2, 3],
        [1, 1, 1, 1, 1, 1, 1, 3],
        [2, 2, 2, 2, 1, 2, 2, 3],
        [2, 2, 2, 1, 1, 2, 2, 3],
        [1, 1, 1, 2, 2, 2, 2, 3],
    ];

    #[test]
    fn gsi_04_04_matrix_matches_verified_native_dump() {
        assert_eq!(MOVEMENT_ZONE_PASSABILITY, VERIFIED_NATIVE_ROWS);
    }

    #[test]
    fn gsi_04_04_impassable_zone_type_retains_row_specific_one_or_two() {

        for (layer, row) in MOVEMENT_ZONE_PASSABILITY.iter().enumerate() {
            let expected = if layer == 6 || layer == 9 {
                PASS_OK
            } else {
                PASS_BLOCKED
            };
            assert_eq!(
                row[6], expected,
                "Zone layer {} on Impassable ZoneType",
                layer
            );
        }
    }

    #[test]
    fn gsi_04_04_raw_three_is_only_outside_and_oob_sentinel() {
        for (layer, row) in MOVEMENT_ZONE_PASSABILITY.iter().enumerate() {
            assert_eq!(
                row[7], PASS_OUTSIDE_SENTINEL,
                "Zone layer {} on Outside ZoneType",
                layer
            );
            assert_ne!(row[6], PASS_OUTSIDE_SENTINEL);
        }
        assert_eq!(
            passability_value(ZONE_LAYER_COUNT, 0),
            PASS_OUTSIDE_SENTINEL
        );
        assert_eq!(
            passability_value(0, TERRAIN_TYPE_COUNT as u8),
            PASS_OUTSIDE_SENTINEL
        );
    }

    #[test]
    fn movement_zone_is_direct_index() {

        assert_eq!(MovementZone::Normal.matrix_row(), Some(0));
        assert_eq!(MovementZone::Crusher.matrix_row(), Some(1));
        assert_eq!(MovementZone::Destroyer.matrix_row(), Some(2));
        assert_eq!(MovementZone::AmphibiousDestroyer.matrix_row(), Some(3));
        assert_eq!(MovementZone::AmphibiousCrusher.matrix_row(), Some(4));
        assert_eq!(MovementZone::Amphibious.matrix_row(), Some(5));
        assert_eq!(MovementZone::Subterranean.matrix_row(), Some(6));
        assert_eq!(MovementZone::Infantry.matrix_row(), Some(7));
        assert_eq!(MovementZone::InfantryDestroyer.matrix_row(), Some(8));
        assert_eq!(MovementZone::Fly.matrix_row(), Some(9));
        assert_eq!(MovementZone::CrusherAll.matrix_row(), Some(12));
    }

    #[test]
    fn invalid_movement_zone_is_not_passable() {
        assert_eq!(MovementZone::Invalid.matrix_row(), None);
        assert!(!is_passable_for_zone(0, MovementZone::Invalid));
    }

    #[test]
    fn gsi_04_05_team_type_zone_combine_uses_strict_native_score_and_ties() {
        assert_eq!(
            combine_team_movement_zones(MovementZone::Normal, MovementZone::Fly),
            MovementZone::Normal,
            "Fly is the constructor-neutral row"
        );
        assert_eq!(
            combine_team_movement_zones(MovementZone::CrusherAll, MovementZone::Fly),
            MovementZone::Destroyer,
            "identical rows 2 and 12 tie, so the lower native candidate wins"
        );
        assert_eq!(
            combine_team_movement_zones(MovementZone::Fly, MovementZone::CrusherAll),
            MovementZone::Destroyer,
            "the verified selector is symmetric for valid rows"
        );
    }

    #[test]
    fn gsi_04_05_team_type_zone_combine_matches_all_invalid_pairs() {
        let expected = [
            (0, 10),
            (0, 11),
            (1, 10),
            (1, 11),
            (2, 10),
            (2, 11),
            (6, 10),
            (6, 11),
            (7, 10),
            (7, 11),
            (8, 10),
            (8, 11),
            (10, 12),
            (11, 12),
        ];
        for first in 0..ZONE_LAYER_COUNT {
            for second in first..ZONE_LAYER_COUNT {
                let actual = combine_team_movement_zones(
                    MovementZone::all_ground()[first],
                    MovementZone::all_ground()[second],
                ) == MovementZone::Invalid;
                assert_eq!(
                    actual,
                    expected.contains(&(first, second)),
                    "invalid-pair verdict for rows {first}+{second}"
                );
            }
        }
    }

    #[test]
    fn gsi_04_05_invalid_team_type_zone_is_absorbing() {
        for &valid in MovementZone::all_ground() {
            assert_eq!(
                combine_team_movement_zones(MovementZone::Invalid, valid),
                MovementZone::Invalid
            );
            assert_eq!(
                combine_team_movement_zones(valid, MovementZone::Invalid),
                MovementZone::Invalid
            );
        }
    }

    #[test]
    fn tmp_unknown_bytes_default_to_clear() {
        for byte in 16..=255u8 {
            assert_eq!(
                tmp_terrain_to_land_type(byte),
                LandType::Clear,
                "TMP byte {}",
                byte
            );
        }
    }

    #[test]
    fn gsi_04_04_land_type_discriminants_match_retail_order() {
        assert_eq!(LandType::Clear.as_index(), 0);
        assert_eq!(LandType::Road.as_index(), 1);
        assert_eq!(LandType::Water.as_index(), 2);
        assert_eq!(LandType::Rock.as_index(), 3);
        assert_eq!(LandType::Wall.as_index(), 4);
        assert_eq!(LandType::Tiberium.as_index(), 5);
        assert_eq!(LandType::Beach.as_index(), 6);
        assert_eq!(LandType::Rough.as_index(), 7);
        assert_eq!(LandType::Ice.as_index(), 8);
        assert_eq!(LandType::Railroad.as_index(), 9);
        assert_eq!(LandType::Tunnel.as_index(), 10);
        assert_eq!(LandType::Weeds.as_index(), 11);
    }

    #[test]
    fn gsi_04_04_all_tmp_bytes_use_native_conversion_table() {
        let expected = [
            LandType::Clear,
            LandType::Ice,
            LandType::Ice,
            LandType::Ice,
            LandType::Ice,
            LandType::Tunnel,
            LandType::Railroad,
            LandType::Rock,
            LandType::Rock,
            LandType::Water,
            LandType::Beach,
            LandType::Road,
            LandType::Road,
            LandType::Clear,
            LandType::Rough,
            LandType::Rock,
        ];
        for (raw, expected) in expected.into_iter().enumerate() {
            assert_eq!(tmp_terrain_to_land_type(raw as u8), expected, "TMP {raw}");
        }
    }
}
