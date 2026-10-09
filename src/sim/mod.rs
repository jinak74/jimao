pub(crate) mod abduction;
pub(crate) mod ai_base_building;
pub(crate) mod ai_base_defense;
pub(crate) mod ai_base_site;
pub mod ammo;
pub mod anim_class;
#[cfg(any(test, feature = "test-support"))]
pub mod arena_fixture;
pub(crate) mod ares_degrade;
pub(crate) mod ares_firestorm;
pub(crate) mod ares_garrison;
pub(crate) mod ares_make_stuff_up;
pub(crate) mod ares_rubble;
pub(crate) mod ares_tiberium;
pub(crate) mod ares_tiberium_storage;
pub(crate) mod ares_toggle_power;
pub(crate) mod ares_transports;
pub(crate) mod ares_tunnel;
pub(crate) mod ares_veterancy;
pub mod attach_effect;
pub(crate) mod base_plan;
pub(crate) mod base_plan_generation;
pub mod bomb;
pub mod bounty;
pub mod build_site;
pub mod building_art;
pub mod building_construction;
pub(crate) mod building_entry;
pub(crate) mod building_power;
pub(crate) mod building_upgrades;
pub(crate) mod c4_plant;
pub mod campaign_carry_over;
pub mod capture_manager;
#[cfg(feature = "debug-tools")]
pub mod cheats;
pub mod cloak_disguise;
pub mod command;
pub mod command_queue;
pub mod components;
pub(crate) mod confirmed_orders;
pub mod control_authority;
pub(crate) mod conversion_health;
pub mod crates;
pub mod credit_income;
pub(crate) mod crew_survival;
#[cfg(feature = "debug-tools")]
pub mod debug_event_log;
pub mod dirty_cells;
pub mod economy;
pub mod entity_store;
pub(crate) mod estimated_health;
pub(crate) mod factory_owners;
pub(crate) mod flashing;
pub mod frame_profile;
mod front_vec;
pub mod game_entity;
pub(crate) mod house_threat;
pub(crate) mod hunter_seeker;
pub mod intern;
pub(crate) mod kamikaze;
pub(crate) mod lifecycle_request;
pub mod light_sources;
pub(crate) mod limpet;
pub(crate) mod locomotor_lift;
pub mod multiplayer_checksum;
pub mod native_identity;
pub(crate) mod object_fall;
pub(crate) mod powered_by;
pub(crate) mod powered_unit;
pub(crate) mod radar_jammer;
pub(crate) mod reverse_engineering;
#[cfg(feature = "telemetry")]
pub mod telemetry;
pub(crate) mod vehicle_theft;

#[cfg_attr(
    all(target_arch = "wasm32", not(feature = "wasm-threads")),
    path = "parallel_web.rs"
)]
pub mod parallel;
#[cfg(all(test, tests_sim_p_s, feature = "wasm", not(target_arch = "wasm32")))]
#[path = "parallel_web.rs"]
mod parallel_web_tests;
pub mod rng;
pub mod scenario_bootstrap;
pub(crate) mod scenario_content;
pub mod scenario_post_map;
pub mod scenario_session;
pub mod score;
pub(crate) mod secret_lab;
pub mod sensor_lifecycle;
pub mod spy_infiltration;
pub(crate) mod stage;
pub use stage::StageClass;
pub(crate) mod state_hasher;
pub mod temporal;
pub(crate) mod tesla_charging;
pub mod timer;
pub(crate) mod touch_log;
pub use touch_log::{Touched, live_read_check_enabled};
pub mod type_handle_table;

pub mod bounce;
pub mod combat;
pub mod miner;
pub mod production;
pub mod voxel_anim;
pub mod world;

pub mod mission;
pub(crate) mod ra2_all02_diagnostic;
pub mod radio;

pub mod movement;
pub mod pathfinding;
pub mod projectile;
pub mod psychic_detection;
pub mod wave;

pub mod docking;

pub mod aircraft;

pub mod house_eva;
pub mod power_system;
pub mod superweapon;
pub mod vision;
#[cfg(feature = "phobos")]
pub mod warhead_anim;

pub mod animation;
pub mod bridge_specs;
pub mod bridge_state;

pub mod deploy;
pub(crate) mod door;
pub mod gate_runtime;
pub mod infantry;
pub(crate) mod mcv_deploy;
pub(crate) mod unit_simple_deploy;
pub(crate) mod visceroid;

pub mod cell_kernel;
pub(crate) mod cell_map;
pub mod cell_rect;
pub mod find_nearby_cell;
pub mod occupancy;

pub mod map;

pub mod cell_neighbors;
pub mod overlay_grid;
pub(crate) mod overlay_mark_host;

pub mod smudge_grid;

pub mod radiation;

#[cfg(feature = "phobos")]
pub mod digital_display;
#[cfg(feature = "phobos")]
pub mod shield;

pub mod parity_digest;
pub mod passenger;
pub(crate) mod slave_deposit;
pub mod slave_manager;
pub mod spawn_manager;
pub mod transport_unload;

pub mod ion_blast_ripple;
pub mod ore_growth;
pub(crate) mod ore_twinkle;
pub mod radar;
pub mod rocking;
pub(crate) mod terrain_fire;
pub mod terrain_object;
pub mod terrain_spawn;
pub mod tiberium;
mod tiberium_germinate;

pub mod game_options;
pub mod house_diplomacy;
pub mod house_state;
pub(crate) mod house_strategy;
pub mod house_tracking;
pub mod houses;

pub mod team_script_vm;
pub mod trigger_runtime;


pub(crate) mod ai_build_need;
pub mod ai_buildable;
pub(crate) mod ai_team_creation;
pub(crate) mod ai_unit_choice;
pub(crate) mod naval_base_placement;
pub mod replay;
#[cfg(all(test, tests_sim_p_s))]
mod replay_determinism_tests;
pub mod runtime;
pub mod selection;
pub mod skirmish_cheats;

pub mod snapshot;
#[cfg(all(test, tests_sim_p_s))]
mod stable_identity_tests;

pub mod particles;

#[cfg(all(
    test,
    any(
        tests_sim_c_g,
        tests_sim_h_o,
        tests_sim_world_techno,
        tests_sim_world_t_z
    )
))]
#[path = "deploy_tests.rs"]
mod deploy_tests;

#[cfg(all(test, tests_sim_a_b))]
mod ares_bugfixes_tests;

#[cfg(all(test, tests_sim_a_b))]
mod ares_bugfixes_buffer_tests;

#[cfg(all(test, tests_sim_a_b))]
mod ares_anim_type_tests;

pub(crate) mod airstrike;
