pub mod build;
mod description;
pub mod embellish;
pub mod emit;
pub mod extras;
pub mod fairness;
pub mod grid;
pub mod options;
pub mod phases;
pub mod pipeline;
pub mod preview;
pub mod randomize;
pub mod rng;
pub mod saved_seeds;
pub mod scratch;
pub mod settings;
#[cfg(all(test, tests_map))]
pub mod sqrt_table;
pub mod tech_catalog;
pub mod theater_blocks;
pub mod tiles;
pub mod x87;

pub use build::GeneratedMapRun;
pub use description::SeedDescription;
pub use grid::{GridCell, RmgGrid};
pub use options::RmgOptions;
pub use rng::RmgRng;
pub use scratch::RmgScratch;
pub use settings::RmgSettings;
pub use tiles::TileIds;
pub use x87::{Gaussian, TruncF64};

#[cfg(any(test, feature = "test-support"))]
pub use crate::map::construction_trace::{RmgConstructionEvent, RmgConstructionOutcome};
pub use crate::map::construction_trace::{RmgConstructionPhase, RmgConstructionTrace};
use crate::map::map_file::MapFile;
use crate::map::playfield::SizeDiamond;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Water,
    WaterFinalize,
    Regions,
    IslandPasses,
    GreenSpread,
    RecalcAfterTerrain,
    Starts,
    TechBuildings,
    Tiberium,
    RegionReset,

    UrbanAreas,
    RecalcAfterTiberium,
    Hills,
    LatPatches,

    RecalcAfterPatches,
    Trees,

    Rocks,
    RecalcFinal,
    Emit,
}

#[cfg(any(test, feature = "test-support"))]
pub const STAGE_ORDER: &[Stage] = &[
    Stage::Water,
    Stage::WaterFinalize,
    Stage::Regions,
    Stage::IslandPasses,
    Stage::GreenSpread,
    Stage::RecalcAfterTerrain,
    Stage::Starts,
    Stage::TechBuildings,
    Stage::Tiberium,
    Stage::RegionReset,
    Stage::UrbanAreas,
    Stage::RecalcAfterTiberium,
    Stage::Hills,
    Stage::LatPatches,
    Stage::RecalcAfterPatches,
    Stage::Trees,
    Stage::Rocks,
    Stage::RecalcFinal,
    Stage::Emit,
];

const DIM_MIN: [i32; 7] = [70, 70, 70, 80, 90, 100, 100];
const DIM_MAX: [i32; 7] = [80, 80, 80, 90, 100, 110, 120];

pub const NATIVE_MAX_PLAYERS: i32 = 8;

pub const MAX_PLAYERS: i32 = crate::skirmish_launch::SKIRMISH_MAX_SLOT_COUNT as i32;

pub const NATIVE_MAX_SIZE_OPTION: i32 = 3;

pub const EXTENDED_SIZES: [i32; 4] = [160, 250, 350, 500];

pub const MAX_SIZE_OPTION: i32 = NATIVE_MAX_SIZE_OPTION + EXTENDED_SIZES.len() as i32;

fn dimension_endpoints(players: i32) -> (i32, i32) {
    if players <= NATIVE_MAX_PLAYERS {
        let index = (players - 2) as usize;
        return (DIM_MIN[index], DIM_MAX[index]);
    }
    let grow = |side: i32| {
        let area = side as u32 * side as u32 * players as u32 / NATIVE_MAX_PLAYERS as u32;
        area.isqrt() as i32
    };
    (
        grow(DIM_MIN[DIM_MIN.len() - 1]),
        grow(DIM_MAX[DIM_MAX.len() - 1]),
    )
}

const THIRD_F32_BITS: u32 = 0x3EAA_AAAB;

const DIMENSION_SCALE_CAP: f64 = 1.2;

const LOCAL_LEFT: u8 = 2;
const LOCAL_TOP: u8 = 5;

fn padded_size<T: From<u8> + std::ops::Add<Output = T>>(width: T, height: T) -> (T, T) {
    (width + T::from(4), height + T::from(12))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapGeometry {
    gen_w: i32,
    gen_h: i32,
}

impl MapGeometry {
    pub fn from_options(options: &RmgOptions) -> Self {
        let (gen_w, gen_h) = generated_dimensions(options);
        Self { gen_w, gen_h }
    }

    pub fn map_size(self) -> (i32, i32) {
        padded_size(self.gen_w, self.gen_h)
    }

    pub const fn local_size(self) -> [i32; 4] {
        [LOCAL_LEFT as i32, LOCAL_TOP as i32, self.gen_w, self.gen_h]
    }

    fn stride(self) -> usize {
        let (width, height) = self.map_size();
        (width + height + 1) as usize
    }

    fn size_diamond(self) -> SizeDiamond {
        let (width, height) = self.map_size();
        SizeDiamond::from_size(width, height)
    }
}

pub fn generated_dimensions(options: &RmgOptions) -> (i32, i32) {
    let (dim_min, dim_max) = dimension_endpoints(options.num_players.clamp(2, MAX_PLAYERS));

    let third = x87::TruncF64::from_f64(f64::from(f32::from_bits(THIRD_F32_BITS)));
    let scale =
        |option: i32| x87::narrow_to_f32(x87::TruncF64::from_f64(f64::from(option)).mul(third));
    let mut scale_w = scale(options.width);
    let mut scale_h = scale(options.height);

    if !matches!(options.map_type, 3 | 4) {
        let cap = x87::TruncF64::from_f64(DIMENSION_SCALE_CAP);
        if !scale_w.lt(cap) {

            scale_w = x87::narrow_to_f32(cap);
        }
        if !scale_h.lt(cap) {
            scale_h = cap;
        }
    }

    let one = x87::TruncF64::from_f64(f64::from(1.0f32));
    let lerp = |min: i32, max: i32, s: x87::TruncF64| {
        let low = x87::TruncF64::from_f64(f64::from(min)).mul(one.sub(s));
        let high = x87::TruncF64::from_f64(f64::from(max)).mul(s);
        crate::util::native_x87::X87Chop53::ftol_f64_low_masked(low.add(high).to_f64())
    };

    let axis = |option: i32, scale: x87::TruncF64| match usize::try_from(
        option - NATIVE_MAX_SIZE_OPTION - 1,
    ) {
        Ok(level) => EXTENDED_SIZES[level.min(EXTENDED_SIZES.len() - 1)].max(dim_max),
        Err(_) => lerp(dim_min, dim_max, scale),
    };
    (axis(options.width, scale_w), axis(options.height, scale_h))
}

pub fn is_seed_selection(map_name: &str) -> bool {
    map_name.to_ascii_lowercase().ends_with(".sed")
}

#[derive(Debug)]
pub struct GeneratedMap {
    pub map_file: MapFile,

    pub construction_trace: RmgConstructionTrace,

    pub start_waypoints: Vec<(u8, u16, u16)>,

    #[cfg(any(test, feature = "test-support"))]
    pub stages_run: Vec<Stage>,

    pub unfilled_start_slots: usize,

    pub fairness: Option<fairness::FairnessReport>,
}

#[cfg(any(test, feature = "test-support"))]
pub fn executed_stages(options: &RmgOptions, ares: bool) -> Vec<Stage> {
    STAGE_ORDER
        .iter()
        .copied()
        .filter(|stage| {
            if *stage == Stage::IslandPasses && !matches!(options.map_type, 3 | 4) {
                return false;
            }
            if *stage == Stage::Rocks && options.theater != 0 {
                return false;
            }
            if *stage == Stage::UrbanAreas && !options.urban_pass_runs(ares) {
                return false;
            }
            true
        })
        .collect()
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    fn position(stage: Stage) -> usize {
        STAGE_ORDER
            .iter()
            .position(|candidate| *candidate == stage)
            .expect("stage missing from the pipeline order")
    }

    #[test]
    fn seed_selections_are_recognised_regardless_of_case() {
        assert!(is_seed_selection("RandMap.Sed"));
        assert!(is_seed_selection("randmap.sed"));
        assert!(is_seed_selection("RANDMAP.SED"));
        assert!(!is_seed_selection("bigmap.map"));
        assert!(!is_seed_selection("dustbowl.mmx"));
        assert!(!is_seed_selection("sed"), "the extension must be a suffix");
        assert!(!is_seed_selection(""));
    }

    #[test]
    fn lat_driver_tail_is_patches_then_fixup_then_trees_then_rocks() {

        assert!(position(Stage::LatPatches) < position(Stage::RecalcAfterPatches));
        assert!(position(Stage::RecalcAfterPatches) < position(Stage::Trees));
        assert!(position(Stage::Trees) < position(Stage::Rocks));
        assert!(position(Stage::Rocks) < position(Stage::RecalcFinal));
        assert!(position(Stage::RecalcFinal) < position(Stage::Emit));
    }

    #[test]
    fn rocks_run_only_in_the_temperate_theater() {

        let temperate = executed_stages(&RmgOptions::default(), false);
        assert!(temperate.contains(&Stage::Rocks));
        assert!(temperate.contains(&Stage::Trees));
        for theater in [1, 2, 3, 4] {
            let stages = executed_stages(
                &RmgOptions {
                    theater,
                    ..Default::default()
                },
                false,
            );
            assert!(
                !stages.contains(&Stage::Rocks),
                "theater {theater} must not paint rocks"
            );
            assert!(
                stages.contains(&Stage::Trees),
                "theater {theater} still scatters trees"
            );
        }
    }

    #[test]
    fn island_passes_are_skipped_for_ordinary_map_types() {
        for map_type in [0, 1, 2] {
            let stages = executed_stages(
                &RmgOptions {
                    map_type,
                    ..Default::default()
                },
                false,
            );
            assert!(
                !stages.contains(&Stage::IslandPasses),
                "map type {map_type} must not run the island passes"
            );
        }
        for map_type in [3, 4] {
            let stages = executed_stages(
                &RmgOptions {
                    map_type,
                    ..Default::default()
                },
                false,
            );
            assert!(
                stages.contains(&Stage::IslandPasses),
                "map type {map_type} must run the island passes"
            );
        }
    }

    #[test]
    fn executed_stages_preserve_the_pipeline_order() {
        for map_type in 0..=4 {
            for theater in 0..=4 {
                let stages = executed_stages(
                    &RmgOptions {
                        map_type,
                        theater,
                        ..Default::default()
                    },
                    false,
                );
                assert!(!stages.is_empty());
                let positions: Vec<usize> = stages.iter().map(|s| position(*s)).collect();
                assert!(
                    positions.windows(2).all(|w| w[0] < w[1]),
                    "map type {map_type}, theater {theater} kept pipeline order"
                );
            }
        }
    }

    #[test]
    fn dimensions_lerp_between_the_player_count_endpoints() {
        let dims = |players: i32, size: i32| {
            generated_dimensions(&RmgOptions {
                num_players: players,
                width: size,
                height: size,
                ..Default::default()
            })
        };
        assert_eq!(dims(2, 0), (70, 70));
        assert_eq!(dims(2, 1), (73, 73));
        assert_eq!(dims(2, 2), (76, 76));
        assert_eq!(dims(2, 3), (80, 80));
        assert_eq!(dims(8, 0), (100, 100));
        assert_eq!(dims(8, 1), (106, 106));
        assert_eq!(dims(8, 2), (113, 113));
        assert_eq!(dims(8, 3), (120, 120));
        assert_eq!(dims(5, 0), (80, 80), "endpoint table shifts at 5 players");
    }

    #[test]
    fn dimensions_above_eight_players_keep_the_eight_player_area_each() {
        let dims = |players: i32, size: i32| {
            generated_dimensions(&RmgOptions {
                num_players: players,
                width: size,
                height: size,
                ..Default::default()
            })
        };
        assert_eq!(dims(9, 0), (106, 106));
        assert_eq!(dims(30, 0), (193, 193));
        assert_eq!(dims(30, 3), (232, 232));
        assert_eq!(
            dims(123, 3),
            (464, 464),
            "clamped to one hundred twenty players"
        );
    }

    #[test]
    fn size_options_past_very_large_pick_absolute_sizes_up_to_500() {
        let dims = |players: i32, size: i32| {
            generated_dimensions(&RmgOptions {
                num_players: players,
                width: size,
                height: size,
                ..Default::default()
            })
        };
        assert_eq!(dims(2, 4), (160, 160));
        assert_eq!(
            dims(30, 4),
            (232, 232),
            "never below the players' Very Large"
        );
        assert_eq!(dims(8, 7), (500, 500));
        let geometry = MapGeometry::from_options(&RmgOptions {
            width: 7,
            height: 7,
            ..Default::default()
        });
        let (width, height) = geometry.map_size();
        assert!(width + height <= 1024);
    }

    #[test]
    fn geometry_derives_from_the_padded_size() {
        let options = RmgOptions {
            num_players: 4,
            width: 0,
            height: 0,
            ..Default::default()
        };
        let geometry = MapGeometry::from_options(&options);
        assert_eq!(geometry.local_size(), [2, 5, 70, 70]);
        assert_eq!(geometry.map_size(), (74, 82));
        assert_eq!(geometry.size_diamond().bounds(), (74, 74 + 2 * 82));
        assert_eq!(geometry.stride(), 74 + 82 + 1);
    }
}
