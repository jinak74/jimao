mod core;

mod search_table;

pub mod path_smooth;

pub mod drive_distance;
pub mod passability;
pub mod terrain_speed;

pub(crate) mod zone_build;
pub mod zone_hierarchy;
pub(crate) mod zone_incremental;
pub mod zone_map;
pub mod zone_search;

pub use self::core::*;

#[cfg(test)]
#[path = "zone_map_tests.rs"]
mod zone_map_tests;
#[cfg(all(test, any(tests_sim_pathfinding, tests_sim_movement)))]
mod zone_threat_retail_tests;
