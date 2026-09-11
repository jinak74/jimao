use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::locomotor_type::SpeedType;
use crate::sim::movement::ground_pose;
use crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;
use crate::util::native_x87::{MaskedX87Chop53 as X, MaskedX87Ordering, NativeF64Bits};

const TERRAIN_SPEED_MAX: NativeF64Bits = NativeF64Bits::ONE;

const ZERO_COMBINED_SUBSTITUTE: NativeF64Bits = NativeF64Bits::HALF;

const DAMAGED_MOVER_SPEED_FACTOR: NativeF64Bits = NativeF64Bits::from_bits(0x3fe8_0000_0000_0000);

pub fn is_at_or_below_condition_yellow(
    current_hp: i32,
    strength: i32,
    condition_yellow: f64,
) -> bool {
    use crate::util::native_x87::MaskedX87Ordering::{Equal, Less, Unordered};
    matches!(
        crate::sim::combat::Health::new(current_hp).compare_ratio(strength, condition_yellow),
        Less | Equal | Unordered
    )
}

#[derive(Debug, Clone, Copy)]
pub struct TerrainSpeedConfig {

    pub tracked_uphill: NativeF64Bits,

    pub tracked_downhill: NativeF64Bits,

    pub wheeled_uphill: NativeF64Bits,

    pub wheeled_downhill: NativeF64Bits,
}

impl Default for TerrainSpeedConfig {

    fn default() -> Self {
        Self {
            tracked_uphill: NativeF64Bits::ONE,
            tracked_downhill: NativeF64Bits::ONE,
            wheeled_uphill: NativeF64Bits::ONE,
            wheeled_downhill: NativeF64Bits::ONE,
        }
    }
}

impl TerrainSpeedConfig {

    pub fn from_general(
        tracked_uphill: NativeF64Bits,
        tracked_downhill: NativeF64Bits,
        wheeled_uphill: NativeF64Bits,
        wheeled_downhill: NativeF64Bits,
    ) -> Self {
        Self {
            tracked_uphill,
            tracked_downhill,
            wheeled_uphill,
            wheeled_downhill,
        }
    }
}

pub(crate) fn fresh_track_speed_fraction(
    speed_type: SpeedType,
    mover_world: (i32, i32),
    next_cell: (u16, u16),
    [mover_on_bridge, next_on_bridge]: [bool; 2],
    road_row: Option<NativeF64Bits>,
    terrain: &ResolvedTerrainGrid,
    config: &TerrainSpeedConfig,
    below_condition_yellow: bool,
) -> NativeF64Bits {
    let terrain_factor = road_row.map_or_else(
        || terrain_speed_factor(speed_type, next_cell, terrain),
        |row| cap_terrain_speed(row),
    );

    let centre = crate::sim::cell_kernel::cell_center(
        crate::sim::cell_kernel::CellCoordinate {
            x: i32::from(next_cell.0),
            y: i32::from(next_cell.1),
        },
        0,
    );
    let cells = NativeCellQuery::canonical(terrain);

    let current_height = track_grade_height(&cells, mover_world, mover_on_bridge);
    let next_height = track_grade_height(&cells, (centre.x, centre.y), next_on_bridge);
    let slope_factor = slope_factor_for(speed_type, current_height, next_height, config);
    combine_speed_stages(terrain_factor, slope_factor, below_condition_yellow)
}

fn combine_speed_stages(
    terrain_factor: NativeF64Bits,
    slope_factor: NativeF64Bits,
    below_condition_yellow: bool,
) -> NativeF64Bits {

    let mut combined = X::store_f64_masked_chop(X::mul(
        X::load_f64(terrain_factor),
        X::load_f64(slope_factor),
    ));

    if matches!(
        X::compare(X::load_f64(combined), X::load_i32(0)),
        MaskedX87Ordering::Equal | MaskedX87Ordering::Unordered
    ) {
        combined = ZERO_COMBINED_SUBSTITUTE;
    }

    if below_condition_yellow {
        X::store_f64_masked_chop(X::mul(
            X::load_f64(combined),
            X::load_f64(DAMAGED_MOVER_SPEED_FACTOR),
        ))
    } else {
        combined
    }
}

fn ground_height_at_world(world: (i32, i32), cells: &NativeCellQuery<'_>) -> i32 {
    ground_pose::query_ground_height(
        cells,
        crate::sim::components::DriveCoord {
            x: world.0,
            y: world.1,
            z: 0,
        },
    )
    .unwrap_or(0)
}

fn track_grade_height(cells: &NativeCellQuery<'_>, world: (i32, i32), on_bridge: bool) -> i32 {
    if on_bridge {
        let cell = cells.lookup_world(world.0, world.1);
        if cell != NativeCellIdentity::Dummy && cells.flags(cell) & BRIDGE_FLAG_STRUCTURAL != 0 {
            let level = i32::from(cells.ground_fields(cell).0 as i8);
            return ground_pose::deck_surface_z(cells, cell, level * GROUND_LEVEL_HEIGHT_LEPTONS);
        }
    }
    ground_height_at_world(world, cells)
}

fn terrain_speed_factor(
    speed_type: SpeedType,
    next_cell: (u16, u16),
    terrain: &ResolvedTerrainGrid,
) -> NativeF64Bits {
    let Some(cell) = terrain.cell(next_cell.0, next_cell.1) else {
        return NativeF64Bits::ONE;
    };
    let multiplier = cell.speed_costs.native_speed_multiplier_for(speed_type);
    if X::compare(X::load_f64(multiplier), X::load_f64(TERRAIN_SPEED_MAX))
        == MaskedX87Ordering::Greater
    {
        TERRAIN_SPEED_MAX
    } else {
        multiplier
    }
}

fn slope_factor_for(
    speed_type: SpeedType,
    cur_height: i32,
    next_height: i32,
    config: &TerrainSpeedConfig,
) -> NativeF64Bits {
    let tracked = speed_type == SpeedType::Track;
    if next_height > cur_height {

        if tracked {
            config.tracked_uphill
        } else {
            config.wheeled_uphill
        }
    } else if next_height < cur_height {

        if tracked {
            config.tracked_downhill
        } else {
            config.wheeled_downhill
        }
    } else {
        NativeF64Bits::ONE
    }
}

fn cap_terrain_speed(value: NativeF64Bits) -> NativeF64Bits {
    if X::compare(X::load_f64(value), X::load_f64(TERRAIN_SPEED_MAX)) == MaskedX87Ordering::Greater
    {
        TERRAIN_SPEED_MAX
    } else {
        value
    }
}
#[cfg(all(test, any(tests_sim_pathfinding, tests_sim_movement)))]
mod tests {
    use super::*;
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::rules::terrain_rules::SpeedCostProfile;
    use crate::util::fixed_math::{SIM_ONE, SimFixed};

    fn native(value: f64) -> NativeF64Bits {
        NativeF64Bits::from_bits(value.to_bits())
    }

    #[test]
    fn leaving_a_ramp_for_a_flat_cell_at_the_same_level_is_downhill() {
        use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_flat_cell};

        const LEVEL: u8 = 3;
        const RAMP: (u16, u16) = (4, 4);
        const FLAT: (u16, u16) = (5, 4);
        const SIZE: u16 = 8;

        let mut cells = Vec::with_capacity(usize::from(SIZE) * usize::from(SIZE));
        for ry in 0..SIZE {
            for rx in 0..SIZE {
                let mut cell = test_flat_cell(rx, ry);
                cell.level = LEVEL;

                cell.speed_costs = SpeedCostProfile {
                    track: Some(crate::util::native_x87::NativeF32Bits::from_bits(
                        0x3f00_0000,
                    )),
                    winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
                    ..Default::default()
                };
                if (rx, ry) == RAMP {
                    cell.slope_type = 1;
                    cell.has_ramp = true;
                }
                cells.push(cell);
            }
        }
        let terrain = ResolvedTerrainGrid::from_cells(SIZE, SIZE, cells);

        let config = TerrainSpeedConfig {
            tracked_downhill: native(1.2_f32 as f64),
            wheeled_downhill: native(1.2_f32 as f64),
            ..TerrainSpeedConfig::default()
        };

        assert_eq!(
            terrain.cell(RAMP.0, RAMP.1).map(|c| c.level),
            terrain.cell(FLAT.0, FLAT.1).map(|c| c.level),
            "the fixture is only meaningful while the two level bytes agree"
        );

        let on_ramp = (i32::from(RAMP.0) * 256 + 200, i32::from(RAMP.1) * 256 + 200);
        let leaving = fresh_track_speed_fraction(
            SpeedType::Track,
            on_ramp,
            FLAT,
            [false; 2],
            None,
            &terrain,
            &config,
            false,
        );

        let on_flat = (i32::from(FLAT.0) * 256 + 128, i32::from(FLAT.1) * 256 + 128);
        let flat_to_flat = fresh_track_speed_fraction(
            SpeedType::Track,
            on_flat,
            (FLAT.0 + 1, FLAT.1),
            [false; 2],
            None,
            &terrain,
            &config,
            false,
        );

        assert!(
            leaving.bits() > flat_to_flat.bits(),
            "leaving the ramp must earn the downhill coefficient the flat step \
             does not: ramp {leaving:?} vs flat {flat_to_flat:?}"
        );
        assert_eq!(
            flat_to_flat,
            native(0.5),
            "flat to flat is the land row alone"
        );
    }

    #[test]
    fn gsi_04_04_speed_profile_preserves_zero_multiplier() {
        let profile = SpeedCostProfile {
            foot: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
            ..Default::default()
        };
        assert_eq!(
            profile.speed_multiplier_for(SpeedType::Foot),
            SimFixed::from_num(0),
        );
    }

    #[test]
    fn speed_multiplier_clamps_at_one() {
        let fast = SpeedCostProfile {
            foot: Some(crate::util::native_x87::NativeF32Bits::from_bits(
                1.2_f32.to_bits(),
            )),
            winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
            ..Default::default()
        };
        assert_eq!(fast.speed_multiplier_for(SpeedType::Foot), SIM_ONE);

        let slow = SpeedCostProfile {
            foot: Some(crate::rules::terrain_rules::test_speed_percent(50)),
            winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
            ..Default::default()
        };
        let pass_through = SimFixed::from_num(0.5);
        assert_eq!(slow.speed_multiplier_for(SpeedType::Foot), pass_through);
        assert!(
            pass_through < SIM_ONE,
            "half speed must stay below the 1.0 cap"
        );
    }

    #[test]
    fn gsi_06_04_condition_yellow_test_is_inclusive() {
        const STOCK: f64 = 0.5;

        assert!(is_at_or_below_condition_yellow(50, 100, STOCK));

        assert!(is_at_or_below_condition_yellow(49, 100, STOCK));

        assert!(!is_at_or_below_condition_yellow(51, 100, STOCK));
        assert!(!is_at_or_below_condition_yellow(100, 100, STOCK));

        assert!(is_at_or_below_condition_yellow(0, 0, STOCK));
    }

    #[test]
    fn gsi_06_13_zero_land_row_substitution_runs_after_slope() {
        let zero = NativeF64Bits::POSITIVE_ZERO;
        let downhill = native(1.2);
        assert_eq!(
            combine_speed_stages(zero, downhill, false),
            NativeF64Bits::HALF,
        );
        assert_eq!(
            combine_speed_stages(zero, NativeF64Bits::ONE, false),
            NativeF64Bits::HALF
        );
        assert_eq!(
            combine_speed_stages(
                NativeF64Bits::ONE,
                NativeF64Bits::from_bits(0x7ff8_0000_0000_0001),
                false,
            ),
            NativeF64Bits::HALF,
        );
        let half = NativeF64Bits::HALF;
        assert_eq!(combine_speed_stages(half, downhill, false), native(0.6));
        assert!(combine_speed_stages(half, downhill, false).bits() > half.bits());
    }

    #[test]
    fn gsi_06_13_damaged_factor_is_last_and_uncapped() {
        assert_eq!(
            combine_speed_stages(NativeF64Bits::ONE, native(1.2), true).bits(),
            0x3fec_cccc_cccc_cccc,
        );

        assert_eq!(
            combine_speed_stages(NativeF64Bits::POSITIVE_ZERO, native(1.2), true),
            native(0.375),
        );

        assert!(
            combine_speed_stages(NativeF64Bits::ONE, native(1.2), false).bits()
                > NativeF64Bits::ONE.bits()
        );
    }

    #[test]
    fn general_slope_keys_use_the_native_reader_and_defaults() {
        let ini = crate::rules::ini_parser::IniFile::from_str(
            "[General]\nTrackedDownhill=1.2\nWheeledUphill=80%\nWheeledDownhill=1.3\n",
        );
        let rules = crate::rules::ruleset::RuleSet::from_ini(&ini).unwrap();
        let general = &rules.general;
        let config = TerrainSpeedConfig::from_general(
            general.tracked_uphill,
            general.tracked_downhill,
            general.wheeled_uphill,
            general.wheeled_downhill,
        );
        assert_eq!(config.tracked_uphill, NativeF64Bits::ONE);
        assert_eq!(config.tracked_downhill, native(1.2f32 as f64));
        assert_eq!(
            config.wheeled_uphill,
            NativeF64Bits::from_bits(0x3fe9_9999_9999_9999)
        );
        assert_eq!(config.wheeled_downhill, native(1.3f32 as f64));
        for st in [SpeedType::Track, SpeedType::Wheel] {
            assert_eq!(
                slope_factor_for(st, 2, 2, &config),
                NativeF64Bits::ONE,
                "flat {st:?}"
            );
        }
        assert_eq!(
            slope_factor_for(SpeedType::Track, 1, 0, &config),
            config.tracked_downhill
        );
        assert_eq!(
            slope_factor_for(SpeedType::Wheel, 0, 1, &config),
            config.wheeled_uphill
        );
    }

    #[test]
    fn slope_selects_tracked_vs_wheeled_pair() {

        let config = TerrainSpeedConfig {
            tracked_uphill: native(0.5),
            tracked_downhill: native(1.5),
            wheeled_uphill: native(0.7),
            wheeled_downhill: native(1.1),
        };
        assert_eq!(
            slope_factor_for(SpeedType::Track, 0, 1, &config),
            native(0.5)
        );
        assert_eq!(
            slope_factor_for(SpeedType::Track, 1, 0, &config),
            native(1.5)
        );

        assert_eq!(
            slope_factor_for(SpeedType::Wheel, 0, 1, &config),
            native(0.7)
        );
        assert_eq!(
            slope_factor_for(SpeedType::Foot, 1, 0, &config),
            native(1.1)
        );
    }
}
