use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::phobos_switch::phobos_read;
use crate::util::fixed_math::SimFixed;
use crate::util::native_random::unit_draw_threshold;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};

use super::{
    AiIonCannonValues, AnimRef, DetailRules, DifficultyRules, GeneralBuildingTypes, ParadropList,
    PrismSupportRules, SpotlightRules, native_minutes_to_frames,
};

#[derive(Debug, Clone)]
pub struct GeneralRules {

    pub npatch_enabled: Option<bool>,

    pub max_waypoint_path_length: i32,

    pub talk_bubble_time: i32,

    pub flash_frame_time: i32,

    pub weed_capacity: i32,

    pub radar_combat_flash_time: i32,

    pub crater_level: i32,

    pub detail: DetailRules,

    pub pose_dir: i32,

    pub deploy_dir: i32,

    pub scroll_multiplier: f64,

    pub savour_delay_minutes: f64,

    pub gravity: i32,

    pub(super) wind_direction: i32,

    pub veteran_sight: f64,

    pub veteran_combat: f64,

    pub veteran_speed: f64,

    #[cfg(feature = "phobos")]
    pub prone_speed_crawls: f64,

    #[cfg(feature = "phobos")]
    pub prone_speed_no_crawls: f64,

    pub veteran_rof: f64,

    pub difficulty_rows: [DifficultyRules; 3],

    pub game_speed_bias: f64,

    pub veteran_armor: f64,

    pub curley_shuffle: bool,

    pub enable_ai_build_limitation: bool,

    pub disable_parallel_ai_queues: bool,

    pub repair_rate_minutes: f64,

    pub self_heal_infantry_frames: i32,

    pub self_heal_infantry_amount: i32,

    pub self_heal_unit_frames: i32,

    pub self_heal_unit_amount: i32,

    pub veteran_ratio: f64,

    pub veteran_cap: f64,

    pub computer_base_defense_response: i32,

    pub maximum_building_placement_failures: i32,

    pub placement_delay: f64,

    pub attack_delay: f64,

    pub campaign_money_delta_easy: i32,
    pub campaign_money_delta_hard: i32,

    pub ai_alternate_production_credit_cutoff: i32,

    pub ai_restrict_replace_time: i32,

    pub team_delays: Vec<i32>,

    pub total_ai_team_cap: Vec<i32>,

    pub minimum_ai_defensive_teams: Vec<i32>,

    pub maximum_ai_defensive_teams: Vec<i32>,

    pub use_min_defense_rule: bool,

    pub fill_earliest_team_probability: Vec<i32>,

    pub dissolve_unfilled_team_delay: i32,

    pub ai_safe_distance: i32,

    pub patrol_scan_minutes: NativeF64Bits,

    pub ai_trigger_success_weight_delta: NativeF64Bits,

    pub ai_trigger_failure_weight_delta: NativeF64Bits,

    pub ai_trigger_track_record_coefficient: NativeF64Bits,

    pub harvesters_per_refinery: Vec<i32>,

    pub ai_minor_super_ready_percent: NativeF32Bits,

    pub base_defense_delay_minutes: f64,

    pub suspend_priority: i32,

    pub suspend_delay_minutes: f64,

    pub leptons_per_sight_increase: i32,

    pub gap_radius: i32,

    pub reveal_by_height: bool,

    pub ally_reveal: bool,

    pub allies_allowed: bool,

    pub ally_change_allowed: bool,

    pub comp_easy_bonus: bool,

    pub paranoid: bool,

    pub cliff_back_impassability: u8,

    pub tunnel_speed: SimFixed,

    pub missile_rot_var: f64,

    pub safety_altitude: i32,

    pub line_trail_color_override: [u8; 3],

    pub chrono_beam_color: [u8; 3],

    pub flight_level: i32,

    pub attacking_aircraft_sight_range: i32,

    pub display_cruise_height: i32,

    pub jumpjet_smooth_facing: bool,

    pub jumpjet_land_nearby: i32,

    pub ai_nearest_enemy: bool,

    pub hover_height: i32,

    pub hover_bob: NativeF64Bits,

    pub hover_boost: NativeF64Bits,

    pub hover_acceleration: NativeF64Bits,

    pub hover_brake: NativeF64Bits,

    pub hover_dampen: NativeF64Bits,

    pub parachute_max_fall_rate: i32,

    pub no_parachute_max_fall_rate: i32,

    pub paradrop_radius: i32,

    pub parachute_shp: Option<String>,

    pub vehicle_parachute: Option<String>,

    pub amer_paradrop: ParadropList,

    pub ally_paradrop: ParadropList,

    pub sov_paradrop: ParadropList,

    pub yuri_paradrop: ParadropList,

    pub anim_to_infantry: Vec<String>,

    pub base_unit_types: Vec<String>,

    pub multiplayer_ai_cm: Vec<i32>,

    pub(super) ai_hate_delays: Vec<i32>,

    pub pad_aircraft_types: Vec<String>,

    pub separate_aircraft: bool,

    pub prism_type: Option<String>,

    pub drop_zone_anim: Option<String>,

    pub drop_zone_radius: i32,

    pub prerequisite_proc_alternate: Option<String>,

    pub prism_support: PrismSupportRules,

    pub building_types: GeneralBuildingTypes,

    pub growth_rate_minutes: f32,

    pub warp_in: AnimRef,

    pub warp_out: AnimRef,

    pub warp_away: AnimRef,

    pub chrono_sparkle1: AnimRef,

    pub wake: AnimRef,

    pub move_flash: AnimRef,

    pub behind: Option<String>,

    pub infantry_death_anims: [Option<String>; 11],

    pub attack_cursor_on_disguise: bool,

    pub(super) allow_shrouded_subterannean_moves: bool,

    pub default_mirage_disguises: Vec<String>,

    pub(crate) infantry_disguises: [Option<String>; 3],

    pub(super) secret_lab_choices: [Vec<String>; 3],

    pub infantry_blink_disguise_time: i32,

    pub tree_targeting: bool,

    pub tree_strength: i32,

    pub condition_yellow: f64,

    pub condition_red: f64,

    pub cloaking_stages: i32,

    pub cloak_delay_frames: i32,

    pub cloak_sound: Option<String>,

    pub(crate) ares_decloak_sound: Option<Option<String>>,

    pub leave_bio_reactor_sound: Option<String>,

    pub enter_bio_reactor_sound: Option<String>,

    pub enter_grinder_sound: Option<String>,

    pub upgrade_veteran_sound: Option<String>,

    pub upgrade_elite_sound: Option<String>,

    pub slaves_free_sound: Option<String>,

    pub crate_money_sound: Option<String>,
    pub crate_reveal_sound: Option<String>,
    pub crate_fire_sound: Option<String>,
    pub crate_armour_sound: Option<String>,
    pub crate_speed_sound: Option<String>,
    pub crate_unit_sound: Option<String>,
    pub crate_promote_sound: Option<String>,

    pub elite_flash_timer: i32,

    pub idle_action_frequency: f64,

    pub force_shield_color: i32,

    pub laser_target_color: i32,

    #[cfg(feature = "phobos")]
    pub airstrike_line_color: [u8; 3],

    #[cfg(feature = "phobos")]
    pub airstrike_line_z_adjust: i32,

    pub iron_curtain_color: i32,

    pub berserk_color: i32,

    pub airstrike_abort_sound: Option<String>,
    pub airstrike_attack_voice: Option<String>,

    pub(super) gate_sounds: [Option<String>; 2],

    pub condition_red_sparking_probability: f64,

    pub condition_yellow_sparking_probability: f64,

    pub condition_red_spark_threshold: u32,

    pub condition_yellow_spark_threshold: u32,

    pub dumb_my_effectiveness_coefficient: f64,

    pub dumb_target_effectiveness_coefficient: f64,

    pub dumb_target_special_threat_coefficient: f64,

    pub dumb_target_strength_coefficient: f64,

    pub dumb_target_distance_coefficient: f64,

    pub(super) threat_coefficient_defaults: crate::rules::threat_coefficients::ThreatCoefficients,

    pub enemy_house_threat_bonus: f64,

    pub threat_per_occupant: i32,

    pub normal_targeting_delay: i32,

    pub dead_bodies: Vec<String>,

    pub guard_area_targeting_delay: i32,

    pub building_garrisoned_sound: Option<String>,

    pub building_abandoned_sound: Option<String>,

    pub sell_sound: Option<String>,

    pub base_under_attack_sound: Option<String>,

    pub building_die_sound: Option<String>,

    pub(super) building_damage_sound: Option<String>,

    pub(super) create_unit_sound: Option<String>,
    pub(super) create_infantry_sound: Option<String>,
    pub(super) create_aircraft_sound: Option<String>,

    pub(super) disk_laser_charge_up: Option<String>,

    pub lightning_sounds: Vec<String>,

    pub ice: crate::rules::ice_rules::IceRules,

    pub credit_ticks: Vec<String>,

    pub storm_sound: Option<String>,

    pub lightning_print_text: bool,

    pub dig_sound: Option<String>,

    pub dig_anim: Option<String>,

    pub webbed_infantry: Option<String>,

    pub nuke_take_off: String,

    pub ai_super_defense_probability: Vec<i32>,

    pub ai_super_defense_distance: i32,

    pub ai_super_defense_frames: i32,

    pub ai_ion_cannon_values: AiIonCannonValues,

    pub psychic_dominator_activate_sound: Option<String>,

    pub genetic_mutator_activate_sound: Option<String>,

    pub psychic_reveal_activate_sound: Option<String>,

    pub spy_plane_camera: Option<String>,

    pub spy_plane_camera_frames: i32,

    pub chute_sound: Option<String>,

    pub gui_main_button_sound: Option<String>,

    pub gui_move_in_sound: Option<String>,

    pub gui_move_out_sound: Option<String>,

    pub shell_button_slide_sound: Option<String>,

    pub generic_click_sound: Option<String>,

    pub guard_sound: Option<String>,

    pub stop_sound: Option<String>,

    pub radar_on: Option<String>,
    pub radar_off: Option<String>,

    pub movie_on: Option<String>,
    pub movie_off: Option<String>,

    pub spy_sat_activation_sound: Option<String>,
    pub spy_sat_deactivation_sound: Option<String>,

    pub(super) voice_ifv_repair: Option<String>,

    pub start_planning_mode_sound: Option<String>,

    pub end_planning_mode_sound: Option<String>,

    pub add_planning_mode_command_sound: Option<String>,

    pub place_beacon_sound: Option<String>,

    pub scatter_sound: Option<String>,

    pub scold_sound: Option<String>,

    pub generic_beep_sound: Option<String>,

    pub gui_checkbox_sound: Option<String>,

    pub ore_twinkle: Option<String>,

    pub ore_twinkle_chance: i32,

    pub gui_build_sound: Option<String>,

    pub building_slam: Option<String>,

    pub gui_tab_sound: Option<String>,

    pub(super) incoming_message_sound: Option<String>,

    pub(super) game_closed_sound: Option<String>,

    pub(super) message_char_typed_sound: Option<String>,

    pub(super) system_error_sound: Option<String>,

    pub(super) options_changed_sound: Option<String>,

    pub(super) player_left_sound: Option<String>,

    pub(super) game_forming_sound: Option<String>,
    pub(super) player_joined_sound: Option<String>,

    pub message_delay_minutes: crate::util::native_x87::NativeF64Bits,

    pub shroud_grow: bool,

    pub shroud_rate: NativeF64Bits,

    pub fog_rate: NativeF64Bits,

    pub speak_delay_minutes: f64,

    pub gui_combo_open_sound: Option<String>,

    pub gui_combo_close_sound: Option<String>,

    pub(super) gui_open_sound: Option<String>,
    pub(super) gui_close_sound: Option<String>,

    pub bunker_walls_down_sound: Option<String>,

    pub bunker_walls_up_sound: Option<String>,

    pub direct_rocking_coefficient: SimFixed,

    pub fallback_coefficient: SimFixed,

    pub chrono_in_sound: Option<String>,

    pub chrono_out_sound: Option<String>,

    pub(super) time_warp_out_sound: Option<String>,
    pub(super) time_warp_in_sound: Option<String>,

    pub(super) cheer_sound: Option<String>,

    pub(super) maximum_cheer_rate: i32,

    pub impact_water_sound: Option<String>,
    pub impact_land_sound: Option<String>,

    pub sinking_sound: Option<String>,

    pub score_anim_sound: Option<String>,

    pub construction_sound: Option<String>,

    pub building_repaired_sound: Option<String>,

    pub bomb_ticking_sound: Option<String>,

    pub bomb_attach_sound: Option<String>,

    pub damage_delay_minutes: f32,

    pub spy_power_blackout: i32,

    pub spy_money_steal_percent: NativeF32Bits,

    pub damage_fire_types: Vec<AnimRef>,

    pub on_fire: Vec<String>,

    pub barrel_particle: Option<String>,

    pub barrel_explode: Option<String>,

    pub barrel_debris: Vec<String>,

    pub tiberium_short_scan: i32,

    pub tiberium_long_scan: i32,

    pub buildup_time: f64,

    pub slave_miner_short_scan: i32,

    pub slave_miner_slave_scan: i32,

    pub drain_money_frame_delay: i32,

    pub drain_money_amount: i32,

    pub slave_miner_long_scan: i32,

    pub slave_miner_scan_correction: i32,

    pub slave_miner_kick_frame_delay: i32,

    pub maximum_queued_objects: i32,

    pub building_production_queue: bool,

    #[cfg(feature = "phobos")]
    pub building_type_selectable: bool,

    pub ai_fire_sale: bool,

    pub ai_fire_sale_delay: i32,

    pub ai_all_to_hunt: bool,

    pub gather_when_mcv_deploy: bool,

    pub art_image_swap: bool,

    #[cfg(feature = "phobos")]
    pub timer_blink_color_scheme: i32,

    pub harvester_too_far_distance: i32,

    pub approach_target_reset_multiplier: i32,

    pub chrono_harv_too_far_distance: i32,

    pub harvester_load_rate: i32,

    pub harvester_dump_frames: u16,

    pub chrono_delay: i32,

    pub chrono_reinf_delay: i32,

    pub chrono_distance_factor: i32,

    pub chrono_trigger: bool,

    pub chrono_minimum_delay: i32,

    pub chrono_range_minimum: i32,

    pub purifier_bonus: NativeF32Bits,

    pub ai_virtual_purifiers: [i32; 3],

    pub disabled_disguise_detection_percent: Vec<i32>,

    pub allied_survivor_divisor: i32,

    pub soviet_survivor_divisor: i32,

    pub third_survivor_divisor: i32,

    pub allied_crew: Option<String>,
    pub soviet_crew: Option<String>,
    pub third_crew: Option<String>,
    pub technician: Option<String>,
    pub engineer_infantry: Option<String>,

    pub engineer_capture_level: NativeF32Bits,

    pub crew_escape: crate::util::native_x87::NativeF64Bits,

    pub refund_percent: crate::util::native_x87::NativeF64Bits,

    pub ship_sinking_weight: SimFixed,

    pub tracked_uphill: NativeF64Bits,

    pub tracked_downhill: NativeF64Bits,

    pub wheeled_uphill: NativeF64Bits,

    pub wheeled_downhill: NativeF64Bits,

    pub extra_unit_light: i32,

    pub extra_infantry_light: i32,

    pub extra_aircraft_light: i32,

    pub close_enough: i32,

    pub stray: i32,

    pub relaxed_stray: i32,

    pub guard_mode_stray: i32,

    pub unit_repair_rate: f64,

    pub charge_to_drain_ratio: NativeF64Bits,

    pub infantry_repair_step: i32,
    pub infantry_repair_rate: f64,

    pub repair_step: i32,

    pub repair_percent: f64,

    pub reload_rate: f64,

    pub tiberium_heal_minutes: f64,

    pub tiberium_transmogrify: i32,

    pub small_visceroid: Option<String>,

    pub large_visceroid: Option<String>,

    pub path_delay: f64,

    pub blockage_path_delay_ticks: i32,

    pub power_surplus: i32,

    pub enable_power_surplus: bool,

    pub power_surplus_scale_to_drain_amount: i32,

    pub ai_auto_deploy_frame_delay: Vec<i32>,

    #[cfg(feature = "phobos")]
    pub infantry_auto_deploy: bool,

    #[cfg(feature = "phobos")]
    pub allow_damage_on_self: bool,

    #[cfg(feature = "phobos")]
    pub decloak_damaged_targets: bool,

    #[cfg(feature = "phobos")]
    pub rof_random_delay: crate::rules::ini_value::PartialIntPair,

    pub ai_force_prediction_fudge: Vec<i32>,

    pub ai_pick_wall_defense_percent: Vec<i32>,

    pub player_scatter: bool,

    pub player_return_fire: bool,

    pub iq_scatter: i32,

    pub max_iq_levels: i32,

    pub iq_production: i32,

    pub iq_harvester: i32,

    pub iq_super_weapons: i32,

    pub iq_guard_area: i32,

    pub iq_repair_sell: i32,

    pub iq_auto_crush: i32,

    pub iq_sell_back: i32,

    pub credit_reserve: i32,

    pub lightning_storm_duration: i32,

    pub lightning_damage: i32,

    pub lightning_deferment: i32,

    pub lightning_hit_delay: i32,

    pub lightning_scatter_delay: i32,

    pub lightning_cell_spread: i32,

    pub lightning_separation: i32,

    pub lightning_warhead: String,

    pub weather_con_bolt_explosion: String,

    pub weapon_nullify_anim: String,

    #[cfg(feature = "phobos")]
    pub missing_cameo: String,

    pub ambient_change_rate_nonzero: bool,

    pub ambient_change_interval_frames: i32,

    pub ambient_change_step: i32,

    pub iron_curtain_duration: i32,

    pub iron_curtain_invoke_anim: String,

    pub chrono_placement_anim: String,

    pub chrono_blast_anim: String,

    pub chrono_blast_dest_anim: String,

    pub dominator_warhead: String,

    pub dominator_first_anim: String,

    pub dominator_second_anim: String,

    pub dominator_fire_at_percentage: i32,

    pub dominator_capture_range: i32,

    pub dominator_damage: i32,

    pub ion_blast_anim: String,

    pub ion_beam_anim: String,

    pub ion_cannon_damage: i32,

    pub spotlight: SpotlightRules,

    pub force_shield_radius: i32,

    pub force_shield_duration: i32,

    pub force_shield_blackout_duration: i32,

    pub force_shield_fade_sound_time: i32,

    pub force_shield_invoke_anim: String,

    pub psychic_reveal_radius: i32,

    pub mutate_warhead: String,

    pub mutate_explosion_warhead: String,

    pub empulse_warhead: Option<String>,

    pub mutate_explosion: bool,

    pub metallic_debris: Vec<String>,

    pub weather_con_clouds: Vec<String>,

    pub weather_con_bolts: Vec<String>,
}

const U_REPAIR_RATE_MINUTES: f64 = 0.016;

pub(crate) const DEFAULT_SURVIVOR_DIVISORS: [i32; 3] = [200, 100, 300];

pub(crate) const DEFAULT_MAXIMUM_CHEER_RATE: i32 = 1;

#[cfg(feature = "phobos")]
pub(crate) const DEFAULT_MISSING_CAMEO: &str = "XXICON.SHP";

pub(crate) const DEFAULT_AMBIENT_CHANGE_RATE: NativeF64Bits =
    NativeF64Bits::from_bits(0x3fc9_9999_9999_999a);
pub(crate) const DEFAULT_AMBIENT_CHANGE_STEP: NativeF64Bits =
    NativeF64Bits::from_bits(0x3fb9_9999_9999_999a);

pub(crate) const fn default_fog_rate() -> NativeF64Bits {

    NativeF64Bits::from_bits(0x3fa9_9999_9999_999a)
}

pub(crate) const fn default_shroud_rate() -> NativeF64Bits {

    NativeF64Bits::from_bits(0x4010_0000_0000_0000)
}

#[cfg(feature = "phobos")]
pub(crate) fn default_missing_cameo() -> String {
    DEFAULT_MISSING_CAMEO.to_owned()
}

impl Default for GeneralRules {
    fn default() -> Self {
        let (ambient_change_rate_nonzero, ambient_change_interval_frames, ambient_change_step) =
            ambient_change_terms(
                f64::from_bits(DEFAULT_AMBIENT_CHANGE_RATE.bits()),
                f64::from_bits(DEFAULT_AMBIENT_CHANGE_STEP.bits()),
            );
        Self {
            npatch_enabled: None,
            max_waypoint_path_length: 15,
            talk_bubble_time: 300,
            flash_frame_time: 7,
            weed_capacity: 0,
            radar_combat_flash_time: 21,
            crater_level: 4,
            detail: DetailRules::default(),
            pose_dir: 0,
            deploy_dir: 0,
            scroll_multiplier: 0.07,

            savour_delay_minutes: 0.03,

            gravity: 3,
            wind_direction: -1,
            veteran_sight: 0.0,
            veteran_combat: 1.0,
            veteran_speed: 1.0,
            veteran_rof: 1.0,
            difficulty_rows: [DifficultyRules::default(); 3],
            game_speed_bias: 1.0,
            veteran_armor: 1.0,
            curley_shuffle: false,
            enable_ai_build_limitation: false,
            disable_parallel_ai_queues: false,
            repair_rate_minutes: 0.016,

            self_heal_infantry_frames: 1000,
            self_heal_infantry_amount: 1,
            self_heal_unit_frames: 1000,
            self_heal_unit_amount: 1,
            veteran_ratio: VETERAN_RATIO_DEFAULT,
            veteran_cap: VETERAN_CAP_DEFAULT,
            computer_base_defense_response: 3,

            maximum_building_placement_failures: 5,
            placement_delay: 0.05,
            attack_delay: 5.0,
            campaign_money_delta_easy: 5000,
            campaign_money_delta_hard: -5000,
            ai_alternate_production_credit_cutoff: 1000,
            ai_restrict_replace_time: 500,
            team_delays: Vec::new(),
            total_ai_team_cap: Vec::new(),
            minimum_ai_defensive_teams: Vec::new(),
            maximum_ai_defensive_teams: Vec::new(),
            use_min_defense_rule: true,
            fill_earliest_team_probability: Vec::new(),
            dissolve_unfilled_team_delay: 5000,
            ai_safe_distance: 8,
            patrol_scan_minutes: NativeF64Bits::from_bits(0x3f90_624d_d2f1_a9fc),
            ai_trigger_success_weight_delta: NativeF64Bits::ONE,
            ai_trigger_failure_weight_delta: NativeF64Bits::from_bits((-1.0_f64).to_bits()),
            ai_trigger_track_record_coefficient: NativeF64Bits::ONE,
            harvesters_per_refinery: Vec::new(),
            ai_minor_super_ready_percent: NativeF32Bits::from_bits(0x3f4c_cccd),
            base_defense_delay_minutes: 0.25,
            suspend_priority: 20,
            suspend_delay_minutes: 2.0,
            leptons_per_sight_increase: 0,
            gap_radius: 10,
            reveal_by_height: true,
            ally_reveal: true,
            allies_allowed: false,
            ally_change_allowed: true,
            comp_easy_bonus: true,
            paranoid: true,
            tunnel_speed: SimFixed::ONE,
            missile_rot_var: 0.25,
            safety_altitude: 500,
            line_trail_color_override: [0; 3],
            chrono_beam_color: [0; 3],
            flight_level: 500,
            attacking_aircraft_sight_range: 5,
            display_cruise_height: 400,
            jumpjet_smooth_facing: false,
            jumpjet_land_nearby: 0,
            ai_nearest_enemy: false,

            hover_height: 120,
            hover_bob: NativeF64Bits::from_bits(0x403e_0000_0000_0000),
            hover_boost: NativeF64Bits::from_bits(0x3ff4_cccc_cccc_cccd),
            hover_acceleration: NativeF64Bits::from_bits(0x3f9e_b851_eb85_1eb8),
            hover_brake: NativeF64Bits::from_bits(0x3f9e_b851_eb85_1eb8),
            hover_dampen: NativeF64Bits::from_bits(0x3fe9_9999_9999_999a),

            parachute_max_fall_rate: -3,
            no_parachute_max_fall_rate: -100,
            paradrop_radius: 1024,
            parachute_shp: None,
            vehicle_parachute: None,
            amer_paradrop: ParadropList::default(),
            ally_paradrop: ParadropList::default(),
            sov_paradrop: ParadropList::default(),
            yuri_paradrop: ParadropList::default(),
            anim_to_infantry: Vec::new(),
            base_unit_types: Vec::new(),
            multiplayer_ai_cm: Vec::new(),
            ai_hate_delays: Vec::new(),
            pad_aircraft_types: Vec::new(),
            separate_aircraft: false,
            prism_type: None,
            drop_zone_anim: None,
            drop_zone_radius: 1024,
            prerequisite_proc_alternate: None,
            prism_support: PrismSupportRules::default(),
            building_types: GeneralBuildingTypes::default(),
            growth_rate_minutes: 2.0,

            warp_in: AnimRef {
                name: String::new(),
            },
            warp_out: AnimRef {
                name: String::new(),
            },
            warp_away: AnimRef {
                name: String::new(),
            },
            chrono_sparkle1: AnimRef {
                name: String::new(),
            },
            wake: AnimRef {
                name: String::new(),
            },
            move_flash: AnimRef {
                name: String::new(),
            },
            behind: None,

            infantry_death_anims: [
                None,
                None,
                None,
                None,
                None,
                Some("ELECTRO".to_string()),
                None,
                None,
                None,
                None,
                None,
            ],
            attack_cursor_on_disguise: false,
            allow_shrouded_subterannean_moves: false,
            default_mirage_disguises: Vec::new(),
            infantry_disguises: Default::default(),
            secret_lab_choices: Default::default(),
            infantry_blink_disguise_time: 0,
            tree_targeting: false,
            tree_strength: 25,
            condition_yellow: 0.5,
            condition_red: 0.5,
            cloaking_stages: 9,
            cloak_delay_frames: 0,
            cloak_sound: None,
            ares_decloak_sound: None,
            leave_bio_reactor_sound: None,
            enter_bio_reactor_sound: None,
            enter_grinder_sound: None,
            upgrade_veteran_sound: None,
            upgrade_elite_sound: None,
            slaves_free_sound: None,
            crate_money_sound: None,
            crate_reveal_sound: None,
            crate_fire_sound: None,
            crate_armour_sound: None,
            crate_speed_sound: None,
            crate_unit_sound: None,
            crate_promote_sound: None,
            elite_flash_timer: 0,
            idle_action_frequency: f64::from_bits(0x3fb5_3f7c_ed91_6873),
            force_shield_color: 0,
            laser_target_color: 0,
            #[cfg(feature = "phobos")]
            airstrike_line_color: [255, 0, 0],
            #[cfg(feature = "phobos")]
            airstrike_line_z_adjust: 0,
            iron_curtain_color: 0,
            berserk_color: 0,
            airstrike_abort_sound: None,
            airstrike_attack_voice: None,
            gate_sounds: [None, None],
            condition_red_sparking_probability: 0.02,
            condition_yellow_sparking_probability: 0.01,
            condition_red_spark_threshold: unit_draw_threshold(0.02),
            condition_yellow_spark_threshold: unit_draw_threshold(0.01),
            dumb_my_effectiveness_coefficient: 200.0,
            dumb_target_effectiveness_coefficient: 200.0,
            dumb_target_special_threat_coefficient: 200.0,
            dumb_target_strength_coefficient: 200.0,
            dumb_target_distance_coefficient: -1.0,
            threat_coefficient_defaults: Default::default(),
            enemy_house_threat_bonus: 0.0,
            threat_per_occupant: 5,
            normal_targeting_delay: 27,
            dead_bodies: Vec::new(),
            guard_area_targeting_delay: 36,
            building_garrisoned_sound: None,
            building_abandoned_sound: None,
            sell_sound: None,
            base_under_attack_sound: None,
            building_die_sound: None,
            building_damage_sound: None,
            create_unit_sound: None,
            create_infantry_sound: None,
            create_aircraft_sound: None,
            disk_laser_charge_up: None,
            lightning_sounds: Vec::new(),
            ice: Default::default(),
            credit_ticks: Vec::new(),
            storm_sound: None,

            lightning_print_text: true,
            dig_sound: None,
            dig_anim: None,
            webbed_infantry: None,
            nuke_take_off: String::new(),
            ai_super_defense_probability: Vec::new(),
            ai_super_defense_distance: 10,
            ai_super_defense_frames: 25,
            ai_ion_cannon_values: AiIonCannonValues::default(),
            psychic_dominator_activate_sound: None,
            genetic_mutator_activate_sound: None,
            psychic_reveal_activate_sound: None,
            spy_plane_camera: None,
            spy_plane_camera_frames: 16,
            chute_sound: None,
            gui_main_button_sound: None,
            gui_move_in_sound: None,
            gui_move_out_sound: None,
            shell_button_slide_sound: None,
            generic_click_sound: None,
            guard_sound: None,
            stop_sound: None,
            radar_on: None,
            radar_off: None,
            movie_on: None,
            movie_off: None,
            spy_sat_activation_sound: None,
            spy_sat_deactivation_sound: None,
            voice_ifv_repair: None,
            start_planning_mode_sound: None,
            end_planning_mode_sound: None,
            add_planning_mode_command_sound: None,
            place_beacon_sound: None,
            scatter_sound: None,
            scold_sound: None,
            generic_beep_sound: None,
            gui_checkbox_sound: None,
            ore_twinkle: None,
            ore_twinkle_chance: 50,
            gui_build_sound: None,
            building_slam: None,
            gui_tab_sound: None,
            incoming_message_sound: None,
            message_char_typed_sound: None,
            system_error_sound: None,
            options_changed_sound: None,
            player_left_sound: None,
            player_joined_sound: None,
            game_forming_sound: None,
            game_closed_sound: None,
            message_delay_minutes: crate::util::native_x87::NativeF64Bits::from_bits(
                0x3FE3_3333_3333_3333,
            ),
            shroud_grow: false,
            shroud_rate: default_shroud_rate(),
            fog_rate: default_fog_rate(),
            speak_delay_minutes: 0.0,
            gui_combo_open_sound: None,
            gui_combo_close_sound: None,
            gui_open_sound: None,
            gui_close_sound: None,
            bunker_walls_down_sound: None,
            bunker_walls_up_sound: None,
            direct_rocking_coefficient: SimFixed::lit("1.5"),
            fallback_coefficient: SimFixed::lit("0.1"),
            chrono_in_sound: Some("ChronoMinerTeleport".to_string()),
            chrono_out_sound: Some("ChronoMinerTeleport".to_string()),
            time_warp_out_sound: None,
            time_warp_in_sound: None,
            cheer_sound: None,
            maximum_cheer_rate: DEFAULT_MAXIMUM_CHEER_RATE,
            impact_water_sound: None,
            impact_land_sound: None,
            sinking_sound: None,
            score_anim_sound: None,
            construction_sound: None,
            building_repaired_sound: None,
            bomb_ticking_sound: None,
            bomb_attach_sound: None,
            damage_delay_minutes: 1.0,
            spy_power_blackout: 0,
            spy_money_steal_percent: NativeF32Bits::from_bits(0x3F00_0000),
            damage_fire_types: vec![],
            on_fire: Vec::new(),
            barrel_particle: None,
            barrel_explode: None,
            barrel_debris: Vec::new(),
            tiberium_short_scan: 0x600,
            tiberium_long_scan: 0x2000,
            buildup_time: f64::from_bits(0x3FA9_9999_9999_999A),
            slave_miner_short_scan: 0x500,
            slave_miner_slave_scan: 0x1000,
            drain_money_frame_delay: 100,
            drain_money_amount: 0,
            slave_miner_long_scan: 0x5000,
            slave_miner_scan_correction: 0x300,
            slave_miner_kick_frame_delay: 0x7FFF_FFFF,
            maximum_queued_objects: 5,
            building_production_queue: false,
            #[cfg(feature = "phobos")]
            building_type_selectable: false,
            ai_fire_sale: true,
            ai_fire_sale_delay: 0,
            ai_all_to_hunt: true,
            gather_when_mcv_deploy: true,
            art_image_swap: false,
            #[cfg(feature = "phobos")]
            timer_blink_color_scheme: 5,
            harvester_too_far_distance: 5,
            approach_target_reset_multiplier: 1,
            chrono_harv_too_far_distance: 50,
            harvester_load_rate: 2,
            harvester_dump_frames: 15,
            chrono_delay: 60,
            chrono_reinf_delay: 180,
            chrono_distance_factor: 48,
            chrono_trigger: true,
            chrono_minimum_delay: 16,
            chrono_range_minimum: 0,
            purifier_bonus: NativeF32Bits::from_bits(0x3E80_0000),
            ai_virtual_purifiers: [4, 2, 0],
            disabled_disguise_detection_percent: Vec::new(),
            allied_survivor_divisor: DEFAULT_SURVIVOR_DIVISORS[0],
            soviet_survivor_divisor: DEFAULT_SURVIVOR_DIVISORS[1],
            third_survivor_divisor: DEFAULT_SURVIVOR_DIVISORS[2],
            allied_crew: None,
            soviet_crew: None,
            third_crew: None,
            technician: None,
            engineer_infantry: None,
            engineer_capture_level: NativeF32Bits::ONE,
            crew_escape: crate::util::native_x87::NativeF64Bits::from_bits(0x3fe0_0000_0000_0000),
            refund_percent: crate::util::native_x87::NativeF64Bits::from_bits(
                0x3fe0_0000_0000_0000,
            ),
            ship_sinking_weight: SimFixed::lit("3.0"),

            tracked_uphill: NativeF64Bits::ONE,
            tracked_downhill: NativeF64Bits::ONE,
            wheeled_uphill: NativeF64Bits::ONE,
            wheeled_downhill: NativeF64Bits::ONE,
            extra_unit_light: 0,
            extra_infantry_light: 0,
            extra_aircraft_light: 0,

            close_enough: 0x280,
            stray: 0x200,
            relaxed_stray: 0x200,
            guard_mode_stray: 0,

            unit_repair_rate: U_REPAIR_RATE_MINUTES,
            charge_to_drain_ratio: NativeF64Bits::from_bits(0x4008_0000_0000_0000),

            infantry_repair_step: 1,
            infantry_repair_rate: 0.016,
            repair_step: 5,
            repair_percent: 0.25,
            #[cfg(feature = "phobos")]
            prone_speed_crawls: 0.67,
            #[cfg(feature = "phobos")]
            prone_speed_no_crawls: 1.5,

            reload_rate: 0.05,
            tiberium_heal_minutes: f64::from_bits(0x3F91_1111_1111_1111),
            tiberium_transmogrify: 0,
            small_visceroid: None,
            large_visceroid: None,

            path_delay: 0.016,

            blockage_path_delay_ticks: 60,
            power_surplus: 50,
            enable_power_surplus: false,
            power_surplus_scale_to_drain_amount: 0,
            ai_auto_deploy_frame_delay: Vec::new(),
            #[cfg(feature = "phobos")]
            infantry_auto_deploy: false,
            #[cfg(feature = "phobos")]
            allow_damage_on_self: false,
            #[cfg(feature = "phobos")]
            decloak_damaged_targets: true,
            #[cfg(feature = "phobos")]
            rof_random_delay: crate::rules::ini_value::PartialIntPair {
                low: 0,
                high: 2,
                values: 2,
            },
            ai_force_prediction_fudge: Vec::new(),
            ai_pick_wall_defense_percent: Vec::new(),

            player_scatter: false,
            player_return_fire: false,
            iq_scatter: 3,
            max_iq_levels: 5,
            iq_production: 5,
            iq_harvester: 3,
            iq_super_weapons: 4,
            iq_guard_area: 4,
            iq_repair_sell: 3,
            iq_auto_crush: 2,
            iq_sell_back: 2,
            credit_reserve: 1000,
            cliff_back_impassability: read_cliff_back_impassability(None),
            lightning_storm_duration: 900,
            lightning_damage: 200,
            lightning_deferment: 250,
            lightning_hit_delay: 90,
            lightning_scatter_delay: 10,
            lightning_cell_spread: 10,
            lightning_separation: 3,
            lightning_warhead: String::new(),
            weather_con_bolt_explosion: String::new(),
            weapon_nullify_anim: String::new(),
            #[cfg(feature = "phobos")]
            missing_cameo: DEFAULT_MISSING_CAMEO.to_owned(),
            ambient_change_rate_nonzero,
            ambient_change_interval_frames,
            ambient_change_step,
            iron_curtain_duration: 0,
            iron_curtain_invoke_anim: String::new(),
            chrono_placement_anim: String::new(),
            chrono_blast_anim: String::new(),
            chrono_blast_dest_anim: String::new(),
            dominator_warhead: String::new(),
            dominator_first_anim: String::new(),
            dominator_second_anim: String::new(),

            dominator_fire_at_percentage: 50,
            dominator_capture_range: 2,
            dominator_damage: 50,
            ion_blast_anim: String::new(),
            ion_beam_anim: String::new(),
            ion_cannon_damage: 700,
            spotlight: SpotlightRules::default(),
            force_shield_radius: 10,
            force_shield_duration: 400,
            force_shield_blackout_duration: 800,
            force_shield_fade_sound_time: 50,
            force_shield_invoke_anim: String::new(),
            psychic_reveal_radius: 3,
            mutate_warhead: String::new(),
            mutate_explosion_warhead: String::new(),
            empulse_warhead: None,
            mutate_explosion: false,
            metallic_debris: Vec::new(),
            weather_con_clouds: Vec::new(),
            weather_con_bolts: Vec::new(),
        }
    }
}

const VETERAN_RATIO_DEFAULT: f64 = 3.0;

const VETERAN_CAP_DEFAULT: f64 = 2.0;

pub(crate) fn ambient_change_terms(rate: f64, step: f64) -> (bool, i32, i32) {
    use crate::util::native_x87::{MaskedX87Chop53 as X, MaskedX87Ordering, NativeF64Bits};
    let rate = X::load_f64(NativeF64Bits::from_bits(rate.to_bits()));
    let step = X::load_f64(NativeF64Bits::from_bits(step.to_bits()));

    let enabled = matches!(
        X::compare(rate, X::load_i32(0)),
        MaskedX87Ordering::Less | MaskedX87Ordering::Greater
    );
    (
        enabled,
        X::ftol_i32_low_masked(X::mul(rate, X::load_i32(900))),
        X::ftol_i32_low_masked(X::mul(step, X::load_i32(100))),
    )
}

pub(crate) fn read_cliff_back_impassability(general: Option<&IniSection>) -> u8 {
    general.map_or(0, |general| general.read_int("CliffBackImpassability", 0)) as u8
}

impl GeneralRules {
    pub fn allow_shrouded_subterannean_moves(&self) -> bool {
        self.allow_shrouded_subterannean_moves
    }

    pub(crate) fn threat_coefficient_defaults(
        &self,
    ) -> crate::rules::threat_coefficients::ThreatCoefficients {
        self.threat_coefficient_defaults
    }

    pub fn shroud_growth_interval_frames(&self) -> i32 {
        native_minutes_to_frames(f64::from_bits(self.shroud_rate.bits()))
    }

    pub fn fog_regrowth_interval_frames(&self) -> i32 {
        native_minutes_to_frames(f64::from_bits(self.fog_rate.bits()))
    }

    pub fn secret_lab_choices(&self) -> &[Vec<String>; 3] {
        &self.secret_lab_choices
    }

    pub fn incoming_message_sound(&self) -> Option<&str> {
        self.incoming_message_sound.as_deref()
    }

    pub fn voice_ifv_repair(&self) -> Option<&str> {
        self.voice_ifv_repair.as_deref()
    }

    pub fn message_char_typed_sound(&self) -> Option<&str> {
        self.message_char_typed_sound.as_deref()
    }

    pub fn system_error_sound(&self) -> Option<&str> {
        self.system_error_sound.as_deref()
    }

    pub fn options_changed_sound(&self) -> Option<&str> {
        self.options_changed_sound.as_deref()
    }

    pub fn player_left_sound(&self) -> Option<&str> {
        self.player_left_sound.as_deref()
    }

    pub fn player_joined_sound(&self) -> Option<&str> {
        self.player_joined_sound.as_deref()
    }

    pub fn game_forming_sound(&self) -> Option<&str> {
        self.game_forming_sound.as_deref()
    }

    pub fn game_closed_sound(&self) -> Option<&str> {
        self.game_closed_sound.as_deref()
    }

    pub fn wind_direction(&self) -> i32 {
        self.wind_direction
    }

    pub fn building_damage_sound(&self) -> Option<&str> {
        self.building_damage_sound.as_deref()
    }

    pub fn create_unit_sound(&self) -> Option<&str> {
        self.create_unit_sound.as_deref()
    }

    pub fn create_infantry_sound(&self) -> Option<&str> {
        self.create_infantry_sound.as_deref()
    }

    pub fn create_aircraft_sound(&self) -> Option<&str> {
        self.create_aircraft_sound.as_deref()
    }

    pub fn disk_laser_charge_up(&self) -> Option<&str> {
        self.disk_laser_charge_up.as_deref()
    }

    pub fn time_warp_out_sound(&self) -> Option<&str> {
        self.time_warp_out_sound.as_deref()
    }

    pub fn time_warp_in_sound(&self) -> Option<&str> {
        self.time_warp_in_sound.as_deref()
    }

    pub fn maximum_cheer_rate(&self) -> i32 {
        self.maximum_cheer_rate
    }

    pub(crate) fn ai_hate_delays(&self) -> &[i32] {
        &self.ai_hate_delays
    }

    pub(crate) fn cheer_sound(&self) -> Option<&str> {
        self.cheer_sound.as_deref()
    }

    pub fn gui_open_sound(&self) -> Option<&str> {
        self.gui_open_sound.as_deref()
    }

    pub fn gui_close_sound(&self) -> Option<&str> {
        self.gui_close_sound.as_deref()
    }

    pub fn score_anim_sound(&self) -> Option<&str> {
        self.score_anim_sound.as_deref()
    }

    pub fn path_delay_ticks(&self) -> i32 {
        native_minutes_to_frames(self.path_delay)
    }

    pub(crate) fn patrol_scan_frames(&self) -> i32 {
        native_minutes_to_frames(f64::from_bits(self.patrol_scan_minutes.bits()))
    }

    pub fn placement_delay_frames(&self) -> i32 {
        native_minutes_to_frames(self.placement_delay)
    }

    pub(crate) fn gate_sound(&self, up: bool) -> Option<&str> {
        self.gate_sounds[usize::from(up)].as_deref()
    }

    pub fn infantry_death_anim(&self, inf_death: i32) -> Option<&str> {
        usize::try_from(inf_death)
            .ok()
            .and_then(|slot| self.infantry_death_anims.get(slot))
            .and_then(Option::as_deref)
    }

    pub(super) fn from_ini(ini: &IniFile) -> Self {
        let defaults = Self::default();

        let display_cruise_height = ini
            .section("JumpjetControls")
            .map_or(defaults.display_cruise_height, |s| {
                s.read_int("CruiseHeight", defaults.display_cruise_height)
            });

        let jumpjet_smooth_facing = ini
            .section("JumpjetControls")
            .is_some_and(|s| s.read_bool("SmoothFacing", false));

        let jumpjet_land_nearby = ini
            .section("JumpjetControls")
            .map_or(0, |s| s.read_int("LandNearby", 0))
            .clamp(0, 8);

        let ai_nearest_enemy = ini
            .section("General")
            .is_some_and(|s| s.read_bool("AINearestEnemy", false));

        let npatch_enabled = ini
            .section("General")
            .and_then(|section| section.read_bool_value("NPatch"));

        let iq = ini.section_or_empty("IQ");

        let iq_production = iq.read_int("Production", defaults.iq_production);

        let iq_harvester = iq.read_int("Harvester", defaults.iq_harvester);

        let iq_super_weapons = iq.read_int("SuperWeapons", defaults.iq_super_weapons);

        let audio_visual = ini.section_or_empty("AudioVisual");
        let message_delay_minutes =
            audio_visual.read_double_bits("MessageDelay", defaults.message_delay_minutes);

        let savour_delay_minutes =
            audio_visual.read_double("SavourDelay", defaults.savour_delay_minutes);
        let pose_dir = audio_visual.read_int("PoseDir", defaults.pose_dir);
        let deploy_dir = audio_visual
            .read_int("DeployDir", defaults.deploy_dir >> 5)
            .wrapping_shl(5);
        let condition_yellow_native = audio_visual.read_double("ConditionYellow", 0.5);
        let condition_red_native = audio_visual.read_double("ConditionRed", defaults.condition_red);

        let bomb_ticking_sound = defaults.bomb_ticking_sound.clone();
        let bomb_attach_sound = defaults.bomb_attach_sound.clone();
        let ally_reveal = audio_visual.read_bool("AllyReveal", defaults.ally_reveal);
        let psychic_reveal_activate_sound = defaults.psychic_reveal_activate_sound.clone();

        let psychic_reveal_radius = ini
            .section_or_empty("CombatDamage")
            .read_int("PsychicRevealRadius", defaults.psychic_reveal_radius);

        let ai = ini.section_or_empty("AI");
        let paranoid = ai.read_bool("Paranoid", defaults.paranoid);

        let allies_allowed = ini
            .section_or_empty("MultiplayerDialogSettings")
            .read_bool("AlliesAllowed", defaults.allies_allowed);
        let ally_change_allowed = ini
            .section_or_empty("MultiplayerDialogSettings")
            .read_bool("AllyChangeAllowed", defaults.ally_change_allowed);
        let attack_delay = ai.read_double("AttackDelay", defaults.attack_delay);
        let path_delay = ai.read_double("PathDelay", defaults.path_delay);
        let blockage_path_delay_ticks =
            ai.read_int("BlockagePathDelay", defaults.blockage_path_delay_ticks);
        let power_surplus = ai.read_int("PowerSurplus", defaults.power_surplus);

        let enable_power_surplus =
            phobos_read(|| ai.read_bool("EnablePowerSurplus", defaults.enable_power_surplus));
        let power_surplus_scale_to_drain_amount = phobos_read(|| {
            ai.read_phobos_int(
                "PowerSurplus.ScaleToDrainAmount",
                defaults.power_surplus_scale_to_drain_amount,
            )
        });

        let extra_unit_light = defaults.extra_unit_light;
        let extra_infantry_light = defaults.extra_infantry_light;
        let extra_aircraft_light = defaults.extra_aircraft_light;

        #[cfg(feature = "phobos")]
        let airstrike_line_color =
            audio_visual.read_phobos_color("AirstrikeLineColor", defaults.airstrike_line_color);
        #[cfg(feature = "phobos")]
        let airstrike_line_z_adjust = crate::rules::ares_switch::not_ares_read(|| {
            audio_visual.read_ares_int("AirstrikeLineZAdjust", defaults.airstrike_line_z_adjust)
        });
        let mut ice = defaults.ice.clone();
        ice.read_audio_visual(&audio_visual);
        let Some(general) = ini.section("General") else {
            return Self {
                ice,
                message_delay_minutes,
                savour_delay_minutes,
                pose_dir,
                deploy_dir,
                iq_production,
                iq_harvester,
                iq_super_weapons,
                display_cruise_height,
                jumpjet_smooth_facing,
                jumpjet_land_nearby,
                ai_nearest_enemy,
                condition_yellow: condition_yellow_native,
                condition_red: condition_red_native,
                path_delay,
                attack_delay,
                blockage_path_delay_ticks,
                power_surplus,
                enable_power_surplus,
                power_surplus_scale_to_drain_amount,
                bomb_ticking_sound,
                bomb_attach_sound,
                ally_reveal,
                allies_allowed,
                ally_change_allowed,
                paranoid,
                psychic_reveal_activate_sound,
                psychic_reveal_radius,
                extra_unit_light,
                extra_infantry_light,
                extra_aircraft_light,
                #[cfg(feature = "phobos")]
                airstrike_line_color,
                #[cfg(feature = "phobos")]
                airstrike_line_z_adjust,
                ..defaults
            };
        };

        let combat_damage = ini.section_or_empty("CombatDamage");

        let mut infantry_death_anims = defaults.infantry_death_anims.clone();
        infantry_death_anims[5] = Some(
            ini.section("Animations")
                .and_then(|section| section.registry_ids().get(1).copied())
                .filter(|name| !name.is_empty())
                .unwrap_or("ELECTRO")
                .to_string(),
        );

        let condition_red_spark_prob: f64 =
            general.read_double("ConditionRedSparkingProbability", 0.02);
        let condition_yellow_spark_prob: f64 =
            general.read_double("ConditionYellowSparkingProbability", 0.01);
        ice.read_general(general);
        Self {
            ice,
            pose_dir,
            deploy_dir,
            max_waypoint_path_length: general
                .read_int("MaxWaypointPathLength", defaults.max_waypoint_path_length),
            flash_frame_time: general.read_int("FlashFrameTime", defaults.flash_frame_time),
            weed_capacity: general.read_int("WeedCapacity", defaults.weed_capacity),
            radar_combat_flash_time: general
                .read_int("RadarCombatFlashTime", defaults.radar_combat_flash_time),
            crater_level: general.read_int("CraterLevel", defaults.crater_level),
            scroll_multiplier: audio_visual
                .read_double("ScrollMultiplier", defaults.scroll_multiplier),
            savour_delay_minutes,
            condition_red_sparking_probability: condition_red_spark_prob,
            condition_yellow_sparking_probability: condition_yellow_spark_prob,
            condition_red_spark_threshold: unit_draw_threshold(condition_red_spark_prob),
            condition_yellow_spark_threshold: unit_draw_threshold(condition_yellow_spark_prob),
            dumb_my_effectiveness_coefficient: general.read_double(
                "DumbMyEffectivenessCoefficient",
                defaults.dumb_my_effectiveness_coefficient,
            ),
            dumb_target_effectiveness_coefficient: general.read_double(
                "DumbTargetEffectivenessCoefficient",
                defaults.dumb_target_effectiveness_coefficient,
            ),
            dumb_target_special_threat_coefficient: general.read_double(
                "DumbTargetSpecialThreatCoefficient",
                defaults.dumb_target_special_threat_coefficient,
            ),
            dumb_target_strength_coefficient: general.read_double(
                "DumbTargetStrengthCoefficient",
                defaults.dumb_target_strength_coefficient,
            ),
            dumb_target_distance_coefficient: general.read_double(
                "DumbTargetDistanceCoefficient",
                defaults.dumb_target_distance_coefficient,
            ),

            threat_coefficient_defaults: defaults.threat_coefficient_defaults,
            enemy_house_threat_bonus: general
                .read_double("EnemyHouseThreatBonus", defaults.enemy_house_threat_bonus),
            threat_per_occupant: general
                .read_int("ThreatPerOccupant", defaults.threat_per_occupant),

            dead_bodies: defaults.dead_bodies.clone(),

            normal_targeting_delay: general
                .read_int("NormalTargetingDelay", defaults.normal_targeting_delay),
            guard_area_targeting_delay: general.read_int(
                "GuardAreaTargetingDelay",
                defaults.guard_area_targeting_delay,
            ),
            veteran_sight: general.read_double("VeteranSight", defaults.veteran_sight),
            veteran_combat: general.read_double("VeteranCombat", defaults.veteran_combat),
            veteran_speed: general.read_double("VeteranSpeed", defaults.veteran_speed),
            veteran_rof: general.read_double("VeteranROF", defaults.veteran_rof),
            game_speed_bias: general.read_double("GameSpeedBias", defaults.game_speed_bias),
            veteran_armor: general.read_double("VeteranArmor", 1.0),
            curley_shuffle: general.read_bool("CurleyShuffle", defaults.curley_shuffle),

            enable_ai_build_limitation: crate::rules::npatch_switch::npatch_read(|| {
                general.read_bool(
                    "EnableAIBuildLimitation",
                    defaults.enable_ai_build_limitation,
                )
            }),

            disable_parallel_ai_queues: crate::rules::npatch_switch::npatch_read(|| {
                general.read_bool(
                    "DisableParallelAIQueues",
                    general
                        .read_bool_value("DisableAIParallelProduction")
                        .unwrap_or(defaults.disable_parallel_ai_queues),
                )
            }),
            repair_rate_minutes: general.read_double("RepairRate", defaults.repair_rate_minutes),

            self_heal_infantry_frames: general
                .read_int("SelfHealInfantryFrames", defaults.self_heal_infantry_frames),
            self_heal_infantry_amount: general
                .read_int("SelfHealInfantryAmount", defaults.self_heal_infantry_amount),
            self_heal_unit_frames: general
                .read_int("SelfHealUnitFrames", defaults.self_heal_unit_frames),
            self_heal_unit_amount: general
                .read_int("SelfHealUnitAmount", defaults.self_heal_unit_amount),
            veteran_ratio: general.read_double("VeteranRatio", VETERAN_RATIO_DEFAULT),
            veteran_cap: general.read_double("VeteranCap", VETERAN_CAP_DEFAULT),
            computer_base_defense_response: ai.read_int(
                "ComputerBaseDefenseResponse",
                defaults.computer_base_defense_response,
            ),

            maximum_building_placement_failures: general.read_int(
                "MaximumBuildingPlacementFailures",
                defaults.maximum_building_placement_failures,
            ),
            placement_delay: general.read_double("PlacementDelay", defaults.placement_delay),
            attack_delay,
            campaign_money_delta_easy: general
                .read_int("CampaignMoneyDeltaEasy", defaults.campaign_money_delta_easy),
            campaign_money_delta_hard: general
                .read_int("CampaignMoneyDeltaHard", defaults.campaign_money_delta_hard),
            ai_alternate_production_credit_cutoff: general.read_int(
                "AIAlternateProductionCreditCutoff",
                defaults.ai_alternate_production_credit_cutoff,
            ),
            ai_restrict_replace_time: general
                .read_int("AIRestrictReplaceTime", defaults.ai_restrict_replace_time),
            team_delays: general.read_int_list("TeamDelays").unwrap_or_default(),
            total_ai_team_cap: general.read_int_list("TotalAITeamCap").unwrap_or_default(),
            minimum_ai_defensive_teams: general
                .read_int_list("MinimumAIDefensiveTeams")
                .unwrap_or_default(),
            maximum_ai_defensive_teams: general
                .read_int_list("MaximumAIDefensiveTeams")
                .unwrap_or_default(),
            use_min_defense_rule: general
                .read_bool("UseMinDefenseRule", defaults.use_min_defense_rule),
            fill_earliest_team_probability: general
                .read_int_list("FillEarliestTeamProbability")
                .unwrap_or_default(),
            dissolve_unfilled_team_delay: general.read_int(
                "DissolveUnfilledTeamDelay",
                defaults.dissolve_unfilled_team_delay,
            ),
            ai_safe_distance: general.read_int("AISafeDistance", defaults.ai_safe_distance),
            ai_trigger_success_weight_delta: general.read_double_bits(
                "AITriggerSuccessWeightDelta",
                defaults.ai_trigger_success_weight_delta,
            ),
            ai_trigger_failure_weight_delta: general.read_double_bits(
                "AITriggerFailureWeightDelta",
                defaults.ai_trigger_failure_weight_delta,
            ),
            ai_trigger_track_record_coefficient: general.read_double_bits(
                "AITriggerTrackRecordCoefficient",
                defaults.ai_trigger_track_record_coefficient,
            ),
            harvesters_per_refinery: general
                .read_int_list("HarvestersPerRefinery")
                .unwrap_or_default(),
            ai_minor_super_ready_percent: general.read_double_to_float(
                "AIMinorSuperReadyPercent",
                defaults.ai_minor_super_ready_percent,
            ),
            base_defense_delay_minutes: general
                .read_double("BaseDefenseDelay", defaults.base_defense_delay_minutes),
            suspend_priority: general.read_int("SuspendPriority", defaults.suspend_priority),
            suspend_delay_minutes: general
                .read_double("SuspendDelay", defaults.suspend_delay_minutes),
            leptons_per_sight_increase: general.read_int("LeptonsPerSightIncrease", 0),
            gap_radius: general.read_int("GapRadius", 10),
            reveal_by_height: general.read_bool("RevealByHeight", true),
            ally_reveal,
            allies_allowed,
            ally_change_allowed,
            comp_easy_bonus: defaults.comp_easy_bonus,
            paranoid,

            tunnel_speed: SimFixed::saturating_from_num(
                general.read_double("TunnelSpeed", 1.0) as f32
            ),
            flight_level: general.read_int("FlightLevel", 500),
            attacking_aircraft_sight_range: general.read_int(
                "AttackingAircraftSightRange",
                defaults.attacking_aircraft_sight_range,
            ),
            display_cruise_height,
            jumpjet_smooth_facing,
            jumpjet_land_nearby,
            ai_nearest_enemy,
            npatch_enabled,

            hover_height: general.read_int("HoverHeight", defaults.hover_height),
            hover_bob: general.read_double_bits("HoverBob", defaults.hover_bob),
            hover_boost: general.read_double_bits("HoverBoost", defaults.hover_boost),
            hover_acceleration: general
                .read_double_bits("HoverAcceleration", defaults.hover_acceleration),
            hover_brake: general.read_double_bits("HoverBrake", defaults.hover_brake),
            hover_dampen: general.read_double_bits("HoverDampen", defaults.hover_dampen),
            paradrop_radius: general.read_int("ParadropRadius", 1024),
            parachute_shp: defaults.parachute_shp.clone(),

            vehicle_parachute: defaults.vehicle_parachute.clone(),
            amer_paradrop: ParadropList::read_counts(general, "AmerParaDropNum"),
            ally_paradrop: ParadropList::read_counts(general, "AllyParaDropNum"),
            sov_paradrop: ParadropList::read_counts(general, "SovParaDropNum"),
            yuri_paradrop: ParadropList::read_counts(general, "YuriParaDropNum"),

            anim_to_infantry: Vec::new(),
            base_unit_types: defaults.base_unit_types.clone(),
            multiplayer_ai_cm: general
                .read_int_list("MultiplayerAICM")
                .unwrap_or(defaults.multiplayer_ai_cm),

            ai_hate_delays: defaults.ai_hate_delays,
            pad_aircraft_types: defaults.pad_aircraft_types.clone(),
            separate_aircraft: general.read_bool("SeparateAircraft", defaults.separate_aircraft),

            drop_zone_anim: defaults.drop_zone_anim,
            drop_zone_radius: defaults.drop_zone_radius,
            growth_rate_minutes: general.read_double("GrowthRate", 2.0) as f32,

            attack_cursor_on_disguise: defaults.attack_cursor_on_disguise,
            allow_shrouded_subterannean_moves: defaults.allow_shrouded_subterannean_moves,

            default_mirage_disguises: Vec::new(),
            infantry_disguises: Default::default(),
            secret_lab_choices: Default::default(),

            infantry_blink_disguise_time: general.read_int("InfantryBlinkDisguiseTime", 0),
            tree_targeting: combat_damage.read_bool("TreeTargeting", false),

            tree_strength: defaults.tree_strength,
            condition_yellow: condition_yellow_native,
            condition_red: condition_red_native,
            cloaking_stages: general.read_int("CloakingStages", 9),
            cloak_delay_frames: (general.read_double("CloakDelay", 0.0) * 900.0)
                .trunc()
                .clamp(i32::MIN as f64, i32::MAX as f64) as i32,

            cloak_sound: audio_visual
                .read_name("CloakSound", 0x80)
                .map(str::to_owned),
            ares_decloak_sound: None,

            leave_bio_reactor_sound: None,
            enter_bio_reactor_sound: None,
            enter_grinder_sound: None,

            upgrade_veteran_sound: None,
            upgrade_elite_sound: None,
            slaves_free_sound: audio_visual
                .read_name("SlavesFreeSound", 0x80)
                .map(str::to_owned),
            crate_money_sound: audio_visual
                .read_name("CrateMoneySound", 0x80)
                .map(str::to_owned),
            crate_reveal_sound: audio_visual
                .read_name("CrateRevealSound", 0x80)
                .map(str::to_owned),
            crate_fire_sound: audio_visual
                .read_name("CrateFireSound", 0x80)
                .map(str::to_owned),
            crate_armour_sound: audio_visual
                .read_name("CrateArmourSound", 0x80)
                .map(str::to_owned),
            crate_speed_sound: audio_visual
                .read_name("CrateSpeedSound", 0x80)
                .map(str::to_owned),
            crate_unit_sound: audio_visual
                .read_name("CrateUnitSound", 0x80)
                .map(str::to_owned),
            crate_promote_sound: audio_visual
                .read_name("CratePromoteSound", 0x80)
                .map(str::to_owned),
            talk_bubble_time: defaults.talk_bubble_time,
            elite_flash_timer: audio_visual.read_int("EliteFlashTimer", defaults.elite_flash_timer),
            idle_action_frequency: audio_visual
                .read_double("IdleActionFrequency", defaults.idle_action_frequency),
            airstrike_abort_sound: None,
            airstrike_attack_voice: None,
            gate_sounds: [None, None],
            building_garrisoned_sound: audio_visual
                .read_name("BuildingGarrisonedSound", 0x80)
                .map(str::to_owned),
            building_abandoned_sound: None,
            sell_sound: audio_visual.read_name("SellSound", 0x80).map(str::to_owned),
            base_under_attack_sound: audio_visual
                .read_name("BaseUnderAttackSound", 0x80)
                .map(str::to_owned),
            building_die_sound: audio_visual
                .read_name("BuildingDieSound", 0x80)
                .map(str::to_owned),
            building_damage_sound: None,
            create_unit_sound: None,
            create_infantry_sound: None,
            create_aircraft_sound: None,
            disk_laser_charge_up: None,

            lightning_sounds: audio_visual
                .read_list("LightningSounds", 0x80)
                .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
                .unwrap_or_default(),
            credit_ticks: audio_visual
                .read_list("CreditTicks", 0x80)
                .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
                .unwrap_or_default(),
            storm_sound: audio_visual
                .read_name("StormSound", 0x80)
                .map(str::to_owned),

            lightning_print_text: general.read_bool("LightningPrintText", true),
            dig_sound: audio_visual.read_name("DigSound", 0x80).map(str::to_owned),

            dig_anim: None,
            webbed_infantry: None,
            nuke_take_off: defaults.nuke_take_off.clone(),
            ai_super_defense_probability: general
                .read_int_list("AISuperDefenseProbability")
                .unwrap_or_default(),
            ai_super_defense_distance: general.read_range("AISuperDefenseDistance", 10),
            ai_super_defense_frames: general
                .read_int("AISuperDefenseFrames", defaults.ai_super_defense_frames),
            ai_ion_cannon_values: AiIonCannonValues::read(general),
            psychic_dominator_activate_sound: audio_visual
                .read_name("PsychicDominatorActivateSound", 0x80)
                .map(str::to_owned),
            genetic_mutator_activate_sound: audio_visual
                .read_name("GeneticMutatorActivateSound", 0x80)
                .map(str::to_owned),
            psychic_reveal_activate_sound,

            spy_plane_camera: None,
            spy_plane_camera_frames: audio_visual
                .read_int("SpyPlaneCameraFrames", defaults.spy_plane_camera_frames),
            chute_sound: audio_visual
                .read_name("ChuteSound", 0x80)
                .map(str::to_owned),
            bunker_walls_down_sound: audio_visual
                .read_name("BunkerWallsDownSound", 0x80)
                .map(str::to_owned),
            bunker_walls_up_sound: audio_visual
                .read_name("BunkerWallsUpSound", 0x80)
                .map(str::to_owned),
            gui_main_button_sound: audio_visual
                .read_name("GUIMainButtonSound", 0x80)
                .map(str::to_owned),
            gui_move_in_sound: audio_visual
                .read_name("GUIMoveInSound", 0x80)
                .map(str::to_owned),
            gui_move_out_sound: audio_visual
                .read_name("GUIMoveOutSound", 0x80)
                .map(str::to_owned),
            shell_button_slide_sound: audio_visual
                .read_name("ShellButtonSlideSound", 0x80)
                .map(str::to_owned),

            generic_click_sound: None,

            guard_sound: None,
            stop_sound: None,
            radar_on: None,
            radar_off: None,
            movie_on: None,
            movie_off: None,
            spy_sat_activation_sound: None,
            spy_sat_deactivation_sound: None,
            start_planning_mode_sound: None,
            end_planning_mode_sound: None,
            add_planning_mode_command_sound: None,
            place_beacon_sound: None,
            scatter_sound: None,
            scold_sound: None,
            generic_beep_sound: audio_visual
                .read_name("GenericBeep", 0x80)
                .map(str::to_owned),
            gui_checkbox_sound: audio_visual
                .read_name("GUICheckboxSound", 0x80)
                .map(str::to_owned),
            ore_twinkle: defaults.ore_twinkle.clone(),
            ore_twinkle_chance: audio_visual
                .read_int("OreTwinkleChance", defaults.ore_twinkle_chance),

            gui_build_sound: None,
            building_slam: None,
            gui_tab_sound: None,

            voice_ifv_repair: None,
            incoming_message_sound: None,
            message_char_typed_sound: None,
            system_error_sound: None,
            options_changed_sound: None,
            player_left_sound: None,
            player_joined_sound: None,
            game_forming_sound: None,
            game_closed_sound: None,
            message_delay_minutes,

            shroud_grow: defaults.shroud_grow,
            shroud_rate: defaults.shroud_rate,
            fog_rate: defaults.fog_rate,
            speak_delay_minutes: audio_visual.read_double("SpeakDelay", 0.0),
            gui_combo_open_sound: audio_visual
                .read_name("GUIComboOpenSound", 0x80)
                .map(str::to_owned),
            gui_combo_close_sound: audio_visual
                .read_name("GUIComboCloseSound", 0x80)
                .map(str::to_owned),

            gui_open_sound: None,
            gui_close_sound: None,

            direct_rocking_coefficient: SimFixed::saturating_from_num(
                audio_visual.read_float("DirectRockingCoefficient", 1.5),
            ),
            fallback_coefficient: SimFixed::saturating_from_num(
                audio_visual.read_float("FallBackCoefficient", 0.1),
            ),

            chrono_in_sound: audio_visual
                .read_name("ChronoInSound", 0x80)
                .map(str::to_owned),
            chrono_out_sound: audio_visual
                .read_name("ChronoOutSound", 0x80)
                .map(str::to_owned),
            time_warp_out_sound: None,
            time_warp_in_sound: None,
            cheer_sound: None,
            impact_water_sound: audio_visual
                .read_name("ImpactWaterSound", 0x80)
                .map(str::to_owned),
            impact_land_sound: audio_visual
                .read_name("ImpactLandSound", 0x80)
                .map(str::to_owned),

            sinking_sound: None,
            score_anim_sound: None,
            construction_sound: None,
            building_repaired_sound: None,
            bomb_ticking_sound,
            bomb_attach_sound,
            warp_in: defaults.warp_in.clone(),
            warp_out: defaults.warp_out.clone(),
            warp_away: defaults.warp_away.clone(),
            chrono_sparkle1: defaults.chrono_sparkle1.clone(),
            wake: defaults.wake.clone(),
            move_flash: defaults.move_flash.clone(),
            behind: defaults.behind,
            infantry_death_anims,
            damage_delay_minutes: general.read_double("DamageDelay", 1.0) as f32,
            spy_power_blackout: general.read_int("SpyPowerBlackout", defaults.spy_power_blackout),
            spy_money_steal_percent: general
                .read_double_to_float("SpyMoneyStealPercent", defaults.spy_money_steal_percent),
            damage_fire_types: defaults.damage_fire_types.clone(),
            on_fire: defaults.on_fire.clone(),
            barrel_particle: defaults.barrel_particle.clone(),
            barrel_explode: defaults.barrel_explode.clone(),
            barrel_debris: defaults.barrel_debris.clone(),
            tiberium_short_scan: general.read_range("TiberiumShortScan", 0x600),
            tiberium_long_scan: general.read_range("TiberiumLongScan", 0x2000),
            buildup_time: general.read_double("BuildupTime", f64::from_bits(0x3FA9_9999_9999_999A)),
            slave_miner_short_scan: general.read_range("SlaveMinerShortScan", 0x500),
            slave_miner_slave_scan: general.read_range("SlaveMinerSlaveScan", 0x1000),

            drain_money_frame_delay: defaults.drain_money_frame_delay,
            drain_money_amount: defaults.drain_money_amount,
            slave_miner_long_scan: general.read_range("SlaveMinerLongScan", 0x5000),
            slave_miner_scan_correction: general.read_range("SlaveMinerScanCorrection", 0x300),
            slave_miner_kick_frame_delay: general.read_int("SlaveMinerKickFrameDelay", 0x7FFF_FFFF),
            maximum_queued_objects: general.read_int("MaximumQueuedObjects", 5),
            building_production_queue: general.read_bool("BuildingProductionQueue", false),
            #[cfg(feature = "phobos")]
            building_type_selectable: crate::rules::ares_switch::ares_way()
                && general.read_bool("BuildingTypeSelectable", false),
            ai_fire_sale: phobos_read(|| general.read_bool("AIFireSale", true)),
            ai_fire_sale_delay: phobos_read(|| general.read_int("AIFireSaleDelay", 0)),
            ai_all_to_hunt: phobos_read(|| general.read_bool("AIAllToHunt", true)),
            gather_when_mcv_deploy: phobos_read(|| general.read_bool("GatherWhenMCVDeploy", true)),
            art_image_swap: phobos_read(|| general.read_bool("ArtImageSwap", false)),
            harvester_too_far_distance: general.read_int("HarvesterTooFarDistance", 5),
            approach_target_reset_multiplier: general.read_int("ApproachTargetResetMultiplier", 1),
            chrono_harv_too_far_distance: general.read_int("ChronoHarvTooFarDistance", 50),
            harvester_load_rate: general.read_int("HarvesterLoadRate", 2),
            harvester_dump_frames: {

                let rate = general.read_double("HarvesterDumpRate", 0.016);
                (rate * 900.0).clamp(0.0, u16::MAX as f64).ceil() as u16
            },
            chrono_delay: general.read_int("ChronoDelay", 60),
            chrono_reinf_delay: general.read_int("ChronoReinfDelay", 180),
            chrono_distance_factor: general.read_int("ChronoDistanceFactor", 48),
            chrono_trigger: general.read_bool("ChronoTrigger", true),
            chrono_minimum_delay: general.read_int("ChronoMinimumDelay", 16),
            chrono_range_minimum: general.read_int("ChronoRangeMinimum", 0),
            purifier_bonus: general.read_double_to_float("PurifierBonus", defaults.purifier_bonus),

            ai_virtual_purifiers: general
                .read_int_list("AIVirtualPurifiers")
                .and_then(|values| values.get(..3)?.try_into().ok())
                .unwrap_or([4, 2, 0]),
            disabled_disguise_detection_percent: general
                .read_int_list("DisabledDisguiseDetectionPercent")
                .unwrap_or_else(|| defaults.disabled_disguise_detection_percent.clone()),
            allied_crew: defaults.allied_crew.clone(),
            soviet_crew: defaults.soviet_crew.clone(),
            third_crew: defaults.third_crew.clone(),
            technician: defaults.technician.clone(),
            engineer_infantry: defaults.engineer_infantry.clone(),
            engineer_capture_level: general
                .read_double_to_float("EngineerCaptureLevel", defaults.engineer_capture_level),
            crew_escape: crate::util::native_x87::NativeF64Bits::from_bits(
                general
                    .read_double("CrewEscape", f64::from_bits(defaults.crew_escape.bits()))
                    .to_bits(),
            ),
            refund_percent: crate::util::native_x87::NativeF64Bits::from_bits(
                general
                    .read_double(
                        "RefundPercent",
                        f64::from_bits(defaults.refund_percent.bits()),
                    )
                    .to_bits(),
            ),

            ship_sinking_weight: SimFixed::saturating_from_num(
                general.read_double("ShipSinkingWeight", defaults.ship_sinking_weight.to_num())
                    as f32,
            ),
            tracked_uphill: general.read_double_bits("TrackedUphill", defaults.tracked_uphill),
            tracked_downhill: general
                .read_double_bits("TrackedDownhill", defaults.tracked_downhill),
            wheeled_uphill: general.read_double_bits("WheeledUphill", defaults.wheeled_uphill),
            wheeled_downhill: general
                .read_double_bits("WheeledDownhill", defaults.wheeled_downhill),
            extra_unit_light,
            extra_infantry_light,
            extra_aircraft_light,
            close_enough: general.read_range("CloseEnough", defaults.close_enough),
            stray: general.read_range("Stray", defaults.stray),
            relaxed_stray: general.read_range("RelaxedStray", defaults.relaxed_stray),
            guard_mode_stray: general.read_range("GuardModeStray", defaults.guard_mode_stray),

            repair_percent: general.read_double("RepairPercent", defaults.repair_percent),
            #[cfg(feature = "phobos")]
            prone_speed_crawls: general
                .read_phobos_double("ProneSpeed.Crawls", defaults.prone_speed_crawls),
            #[cfg(feature = "phobos")]
            prone_speed_no_crawls: general
                .read_phobos_double("ProneSpeed.NoCrawls", defaults.prone_speed_no_crawls),
            repair_step: general.read_int("RepairStep", defaults.repair_step),
            unit_repair_rate: defaults.unit_repair_rate,
            charge_to_drain_ratio: defaults.charge_to_drain_ratio,
            infantry_repair_step: defaults.infantry_repair_step,
            infantry_repair_rate: defaults.infantry_repair_rate,
            reload_rate: general.read_double("ReloadRate", defaults.reload_rate),

            tiberium_heal_minutes: if crate::rules::ares_switch::ares_way() {
                general.read_double("TiberiumHeal", defaults.tiberium_heal_minutes)
            } else {
                defaults.tiberium_heal_minutes
            },
            tiberium_transmogrify: if crate::rules::ares_switch::ares_way() {
                general.read_int("TiberiumTransmogrify", defaults.tiberium_transmogrify)
            } else {
                defaults.tiberium_transmogrify
            },

            small_visceroid: None,
            large_visceroid: None,
            path_delay,
            blockage_path_delay_ticks,
            power_surplus,
            enable_power_surplus,
            power_surplus_scale_to_drain_amount,

            ai_auto_deploy_frame_delay: general
                .read_int_list("AIAutoDeployFrameDelay")
                .unwrap_or_default(),
            #[cfg(feature = "phobos")]
            infantry_auto_deploy: general.read_bool("InfantryAutoDeploy", false),
            #[cfg(feature = "phobos")]
            allow_damage_on_self: general.read_bool("AllowDamageOnSelf", false),
            #[cfg(feature = "phobos")]
            decloak_damaged_targets: general.read_bool("DecloakDamagedTargets", true),
            #[cfg(feature = "phobos")]
            rof_random_delay: crate::rules::ares_switch::not_ares_read(|| {
                combat_damage.read_ares_partial_int_pair(
                    "ROF.RandomDelay",
                    crate::rules::ini_value::PartialIntPair {
                        low: 0,
                        high: 2,
                        values: 2,
                    },
                )
            }),

            ai_force_prediction_fudge: if crate::rules::ares_switch::ares_way() {
                crate::rules::ares_switch::not_ares_read(|| {
                    ai.read_ares_int_list("AIForcePredictionFudge")
                })
            } else {
                ai.read_int_list("AIForcePredictionFudge")
            }
            .unwrap_or_default(),
            ai_pick_wall_defense_percent: general
                .read_int_list("AIPickWallDefensePercent")
                .unwrap_or_default(),

            player_scatter: combat_damage.read_bool("PlayerScatter", defaults.player_scatter),
            player_return_fire: combat_damage
                .read_bool("PlayerReturnFire", defaults.player_return_fire),
            iq_scatter: iq.read_int("Scatter", defaults.iq_scatter),
            max_iq_levels: iq.read_int("MaxIQLevels", defaults.max_iq_levels),
            iq_production,
            iq_harvester,
            iq_super_weapons,
            iq_guard_area: iq.read_int("GuardArea", defaults.iq_guard_area),
            iq_repair_sell: iq.read_int("RepairSell", defaults.iq_repair_sell),
            iq_auto_crush: iq.read_int("AutoCrush", defaults.iq_auto_crush),
            iq_sell_back: iq.read_int("SellBack", defaults.iq_sell_back),
            credit_reserve: ai.read_int("CreditReserve", defaults.credit_reserve),
            cliff_back_impassability: read_cliff_back_impassability(Some(general)),
            lightning_storm_duration: general
                .read_int("LightningStormDuration", defaults.lightning_storm_duration),
            lightning_damage: general.read_int("LightningDamage", defaults.lightning_damage),
            lightning_deferment: general
                .read_int("LightningDeferment", defaults.lightning_deferment),
            lightning_hit_delay: general
                .read_int("LightningHitDelay", defaults.lightning_hit_delay),
            lightning_scatter_delay: general
                .read_int("LightningScatterDelay", defaults.lightning_scatter_delay),
            lightning_cell_spread: general
                .read_int("LightningCellSpread", defaults.lightning_cell_spread),
            lightning_separation: general
                .read_int("LightningSeparation", defaults.lightning_separation),

            #[cfg(feature = "phobos")]
            timer_blink_color_scheme: defaults.timer_blink_color_scheme,
            ambient_change_rate_nonzero: defaults.ambient_change_rate_nonzero,
            ambient_change_interval_frames: defaults.ambient_change_interval_frames,
            ambient_change_step: defaults.ambient_change_step,
            iron_curtain_duration: combat_damage.read_int("IronCurtainDuration", 0),
            iron_curtain_invoke_anim: defaults.iron_curtain_invoke_anim.clone(),
            chrono_placement_anim: defaults.chrono_placement_anim.clone(),
            chrono_blast_anim: defaults.chrono_blast_anim.clone(),
            chrono_blast_dest_anim: defaults.chrono_blast_dest_anim.clone(),
            dominator_warhead: defaults.dominator_warhead.clone(),
            dominator_first_anim: defaults.dominator_first_anim.clone(),
            dominator_second_anim: defaults.dominator_second_anim.clone(),
            dominator_fire_at_percentage: general.read_int("DominatorFireAtPercentage", 50),
            dominator_capture_range: general.read_int("DominatorCaptureRange", 2),
            dominator_damage: general.read_int("DominatorDamage", 50),

            ion_blast_anim: defaults.ion_blast_anim.clone(),
            ion_beam_anim: defaults.ion_beam_anim.clone(),
            ion_cannon_damage: defaults.ion_cannon_damage,
            spotlight: defaults.spotlight,
            force_shield_radius: general.read_int("ForceShieldRadius", 10),
            force_shield_duration: general.read_int("ForceShieldDuration", 400),
            force_shield_blackout_duration: general.read_int("ForceShieldBlackoutDuration", 800),
            force_shield_fade_sound_time: general.read_int("ForceShieldPlayFadeSoundTime", 50),
            force_shield_invoke_anim: defaults.force_shield_invoke_anim.clone(),
            psychic_reveal_radius,

            mutate_warhead: String::new(),
            mutate_explosion_warhead: String::new(),
            empulse_warhead: None,
            mutate_explosion: general.read_bool("MutateExplosion", false),

            metallic_debris: Vec::new(),
            weather_con_clouds: Vec::new(),
            weather_con_bolts: Vec::new(),

            detail: defaults.detail,
            difficulty_rows: defaults.difficulty_rows,
            patrol_scan_minutes: defaults.patrol_scan_minutes,
            gravity: defaults.gravity,
            wind_direction: defaults.wind_direction,
            missile_rot_var: defaults.missile_rot_var,
            safety_altitude: defaults.safety_altitude,
            line_trail_color_override: defaults.line_trail_color_override,
            chrono_beam_color: defaults.chrono_beam_color,
            force_shield_color: defaults.force_shield_color,
            laser_target_color: defaults.laser_target_color,
            #[cfg(feature = "phobos")]
            airstrike_line_color,
            #[cfg(feature = "phobos")]
            airstrike_line_z_adjust,
            iron_curtain_color: defaults.iron_curtain_color,
            berserk_color: defaults.berserk_color,
            parachute_max_fall_rate: defaults.parachute_max_fall_rate,
            no_parachute_max_fall_rate: defaults.no_parachute_max_fall_rate,
            maximum_cheer_rate: defaults.maximum_cheer_rate,
            allied_survivor_divisor: defaults.allied_survivor_divisor,
            soviet_survivor_divisor: defaults.soviet_survivor_divisor,
            third_survivor_divisor: defaults.third_survivor_divisor,
            prism_type: defaults.prism_type,
            prerequisite_proc_alternate: defaults.prerequisite_proc_alternate,
            prism_support: defaults.prism_support,
            building_types: defaults.building_types,
            lightning_warhead: defaults.lightning_warhead,
            weather_con_bolt_explosion: defaults.weather_con_bolt_explosion,
            weapon_nullify_anim: defaults.weapon_nullify_anim,

            #[cfg(feature = "phobos")]
            missing_cameo: defaults.missing_cameo.clone(),
        }
    }
}
