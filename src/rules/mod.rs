pub mod aircraft_trailer;
pub mod airstrike;
pub(crate) mod threat_coefficients;
#[cfg(feature = "phobos")]
pub mod airstrike_targets;
pub mod attach_effect;
pub mod building_select_bracket;
pub mod digital_display;
pub mod insignia_type;
pub mod kratos_crawling_flh;
pub mod kratos_freeze;
pub mod kratos_switch;
pub mod npatch_switch;
#[cfg(feature = "phobos")]
pub mod invulnerability_rules;
pub mod phobos_parallel_ai_queues;
pub mod phobos_switch;
#[cfg(all(test, tests_rules_o_z, feature = "phobos"))]
#[path = "phobos_infantry_deploy_tests.rs"]
mod phobos_infantry_deploy_tests;
#[cfg(all(test, tests_rules_o_z, feature = "phobos"))]
#[path = "phobos_prone_speed_tests.rs"]
mod phobos_prone_speed_tests;
#[cfg(feature = "phobos")]
pub mod phobos_airburst;
#[cfg(feature = "phobos")]
pub mod phobos_fly_wobble;
#[cfg(feature = "phobos")]
pub mod phobos_pause_menu;
#[cfg(feature = "phobos")]
pub mod phobos_placement_preview;
#[cfg(feature = "phobos")]
pub mod phobos_crit;
#[cfg(feature = "phobos")]
pub mod phobos_power_plant_enhancer;
#[cfg(feature = "phobos")]
pub mod phobos_selection_flash;
#[cfg(feature = "phobos")]
pub mod phobos_sw_sidebar;
#[cfg(feature = "phobos")]
pub mod phobos_warhead_anim;
pub mod phobos_radiation;
pub mod phobos_shields;

pub const PHOBOS_ENABLED: bool = cfg!(feature = "phobos");

pub const JIMX_ENABLED: bool = cfg!(feature = "jimx");
pub mod ares_switch;
pub(crate) mod ares_prerequisites;
pub(crate) mod ares_armor;
pub(crate) mod ares_emp;
pub(crate) mod ares_abilities;
pub(crate) mod ares_country_paradrop;
pub(crate) mod ares_country_presentation;
pub(crate) mod ares_side_extension;
pub(crate) mod ares_warhead;
pub mod ares_weapon;
pub(crate) mod ares_spotlight;
pub(crate) mod ares_driver;
pub(crate) mod ares_crew;
pub(crate) mod ares_bounty;
pub(crate) mod ares_infiltration;
pub(crate) mod ares_building_type;
pub(crate) mod ares_bullet_type;
pub(crate) mod ares_firestorm;
pub(crate) mod ares_prism_forwarding;
pub mod ares_cloak_power;
pub mod ares_mouse_cursor;
pub mod ares_ui_settings;
pub(crate) mod ares_veterancy;
pub(crate) mod ares_production;
pub(crate) mod ares_techno_type;
pub(crate) mod ares_tiberium;
pub mod armor;
pub mod alpha_image_assets;
pub mod country_loading;
#[cfg(all(test, tests_rules_a_n))]
mod ares_manual_control_tests;
#[cfg(all(test, tests_rules_a_n))]
mod ares_switch_tests;
#[cfg(all(test, tests_rules_a_n))]
mod ares_type_selection_tests;
pub mod compatibility;
pub mod animation_sequence;
pub mod art_data;
pub mod art_problems;
pub mod bridge_warheads;
pub mod building_extra_power;
pub mod building_light;
pub mod building_rubble;
pub mod building_upgrade;
pub mod buildup_asset_catalog;
pub mod campaign_loading;
#[cfg(all(test, tests_rules_a_n))]
mod campaign_start_tests;
pub mod campaigns;
pub mod color_add;
pub mod color_scheme;
pub mod combat_damage;
pub mod crate_rules;
#[cfg(all(test, tests_rules_a_n))]
mod country_parent_tests;
#[cfg(all(test, tests_rules_a_n))]
mod country_veterancy_tests;
pub mod effect_asset_catalog;
pub mod end_game;
pub mod error;
pub mod flh;
pub mod foundation;
pub mod gattling_type;
pub mod gunner_turrets;
pub mod house_colors;
pub mod ice_rules;
pub mod infantry_sequence;
pub mod ini_parser;
pub(crate) mod weapon_offsets;

pub use ini_parser::ini_value;
pub mod audio_sources;
pub mod jumpjet_params;
#[cfg(all(test, tests_rules_a_n))]
mod kratos_crawling_flh_tests;
#[cfg(all(test, tests_rules_a_n))]
mod kratos_switch_tests;
#[cfg(all(test, tests_rules_a_n))]
mod npatch_switch_tests;
pub mod locomotor_type;
pub mod mind_control_rules;
pub mod missile_spawn;
pub mod mission_data;
pub mod movies;
pub mod native_ini_hash;
pub mod native_processing;
pub mod object_type;
pub mod object_image;
pub mod overlay_types;
pub mod particle_system_type;
pub mod particle_type;
pub mod personal_rules;
pub mod personality;
pub mod powerups;
pub mod prerequisite;
pub mod process_owner;
pub mod projectile_type;
pub mod radar_event_config;
#[cfg(all(test, tests_rules_o_z))]
mod radial_indicator_tests;
pub mod recoil;
pub mod secret_lab;
pub mod retail_sources;
pub mod rule_policy;
pub(crate) mod rules_type_references;
pub mod ruleset;
pub mod shp_vehicle_sequence;
pub mod skirmish_colors;
pub mod smudge_type;
pub mod sound_ini;
pub mod team_colors;
pub mod theme_ini;
pub(crate) mod superweapon_influence;
pub mod superweapon_targeting;
pub mod superweapon_type;
pub mod hunter_seeker;
pub mod team_ai_ini;
pub mod terrain_asset_catalog;
pub mod terrain_object_type;
pub mod terrain_rules;
pub(crate) mod theater;
pub mod tiberium_type;
pub mod voxel_anim_type;
pub mod voxel_asset_catalog;
mod voxel_model_plan;
pub mod voxel_frame_catalog;
pub mod warhead_type;
#[cfg(all(test, tests_rules_o_z))]
mod warhead_verses_tests;
pub mod weapon_type;

#[cfg(any(test, feature = "test-support"))]
pub mod area_guard_tests;
#[cfg(any(test, feature = "test-support"))]
pub mod deploy_voice_tests;
#[cfg(all(test, tests_rules_a_n))]
mod disk_laser_tests;
#[cfg(all(test, tests_rules_a_n))]
mod ini_token_readers_tests;
#[cfg(all(test, any(tests_rules_a_n, tests_rules_o_z)))]
mod mirage_disguise_tests;
#[cfg(any(test, feature = "test-support"))]
pub mod move_sound_tests;
#[cfg(all(test, tests_rules_o_z))]
mod path_delay_rules_tests;
#[cfg(all(test, tests_rules_a_n))]
mod allow_shrouded_subterannean_moves_tests;
#[cfg(all(test, tests_rules_o_z))]
mod read_double_percent_tests;
#[cfg(any(test, feature = "test-support"))]
pub mod retail_ini_fixture;
