use glam::IVec3;

use crate::rules::ini_parser::IniSection;
use crate::rules::ini_parser::ini_value::TechnoTypeCategory;
use crate::rules::jumpjet_params::JumpjetParams;
use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::rules::terrain_rules::LandType;
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::NativeF64Bits;

#[cfg(feature = "phobos")]
use super::PhobosOreGathering;
use super::{AbilityFlags, BarrelVoxelOffsets, BuildCategory, BuildingHiddenOccupancyProfile};
use super::{DEBRIS_LIMIT, DEFAULT_LEPTON_MIND_CONTROL_OFFSET, DEFAULT_TECH_LEVEL, HouseMasks};
use super::{InfantryPips, ObjectCategory, ObjectType};
use super::{
    PipScale, SLAVES_NUMBER_LIMIT, SPAWNS_NUMBER_LIMIT, TargetZoneScanType, VhpScan,
    WEAPON_SLOT_COUNT,
};

const TECHNOTYPE_DEGREES_TO_RADIANS: f64 = f64::from_bits(0x3f91_df46_a252_9d39);

fn native_minutes_to_ticks(value: f64) -> u32 {

    use crate::util::native_x87::{MaskedX87Chop53, NativeF64Bits};
    MaskedX87Chop53::ftol_i32_low_masked(MaskedX87Chop53::load_f64(NativeF64Bits::from_bits(
        (value * 900.0).to_bits(),
    ))) as u32
}

impl ObjectType {

    pub fn from_ini_section(id: &str, section: &IniSection, category: ObjectCategory) -> Self {
        let armor = section.read_string("Armor", "none", 0x80);

        let (hospital, armory, gdi_barracks, nod_barracks, yuri_barracks) =
            if category == ObjectCategory::Building {
                (
                    section.read_bool("Hospital", false),
                    section.read_bool("Armory", false),
                    section.read_bool("GDIBarracks", false),
                    section.read_bool("NODBarracks", false),
                    section.read_bool("YuriBarracks", false),
                )
            } else {
                (false, false, false, false, false)
            };

        let present_range = |key: &str| {
            section
                .is_present(key)
                .then(|| SimFixed::from_bits(section.read_range(key, 0) << 8))
        };

        let ares_way = crate::rules::ares_switch::ares_way();
        let house_list_capacity = if ares_way { 0x800 } else { 0x80 };
        let owner: Vec<String> = section
            .read_list("Owner", house_list_capacity)
            .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
            .unwrap_or_default();

        let required_tokens = section.read_list("RequiredHouses", house_list_capacity);
        let required_houses_explicitly_empty = required_tokens.as_ref().is_some_and(Vec::is_empty);
        let required_houses: Vec<String> = required_tokens
            .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
            .unwrap_or_default();

        let forbidden_houses: Vec<String> = section
            .read_list("ForbiddenHouses", house_list_capacity)
            .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
            .unwrap_or_default();

        let veteran_abilities = AbilityFlags::parse(
            section.read_list("VeteranAbilities", 0x80),
            AbilityFlags::default(),
        );
        let elite_abilities = AbilityFlags::parse(
            section.read_list("EliteAbilities", 0x80),
            AbilityFlags::default(),
        );

        #[cfg(feature = "phobos")]
        let mut phobos_abilities = crate::rules::phobos_crit::PhobosAbilityFlags::default();
        #[cfg(feature = "phobos")]
        phobos_abilities.read_pass(section);

        let max_debris = section.read_int("MaxDebris", 0).min(DEBRIS_LIMIT);
        let min_debris = section.read_int("MinDebris", 0).clamp(0, DEBRIS_LIMIT);
        let max_debris = max_debris.max(min_debris);

        Self {
            id: id.to_string(),
            alpha_image: section.read_object_alpha_image(""),
            category,
            techno_category: section.read_techno_type_category(TechnoTypeCategory::Unknown),

            target_coord_offset: [0; 3],
            half_damage_smoke_location1: [0; 3],
            half_damage_smoke_location2: [0; 3],
            name: section.read_name("Name", 0x31).map(str::to_owned),
            ui_name: section.read_name("UIName", 0x20).map(str::to_owned),
            cost: section.read_int("Cost", 0),
            soylent: section.read_int("Soylent", 0),
            points: section.read_int("Points", 0),
            factory_plant: section.read_bool("FactoryPlant", false),
            cost_bonuses: [
                "InfantryCostBonus",
                "UnitsCostBonus",
                "AircraftCostBonus",
                "BuildingsCostBonus",
                "DefensesCostBonus",
            ]
            .map(|key| {
                section.read_double_to_float(key, crate::util::native_x87::NativeF32Bits::ONE)
            }),

            explosion_anims: Vec::new(),
            destroy_anims: Vec::new(),
            trainable: section.read_bool("Trainable", category != ObjectCategory::Building),
            burst_delays: std::array::from_fn(|index| {
                if category == ObjectCategory::Vehicle {
                    section.read_int(&format!("BurstDelay{index}"), -1)
                } else {
                    -1
                }
            }),

            dead_bodies: Vec::new(),
            not_human: category == ObjectCategory::Infantry && section.read_bool("NotHuman", false),
            strength: section.read_int("Strength", 0),
            dont_score: section.read_bool("DontScore", false),
            nominal: section.read_bool("Nominal", false),
            special_threat_value: section.read_double("SpecialThreatValue", 0.0),
            threat_posed: section.read_int("ThreatPosed", 0),
            leadership_rating: section.read_int("LeadershipRating", 5),
            threat_coefficients: Default::default(),
            threat_avoidance_coefficient: section.read_double_bits(
                "ThreatAvoidanceCoefficient",
                crate::util::native_x87::NativeF64Bits::POSITIVE_ZERO,
            ),
            armor_id: crate::rules::armor::armor_index(&armor),
            armor,
            #[cfg(feature = "phobos")]
            shield_type: section
                .read_name("ShieldType", 0x80)
                .filter(|name| {
                    !name.is_empty()
                        && !name.eq_ignore_ascii_case("none")
                        && !name.eq_ignore_ascii_case("<none>")
                })
                .map(str::to_owned),
            #[cfg(feature = "phobos")]
            digital_display_types: section
                .read_list("DigitalDisplayTypes", 0x100)
                .map(|tokens| {
                    tokens
                        .into_iter()
                        .map(|token| token.trim().to_owned())
                        .collect()
                })
                .unwrap_or_default(),
            #[cfg(feature = "phobos")]
            attach_effect_attach_types: section
                .read_list("AttachEffect.AttachTypes", 0x800)
                .map(|tokens| {
                    tokens
                        .into_iter()
                        .map(|token| token.trim().to_owned())
                        .collect()
                })
                .unwrap_or_default(),
            #[cfg(feature = "phobos")]
            attach_effect_duration_overrides: section
                .read_int_list("AttachEffect.DurationOverrides")
                .unwrap_or_default(),
            #[cfg(feature = "phobos")]
            attach_effect_delays: section
                .read_int_list("AttachEffect.Delays")
                .unwrap_or_default(),
            #[cfg(feature = "phobos")]
            attach_effect_initial_delays: section
                .read_int_list("AttachEffect.InitialDelays")
                .unwrap_or_default(),
            #[cfg(feature = "phobos")]
            attach_effect_recreation_delays: section
                .read_int_list("AttachEffect.RecreationDelays")
                .unwrap_or_default(),
            #[cfg(feature = "phobos")]
            digital_display_disable: section.read_bool("DigitalDisplay.Disable", false),
            #[cfg(feature = "phobos")]
            digital_display_health_fake_at_disguise: section
                .read_phobos_nullable_bool("DigitalDisplay.Health.FakeAtDisguise", None),
            #[cfg(feature = "phobos")]
            open_topped_use_transport_range_modifiers: section
                .read_phobos_nullable_bool("OpenTopped.UseTransportRangeModifiers", None),
            #[cfg(feature = "phobos")]
            placement_preview: category == ObjectCategory::Building
                && section.read_bool("PlacementPreview", true),
            #[cfg(feature = "phobos")]
            placement_preview_shape: if category == ObjectCategory::Building {
                section
                    .read_name("PlacementPreview.Shape", 0x100)
                    .map(str::to_owned)
            } else {
                None
            },
            #[cfg(feature = "phobos")]
            placement_preview_shape_frame: if category == ObjectCategory::Building {
                section.read_phobos_nullable_int("PlacementPreview.ShapeFrame", None)
            } else {
                None
            },
            #[cfg(feature = "phobos")]
            placement_preview_offset: if category == ObjectCategory::Building {
                section.read_coord3("PlacementPreview.Offset", [0, -15, 1])
            } else {
                [0, -15, 1]
            },
            #[cfg(feature = "phobos")]
            placement_preview_remap: category != ObjectCategory::Building
                || section.read_bool("PlacementPreview.Remap", true),
            #[cfg(feature = "phobos")]
            placement_preview_palette: if category == ObjectCategory::Building {
                section
                    .read_name("PlacementPreview.Palette", 0x100)
                    .map(str::to_owned)
            } else {
                None
            },
            #[cfg(feature = "phobos")]
            placement_preview_translucency: if category == ObjectCategory::Building {
                section
                    .read_phobos_nullable_int("PlacementPreview.Translucency", None)
                    .map(crate::rules::phobos_placement_preview::Translucency::from_int)
            } else {
                None
            },
            speed: section.read_techno_speed("Speed", 0),

            walk_rate: section.read_int("WalkRate", 1),
            idle_rate: section.read_int("IdleRate", 0),

            weight: SimFixed::saturating_from_num(section.read_double("Weight", 1.0) as f32),
            accel_factor: section.read_double_bits(
                "AccelerationFactor",
                NativeF64Bits::from_bits(0x3f9e_b851_eb85_1eb8),
            ),
            decel_factor: section.read_double_bits(
                "DeaccelerationFactor",
                NativeF64Bits::from_bits(0x3f60_624d_d2f1_a9fc),
            ),
            accelerates: section.read_bool("Accelerates", true),
            passive: category == ObjectCategory::Vehicle && section.read_bool("Passive", false),
            is_train: section.read_bool("IsTrain", false),
            slowdown_distance: section.read_int("SlowdownDistance", 500),
            flight_level: section.read_int("FlightLevel", -1),
            is_dropship: section.read_bool("IsDropship", false),

            #[cfg(feature = "phobos")]
            prone_speed: if category == ObjectCategory::Infantry {
                section.read_phobos_nullable_double("ProneSpeed", None)
            } else {
                None
            },

            #[cfg(feature = "phobos")]
            fly_no_wobbles: if category == ObjectCategory::Aircraft {
                section.read_phobos_nullable_bool("FlyNoWobbles", None)
            } else {
                None
            },
            #[cfg(feature = "phobos")]
            laser_target_color: section.read_phobos_nullable_int("LaserTargetColor", None),
            #[cfg(feature = "phobos")]
            airstrike_line_color: section.read_phobos_nullable_color("AirstrikeLineColor", None),
            voxel_shadow_index: 0,
            pitch_speed: section.read_double_bits(
                "PitchSpeed",
                NativeF64Bits::from_bits(0x3fd0_0000_0000_0000),
            ),

            roll_angle: NativeF64Bits::from_bits(
                section
                    .read_double_with(
                        "RollAngle",
                        f64::from_bits(0x3fe0_c152_382d_7365),
                        |current, degrees| {
                            if degrees == -1.0 {
                                current
                            } else {
                                degrees * TECHNOTYPE_DEGREES_TO_RADIANS
                            }
                        },
                    )
                    .to_bits(),
            ),

            pitch_angle: section.read_double_with(
                "PitchAngle",
                SimFixed::from_num(20.0_f32 * (std::f32::consts::PI / 180.0)),
                |current, degrees| {
                    if degrees == -1.0 {
                        current
                    } else {
                        SimFixed::saturating_from_num(
                            (degrees as f32) * (std::f32::consts::PI / 180.0),
                        )
                    }
                },
            ),
            aux_sound1: section
                .read_name("AuxSound1", 0x80)
                .map(str::to_owned)
                .filter(|s| !s.is_empty()),
            aux_sound2: section
                .read_name("AuxSound2", 0x80)
                .map(str::to_owned)
                .filter(|s| !s.is_empty()),
            sight: section.read_int("Sight", 0),

            tech_level: DEFAULT_TECH_LEVEL,
            build_time_multiplier: section.read_double_to_float(
                "BuildTimeMultiplier",
                crate::util::native_x87::NativeF32Bits::ONE,
            ),
            owner,

            double_owned: section.read_bool("DoubleOwned", false),
            required_houses,
            required_houses_explicitly_empty,
            house_masks: HouseMasks::default(),
            forbidden_houses,

            ai_base_planning_side: section.read_int("AIBasePlanningSide", -1),

            ai_build_this: section.read_bool("AIBuildThis", false),
            allowed_to_start_in_multiplayer: section.read_bool("AllowedToStartInMultiplayer", true),
            prerequisite: Vec::new(),
            prerequisite_override: Vec::new(),

            build_limit: section.read_int("BuildLimit", i32::MAX),
            aibuild_limit: crate::rules::npatch_switch::npatch_read(|| {
                section.read_int("AIBuildLimit", i32::MAX)
            }),
            forbid_parallel_ai_queues: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("ForbidParallelAIQueues", false)
            }),

            target_zone_scan_type: crate::rules::phobos_switch::phobos_read(|| {
                TargetZoneScanType::read_ini(section)
            }),
            ai_planning_count: crate::rules::npatch_switch::npatch_read(|| {
                building_int(section, category, "AIPlanningCount") & 0xFF
            }),
            requires_stolen_allied_tech: section.read_bool("RequiresStolenAlliedTech", false),
            requires_stolen_soviet_tech: section.read_bool("RequiresStolenSovietTech", false),
            requires_stolen_third_tech: section.read_bool("RequiresStolenThirdTech", false),

            image: id.to_owned(),
            shp_image_loads: Vec::new(),
            voxel_image_load: None,
            voxel_model_slots: Default::default(),
            power: section.read_int("Power", 0),

            extra_power: Default::default(),

            foundation: crate::rules::foundation::Foundation::default(),
            pixel_selection_bracket_delta: section.read_int("PixelSelectionBracketDelta", 0),

            #[cfg(feature = "phobos")]
            phobos_insignia: crate::rules::insignia_type::PhobosInsignia::default(),
            ares_insignia: crate::rules::insignia_type::AresInsignia::default(),
            #[cfg(feature = "phobos")]
            phobos_passengers_by_size: crate::rules::ares_switch::not_ares_read(|| {
                section.read_ares_bool("Passengers.BySize", true)
            }),
            #[cfg(feature = "phobos")]
            phobos_invulnerability:
                crate::rules::invulnerability_rules::PhobosInvulnerability::parse(section),

            lepton_mind_control_offset: DEFAULT_LEPTON_MIND_CONTROL_OFFSET,
            build_cat: section
                .read_name("BuildCat", 0x20)
                .and_then(BuildCategory::from_ini),
            adjacent: section.read_int("Adjacent", 3),
            protect_with_wall: section.read_bool("ProtectWithWall", false),
            wants_extra_space: section.read_bool("WantsExtraSpace", false),
            base_normal: section.read_bool("BaseNormal", true),
            eligibile_for_ally_building: section.read_bool("EligibileForAllyBuilding", false),
            crewed: section.read_bool("Crewed", false),

            voice_select: Vec::new(),
            voice_select_enslaved: Vec::new(),
            voice_select_deactivated: Vec::new(),
            voice_move: Vec::new(),
            voice_attack: Vec::new(),
            voice_attack_overrides: [const { None }; 4],
            voice_harvest: None,
            voice_deploy: None,
            voice_undeploy: None,
            voice_enter: None,
            ares_voice_repair: None,
            voice_capture: None,
            prevent_attack_move: section.read_bool("PreventAttackMove", false),
            voice_die: section
                .read_sound_list("VoiceDie")
                .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
                .unwrap_or_default(),
            die_sounds: section
                .read_sound_list("DieSound")
                .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
                .unwrap_or_default(),
            create_sound: None,
            secret_lab: Default::default(),
            damage_sound: None,
            promotion_sounds: [None, None],
            vehicle_thief_sounds: [None, None],
            move_sound: Vec::new(),
            crashing_sound: section.read_name("CrashingSound", 0x80).map(str::to_owned),
            voice_crashing: section.read_name("VoiceCrashing", 0x80).map(str::to_owned),

            sinking_sound: None,
            voice_sinking: None,
            voice_falling: None,
            voice_comment: Vec::new(),

            turret_rotate_sound: None,

            activate_sound: None,
            deactivate_sound: None,

            ambient_sound: None,
            impact_water_sound: section
                .read_name("ImpactWaterSound", 0x80)
                .map(str::to_owned),
            impact_land_sound: section
                .read_name("ImpactLandSound", 0x80)
                .map(str::to_owned),
            voice_feedback: Vec::new(),
            voice_special_attack: Vec::new(),

            crush_sound: None,
            deploy_sound: section.read_name("DeploySound", 0x80).map(str::to_owned),
            buildup_sound: None,
            working_sound: None,
            not_working_sound: None,
            undeploy_sound: section.read_name("UndeploySound", 0x80).map(str::to_owned),
            enter_water_sound: None,
            leave_water_sound: None,
            packup_sound: section.read_name("PackupSound", 0x80).map(str::to_owned),
            enter_transport_sound: section
                .read_name("EnterTransportSound", 0x80)
                .map(str::to_owned),
            leave_transport_sound: section
                .read_name("LeaveTransportSound", 0x80)
                .map(str::to_owned),
            chrono_in_sound: section.read_name("ChronoInSound", 0x80).map(str::to_owned),
            chrono_out_sound: section.read_name("ChronoOutSound", 0x80).map(str::to_owned),

            manual_reload: section.read_bool("ManualReload", false),
            turret_spins: section.read_bool("TurretSpins", false),
            tilt_crash_jumpjet: section.read_bool("TiltCrashJumpjet", false),
            has_turret: section.read_bool("Turret", false),

            turret_rot: section.read_int("ROT", 0),

            recoil: crate::rules::recoil::RecoilConfig::default(),
            airstrike: crate::rules::airstrike::AirstrikeSettings::default(),
            radial_fire_segments: 0,

            turret_anim: section.read_name("TurretAnim", 0x10).map(str::to_uppercase),
            turret_anim_damaged: section
                .read_name("TurretAnimDamaged", 0x10)
                .or_else(|| section.read_name("TurretAnim", 0x10))
                .map(str::to_uppercase),
            turret_anim_is_voxel: section.read_bool("TurretAnimIsVoxel", false),
            turret_anim_x: section.read_int("TurretAnimX", 0),
            turret_anim_y: section.read_int("TurretAnimY", 0),
            turret_anim_z_adjust: section.read_int("TurretAnimZAdjust", 0),
            turret_anim_y_sort: section.read_int("TurretAnimYSort", 0),

            barrel_anim_is_voxel: section.read_bool("BarrelAnimIsVoxel", false),
            barrel_voxel: BarrelVoxelOffsets {
                pitch_pivot: section.read_coord3_fold("VoxelBarrelOffsetToPitchPivotPoint", [0; 3]),
                rotate_pivot: section
                    .read_coord3_fold("VoxelBarrelOffsetToRotatePivotPoint", [0; 3]),
                building_pivot: section
                    .read_coord3_fold("VoxelBarrelOffsetToBuildingPivotPoint", [0; 3]),
            },
            guard_range: present_range("GuardRange"),
            air_range_bonus: present_range("AirRangeBonus"),

            opportunity_fire: section.read_bool("OpportunityFire", false),

            can_retaliate: section.read_bool("CanRetaliate", true),
            no_manual_fire: ares_way && section.read_ares_bool("NoManualFire", false),

            ares_immune_to_abduction: section.read_ares_bool("ImmuneToAbduction", false),
            ignores_firestorm: ares_way && section.read_bool("IgnoresFirestorm", false),
            ares_passengers_by_size: section.read_ares_bool("Passengers.BySize", true),
            saboteur: section.read_ares_bool("Saboteur", false),
            infiltration: Default::default(),
            building_type_ext: Default::default(),
            veterancy: Default::default(),
            promotion_eva: [None, None],
            lost_eva: None,
            academy: Default::default(),
            production: Default::default(),
            ares_cursors: Default::default(),
            keep_alive: if ares_way {
                section.read_ares_nullable_bool("KeepAlive", None)
            } else {
                None
            },
            convert_script: None,
            convert_water: None,
            convert_land: None,
            water_image: None,
            turret_rot_override: None,
            spotlight: Default::default(),
            driver: Default::default(),
            selection_group: String::new(),
            bounty: Default::default(),
            crew: Default::default(),
            techno_combat: Default::default(),
            cloak_power: Default::default(),
            cloak_sounds: [None, None],
            factory_owners: Default::default(),
            explicit_factory: Default::default(),

            can_approach_target: section.read_bool("CanApproachTarget", true),
            can_recalc_approach_target: section.read_bool("CanRecalcApproachTarget", true),

            can_passive_acquire: section.read_bool("CanPassiveAquire", true),
            spray_attack: section.read_bool("SprayAttack", false),
            distributed_fire: section.read_bool("DistributedFire", false),
            vhp_scan: VhpScan::read_ini(section),
            explodes: section.read_bool("Explodes", false),
            veteran_abilities,
            elite_abilities,
            #[cfg(feature = "phobos")]
            immune_to_crit: section.read_bool("ImmuneToCrit", false),
            #[cfg(feature = "phobos")]
            veteran_crit_chance: section.read_phobos_nullable_double("VeteranCritChance", None),
            #[cfg(feature = "phobos")]
            phobos_abilities,
            self_healing: section.read_bool("SelfHealing", false),

            death_weapon: None,

            death_weapon_damage_modifier: section.read_float("DeathWeaponDamageModifier", 1.0),
            super_weapon: section.read_name("SuperWeapon", 0x20).map(str::to_owned),
            super_weapon2: section.read_name("SuperWeapon2", 0x20).map(str::to_owned),
            super_weapon_per_building: section.read_bool("SuperWeaponPerBuilding", false),
            additional_super_weapons: Vec::new(),
            #[cfg(feature = "phobos")]
            ore_gathering: PhobosOreGathering::default(),
            nuke_silo: section.read_bool("NukeSilo", false),
            charged_anim_time: section.read_float("ChargedAnimTime", 999.0),
            spy_sat: section.read_bool("SpySat", false),
            gap_generator: section.read_bool("GapGenerator", false),
            radar: section.read_bool("Radar", false),
            radar_invisible: section.read_bool("RadarInvisible", false),
            radar_visible: section.read_bool("RadarVisible", false),
            insignificant: section.read_bool("Insignificant", false),
            to_protect: section.read_bool("ToProtect", false),
            harvester: section.read_bool("Harvester", false),
            crate_goodie: section.read_bool("CrateGoodie", false),
            carries_crate: category == ObjectCategory::Vehicle
                && section.read_bool("CarriesCrate", false),
            spawned: section.read_bool("Spawned", false),
            refinery: section.read_bool("Refinery", false),
            weeder: section.read_bool("Weeder", false),
            dock_unload: section.read_bool("DockUnload", false),
            bib: section.read_bool("Bib", false),
            gate: section.read_bool("Gate", false),

            deploy_time_ticks: native_minutes_to_ticks(section.read_double("DeployTime", 0.0)),
            gate_close_delay_ticks: native_minutes_to_ticks(
                section.read_double("GateCloseDelay", 0.0),
            ),
            storage: section.read_int("Storage", 0),

            free_unit: None,
            dock: Vec::new(),
            queueing_cell: [0, 0],
            pads: Vec::new(),
            hidden_occupancy: BuildingHiddenOccupancyProfile::default(),
            base_reservation_spacing: None,

            unloading_class: None,
            deploying_anim: None,
            ammo: section.read_int("Ammo", -1),
            initial_ammo: section.read_int("InitialAmmo", -1),

            reload: section.read_int("Reload", 0),
            empty_reload: section.read_int("EmptyReload", -1),
            reload_increment: section.read_int("ReloadIncrement", 0),

            damage_reduces_readiness: section.read_bool("DamageReducesReadiness", false),
            readiness_reduction_multiplier: section.read_float("ReadinessReductionMultiplier", 0.0),

            spawns: None,
            spawns_number: section.read_int("SpawnsNumber", 0).min(SPAWNS_NUMBER_LIMIT),
            spawn_regen_rate: section.read_int("SpawnRegenRate", 0).max(0) as u32,
            spawn_reload_rate: section.read_int("SpawnReloadRate", 0).max(0) as u32,
            missile_spawn: section.read_bool("MissileSpawn", false),
            no_spawn_alt_model: section.read_bool("NoSpawnAlt", false).then(|| {
                format!(
                    "{id}{}",
                    crate::rules::voxel_frame_catalog::NO_SPAWN_ALT_SUFFIX
                )
            }),

            enslaves: None,
            slaves_number: section.read_int("SlavesNumber", 0).min(SLAVES_NUMBER_LIMIT),
            slave_regen_rate: section.read_int("SlaveRegenRate", 0),
            slave_reload_rate: section.read_int("SlaveReloadRate", 0),
            slaved: section.read_bool("Slaved", false),
            fearless: section.read_bool("Fearless", false),
            fraidycat: section.read_bool("Fraidycat", false),

            civilian: false,

            crawls: category == ObjectCategory::Infantry,
            fire_up_frame: 0,
            fire_prone_frame: 0,
            secondary_fire_frame: 0,
            secondary_prone_frame: 0,
            harvest_rate: section.read_int("HarvestRate", 1),
            resource_gatherer: section.read_bool("ResourceGatherer", false),
            resource_destination: section.read_bool("ResourceDestination", false),
            ore_purifier: section.read_bool("OrePurifier", false),

            locomotor: crate::rules::locomotor_type::resolve_installed_kind(
                section.read_name("Locomotor", 0x80),
            ),

            speed_type: if category == ObjectCategory::Vehicle {
                SpeedType::Invalid
            } else {
                section.read_speed_type(
                    "SpeedType",
                    if matches!(
                        category,
                        ObjectCategory::Building | ObjectCategory::Infantry
                    ) {
                        SpeedType::Foot
                    } else {

                        SpeedType::Winged
                    },
                )
            },
            movement_zone: section
                .read_name("MovementZone", 0x20)
                .map(MovementZone::from_ini)
                .unwrap_or_default(),
            movement_restricted_to: section.read_name("MovementRestrictedTo", 0x80).and_then(
                |value| {
                    LandType::ALL
                        .into_iter()
                        .find(|land| value.eq_ignore_ascii_case(land.section_name()))
                },
            ),

            considered_aircraft: section
                .read_bool("ConsideredAircraft", category == ObjectCategory::Aircraft),
            zfudge_cliff: section.read_int("ZFudgeCliff", 10),
            zfudge_column: section.read_int("ZFudgeColumn", 5),
            zfudge_tunnel: section.read_int("ZFudgeTunnel", 10),
            zfudge_bridge: section.read_int("ZFudgeBridge", 0),
            too_big_to_fit_under_bridge: section.read_bool("TooBigToFitUnderBridge", false),
            crashable: section.read_bool("Crashable", false),
            aircraft_crashable: None,
            curtain_modifiers: [NativeF64Bits::ONE; 2],
            teleporter: section.read_bool("Teleporter", false),
            move_to_shroud: section.read_bool("MoveToShroud", category != ObjectCategory::Aircraft),
            hover_attack: section.read_bool("HoverAttack", false),
            balloon_hover: section.read_bool("BalloonHover", false),
            target_laser: section.read_bool("TargetLaser", false),
            is_simple_deployer: section.read_bool("IsSimpleDeployer", false),
            is_limpet_mine: category == ObjectCategory::Building
                && section.read_bool("IsLimpetMine", false),
            is_limpet_drone: category == ObjectCategory::Vehicle
                && section.read_bool("IsLimpetDrone", false),
            small_visceroid: category == ObjectCategory::Vehicle
                && section.read_bool("SmallVisceroid", false),
            large_visceroid: category == ObjectCategory::Vehicle
                && section.read_bool("LargeVisceroid", false),
            tiberium_heal: ares_way && section.read_bool("TiberiumHeal", false),
            deploy_to_land: section.read_bool("DeployToLand", false),
            airport_bound: section.read_bool("AirportBound", false),
            fighter: section.read_bool("Fighter", false),
            fly_by: section.read_bool("FlyBy", false),
            fly_back: section.read_bool("FlyBack", false),
            landable: section.read_bool("Landable", false),
            carryall: section.read_bool("Carryall", false),
            aircraft_trailer: Default::default(),

            jumpjet: section.read_bool("JumpJet", false),

            jumpjet_params: JumpjetParams::from_ini_section(section),

            crushable: section.read_bool("Crushable", category == ObjectCategory::Infantry),
            deployed_crushable: section.read_bool("DeployedCrushable", true),
            crusher: section.read_bool("Crusher", false),
            tilts_when_crushes: section.read_bool("TiltsWhenCrushes", true),
            omni_crusher: section.read_bool("OmniCrusher", false),
            omni_crush_resistant: section.read_bool("OmniCrushResistant", false),
            immune_to_radiation: section.read_bool("ImmuneToRadiation", false),
            damage_self: section.read_bool("DamageSelf", false),
            immune: section.read_bool("Immune", false),
            type_immune: section.read_bool("TypeImmune", false),
            emp: None,
            promotion_abilities: None,
            self_attach_effect: None,
            cloak_allowed: true,
            immune_to_psionics: section
                .read_bool("ImmuneToPsionics", category == ObjectCategory::Building),
            warpable: section.read_bool("Warpable", true),
            bombable: section.read_bool("Bombable", true),
            bomb_sight: section.read_int("BombSight", 0),
            mind_control_ring_offset: section.read_int("MindControlRingOffset", 0x8C),

            mind_cleared_sound: None,
            #[cfg(feature = "phobos")]
            mind_control_range_limit: section.read_phobos_leptons("MindControlRangeLimit", 0),
            #[cfg(feature = "phobos")]
            mind_control_ignore_size: section
                .read_phobos_nullable_bool("MindControl.IgnoreSize", None),
            #[cfg(feature = "phobos")]
            mind_control_size: crate::rules::ares_switch::not_ares_read(|| {
                section.read_ares_int("MindControlSize", 1)
            }),
            #[cfg(feature = "phobos")]
            mind_control_link_visible_to_house: section.read_phobos_nullable_with(
                "MindControlLink.VisibleToHouse",
                None,
                crate::rules::phobos_shields::AffectedHouse::parse,
            ),
            #[cfg(feature = "phobos")]
            multi_mind_control_release_victim: section
                .read_phobos_nullable_bool("MultiMindControl.ReleaseVictim", None),
            immune_to_psionic_weapons: section.read_bool(
                "ImmuneToPsionicWeapons",
                category == ObjectCategory::Building,
            ),
            immune_to_poison: section.read_bool("ImmuneToPoison", false),

            deploys_into: None,
            undeploys_into: None,
            powers_unit: None,
            powered_unit: section.read_bool("PoweredUnit", false),

            deploy_facing: (section.read_int("DeployFacing", 0x80 >> 5).clamp(0, 7) as u8) << 5,
            construction_yard: section.read_bool("ConstructionYard", false),
            build_const_eligible: false,
            base_plan_type_index: -1,

            is_base_defense: section.read_bool("IsBaseDefense", false),
            hover_pad: building_bool(section, category, "HoverPad"),
            is_temple: building_bool(section, category, "IsTemple"),
            is_plug: building_bool(section, category, "IsPlug"),
            anti_air_value: building_int(section, category, "AntiAirValue"),
            anti_armor_value: building_int(section, category, "AntiArmorValue"),
            anti_infantry_value: building_int(section, category, "AntiInfantryValue"),
            factory_rtti: if category == ObjectCategory::Building {
                section.read_factory("Factory", 0)
            } else {
                0
            },

            weapons_factory: building_bool(section, category, "WeaponsFactory"),
            armory,
            gdi_barracks,
            nod_barracks,
            yuri_barracks,
            cloning: section.read_bool("Cloning", false),

            exit_coord: section
                .read_coord3_value("ExitCoord")
                .map(|[x, y, z]| (x, y, z)),

            engineer: category != ObjectCategory::Infantry && section.read_bool("Engineer", false),
            ivan: category == ObjectCategory::Infantry && section.read_bool("Ivan", false),
            infiltrate: false,
            agent: false,
            deployer: section.read_bool("Deployer", false),
            capturable: section.read_bool("Capturable", false),
            spyable: category == ObjectCategory::Building && section.read_bool("Spyable", false),
            needs_engineer: section.read_bool("NeedsEngineer", false),
            capture_eva_event: section
                .read_name("CaptureEvaEvent", 0x64)
                .map(str::to_owned),

            repairable: section.read_bool("Repairable", true),
            can_be_occupied: section.read_bool("CanBeOccupied", false),
            leave_rubble: category == ObjectCategory::Building
                && section.read_bool("LeaveRubble", false),
            crate_beneath: category == ObjectCategory::Building
                && section.read_bool("CrateBeneath", false),
            crate_beneath_is_money: category == ObjectCategory::Building
                && section.read_bool("CrateBeneathIsMoney", false),
            can_occupy_fire: section.read_bool("CanOccupyFire", false),

            ra2_occupy_fire: false,
            show_occupant_pips: section.read_bool("ShowOccupantPips", true),
            bridge_repair_hut: section.read_bool("BridgeRepairHut", false),
            laser_fence: section.read_bool("LaserFence", false),
            laser_fence_post: section.read_bool("LaserFencePost", false),
            firestorm_wall: section.read_bool("FirestormWall", false),
            passengers: section.read_int("Passengers", 0),

            size: section.read_double("Size", 1.0),
            size_limit: section.read_double("SizeLimit", 0.0),
            open_topped: section.read_bool("OpenTopped", false),
            gunner: false,
            ifv_mode: section.read_int("IFVMode", 0),

            gunner_turrets: crate::rules::gunner_turrets::GunnerTurrets::default(),
            open_transport_weapon: section.read_int("OpenTransportWeapon", -1),
            deploy_fire: section.read_bool("DeployFire", false),

            undeploy_delay: section.read_int("UndeployDelay", -1),
            fire_angle: section.read_int("FireAngle", 8),
            deploy_fire_weapon: section.read_int("DeployFireWeapon", 1),

            #[cfg(feature = "phobos")]
            infantry_auto_deploy: if category == ObjectCategory::Infantry {
                section.read_phobos_nullable_bool("InfantryAutoDeploy", None)
            } else {
                None
            },
            max_number_occupants: section.read_int("MaxNumberOccupants", 0).max(0) as u32,
            occupier: section.read_bool("Occupier", false),
            assaulter: section.read_bool("Assaulter", false),
            thief: category == ObjectCategory::Infantry && section.read_bool("Thief", false),
            vehicle_thief: category == ObjectCategory::Infantry
                && section.read_bool("VehicleThief", false),

            occupy_weapon: None,
            elite_occupy_weapon: None,

            infantry_pips: InfantryPips::default(),
            infantry_sequence_bank: (category == ObjectCategory::Infantry).then(Default::default),
            sequence_sounds: Vec::new(),
            pip_scale: section
                .read_name("PipScale", 0x20)
                .map(PipScale::from_ini)
                .unwrap_or_default(),
            pips_draw_for_all: section.read_bool("PipsDrawForAll", false),
            pip_wrap: section.read_int("PipWrap", 0),
            unit_absorb: section.read_bool("UnitAbsorb", false),
            infantry_absorb: section.read_bool("InfantryAbsorb", false),
            grinding: section.read_bool("Grinding", false),
            hospital,
            bunkerable: section.read_bool("Bunkerable", category == ObjectCategory::Vehicle),

            weapon_list: vec![None; WEAPON_SLOT_COUNT],
            elite_weapon_list: vec![None; WEAPON_SLOT_COUNT],
            resolved_weapons: Default::default(),
            resolved_debris: Default::default(),
            weapon_offsets: Default::default(),
            kratos_freeze: crate::rules::kratos_freeze::FreezeRules::read(section),
            weapon_count: 0,
            naval_targeting: section.read_int("NavalTargeting", 0),
            land_targeting: section.read_int("LandTargeting", 0),
            underwater: section.read_bool("Underwater", false),
            organic: section.read_bool("Organic", category == ObjectCategory::Infantry),
            parasiteable: section.read_bool(
                "Parasiteable",
                matches!(
                    category,
                    ObjectCategory::Infantry | ObjectCategory::Vehicle | ObjectCategory::Aircraft
                ),
            ),
            suppression_threshold: section.read_int("SuppressionThreshold", 0),
            reselect_if_limboed: section.read_bool("ReselectIfLimboed", false),
            rejoin_team_if_limboed: section.read_bool("RejoinTeamIfLimboed", false),
            unnatural: section.read_bool("Unnatural", false),
            natural: section.read_bool("Natural", false),
            pushy: section.read_bool("Pushy", false),
            berserk_friendly: section.read_bool("BerserkFriendly", false),
            mobile_fire: section.read_bool("MobileFire", true),
            hunter_seeker: section.read_bool("HunterSeeker", false),
            designator_range: None,
            chronoshift: Default::default(),
            inhibitor_range: None,
            hunter_seeker_ignore: false,
            non_vehicle: category == ObjectCategory::Vehicle
                && section.read_bool("NonVehicle", false),
            jumpjet_turn: category == ObjectCategory::Infantry
                && section.read_bool("JumpJetTurn", false),
            emp_pulse_cannon: category == ObjectCategory::Building
                && section.read_bool("EMPulseCannon", false),
            has_stupid_guard_mode: category == ObjectCategory::Building
                && section.read_bool("HasStupidGuardMode", true),
            tick_tank: category == ObjectCategory::Building && section.read_bool("TickTank", false),
            artillary: category == ObjectCategory::Building
                && section.read_bool("Artillary", false),

            is_gattling: false,
            gattling_stages: Default::default(),
            turret_count: 0,
            has_turret_tooltips: section.read_bool("HasTurretTooltips", false),
            drainable: section.read_bool("Drainable", false),

            produce_cash_startup: section.read_int("ProduceCashStartup", 0),
            produce_cash_amount: section.read_int("ProduceCashAmount", 0),
            produce_cash_delay: section.read_int("ProduceCashDelay", 0),
            overpowerable: section.read_bool("Overpowerable", false),
            attack_friendlies: section.read_bool("AttackFriendlies", false),
            attack_cursor_on_friendlies: section.read_bool("AttackCursorOnFriendlies", false),
            sabotage_cursor: section.read_bool("SabotageCursor", false),
            c4: category != ObjectCategory::Infantry && section.read_bool("C4", false),
            can_c4: section.read_bool("CanC4", category == ObjectCategory::Building),
            #[cfg(feature = "phobos")]
            allow_airstrike: section.read_bool_value("AllowAirstrike"),
            eligible_for_delay_kill: section.read_bool("EligibleForDelayKill", false),
            invisible: section.read_bool("Invisible", false),
            legal_target: section.read_bool("LegalTarget", true),
            invisible_in_game: section.read_bool("InvisibleInGame", false),
            place_anywhere: section.read_bool("PlaceAnywhere", false),
            to_tile: section.read_name("ToTile", 0x3c).map(str::to_owned),

            unit_repair: section.read_bool("UnitRepair", false),
            unit_reload: section.read_bool("UnitReload", false),
            bunker: section.read_bool("Bunker", false),
            helipad: section.read_bool("Helipad", false),
            number_of_docks: section.read_int("NumberOfDocks", 1),

            toggle_power: section.read_bool("TogglePower", category == ObjectCategory::Building),

            infantry_gain_self_heal: section.read_int("InfantryGainSelfHeal", 0),
            units_gain_self_heal: section.read_int("UnitsGainSelfHeal", 0),
            powered: section.read_bool("Powered", false),
            powered_special: section.read_bool("PoweredSpecial", false),

            can_disguise: section.read_bool("CanDisguise", false),
            perma_disguise: section.read_bool("PermaDisguise", false),
            detect_disguise: section.read_bool("DetectDisguise", false),
            disguise_when_still: section.read_bool("DisguiseWhenStill", false),
            wall: section.read_bool("Wall", false),
            to_overlay: None,
            unsellable: section.read_bool("Unsellable", false),
            click_repairable: section.read_bool("ClickRepairable", true),

            selectable: section.read_bool("Selectable", true),
            is_selectable_combatant: section.read_bool("IsSelectableCombatant", false),

            can_be_hidden: true,
            silo_damage: false,
            custom_palette: None,
            reveal_to_all: section.read_bool("RevealToAll", false),

            water_bound: {

                let default = section
                    .read_name("SpeedType", 0x80)
                    .is_some_and(|s| s.eq_ignore_ascii_case("Float"));
                section.read_bool("WaterBound", default)
            },
            naval: section.read_bool("Naval", false),
            number_impassable_rows: section.read_int("NumberImpassableRows", -1),

            building_light: Default::default(),
            building_upgrade: Default::default(),
            has_spotlight: section.read_bool("HasSpotlight", false),

            natural_particle_system: None,
            natural_particle_location: IVec3::from_array(
                section.read_coord_tokens("NaturalParticleLocation", [0; 3]),
            ),
            refinery_smoke_particle_system: None,
            damage_particle_systems: Vec::new(),
            max_debris,
            min_debris,
            debris_types: Vec::new(),

            debris_maximums: if ares_way {
                crate::rules::ares_switch::not_ares_read(|| {
                    section.read_ares_int_list("DebrisMaximums")
                })
            } else {
                section.read_int_list("DebrisMaximums")
            }
            .unwrap_or_default(),
            debris_anims: Vec::new(),
            close_range: section.read_bool("CloseRange", false),
            stupid_hunt: section.read_bool("StupidHunt", false),
            default_to_guard_area: section.read_bool("DefaultToGuardArea", false),
            cyborg: section.read_bool("Cyborg", false),

            is_web_immune: category == ObjectCategory::Infantry
                && section.read_bool("IsWebImmune", false),
            damage_sparks: false,
            use_own_name: category == ObjectCategory::Infantry
                && section.read_bool("UseOwnName", false),
            destroy_particle_systems: Vec::new(),
            damage_smoke_offset: IVec3::from_array(
                section.read_coord_tokens("DamageSmokeOffset", [0; 3]),
            ),
            dam_smk_off_scrn_rel: section.read_bool("DamSmkOffScrnRel", false),
            destroy_smoke_offset: IVec3::from_array(
                section.read_coord_tokens("DestroySmokeOffset", [0; 3]),
            ),
            refinery_smoke_offsets: [
                IVec3::from_array(section.read_coord_tokens("RefinerySmokeOffsetOne", [0; 3])),
                IVec3::from_array(section.read_coord_tokens("RefinerySmokeOffsetTwo", [0; 3])),
                IVec3::from_array(section.read_coord_tokens("RefinerySmokeOffsetThree", [0; 3])),
                IVec3::from_array(section.read_coord_tokens("RefinerySmokeOffsetFour", [0; 3])),
            ],
            refinery_smoke_frames: section.read_int("RefinerySmokeFrames", 25),
            has_radial_indicator: section.read_bool("HasRadialIndicator", false),
            concentric_radial_indicator: category == ObjectCategory::Building
                && section.read_bool("ConcentricRadialIndicator", false),

            gap_radius_in_cells: if ares_way {
                crate::rules::ares_switch::not_ares_read(|| {
                    section.read_ares_int("GapRadiusInCells", 0)
                })
            } else {
                i32::from(section.read_int("GapRadiusInCells", 0) as i8)
            },
            super_gap_radius_in_cells: if ares_way {
                crate::rules::ares_switch::not_ares_read(|| {
                    section.read_ares_int("SuperGapRadiusInCells", 0)
                })
            } else {
                i32::from(section.read_int("SuperGapRadiusInCells", 0) as i8)
            },
            psychic_detection_radius: section.read_int("PsychicDetectionRadius", 0),
            sensor_array: section.read_bool("SensorArray", false),
            sensors: section.read_bool("Sensors", false),
            sensors_sight: section.read_int("SensorsSight", 0).clamp(0, u8::MAX as i32) as u8,
            detect_disguise_range: section
                .read_int("DetectDisguiseRange", 0)
                .clamp(0, u8::MAX as i32) as u8,
            no_shadow: section.read_bool("NoShadow", false),
            cloakable: section.read_bool("Cloakable", false),
            cloaking_speed: section.read_int("CloakingSpeed", 7),
            cloak_stop: section.read_bool("CloakStop", false),
            cloak_radius_in_cells: section.read_int("CloakRadiusInCells", 20) as i8,
            cloak_generator: section.read_bool("CloakGenerator", false),

            #[cfg(feature = "phobos")]
            power_plant_enhancer_power_plants: section
                .read_list("PowerPlantEnhancer.PowerPlants", 0x800)
                .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
                .unwrap_or_default(),
            #[cfg(feature = "phobos")]
            power_plant_enhancer_range: (section
                .read_phobos_double("PowerPlantEnhancer.Range", 0.0)
                * crate::util::lepton::LEPTONS_PER_CELL_I32 as f64)
                as i32,
            #[cfg(feature = "phobos")]
            power_plant_enhancer_amount: crate::rules::ares_switch::not_ares_read(|| {
                section.read_ares_int("PowerPlantEnhancer.Amount", 0)
            }),
            #[cfg(feature = "phobos")]
            power_plant_enhancer_factor: section
                .read_phobos_nullable_double("PowerPlantEnhancer.Factor", Some(1.0))
                .map_or(0.0, |factor| factor as f32),
            #[cfg(feature = "phobos")]
            power_plant_enhancer_max_count: crate::rules::ares_switch::not_ares_read(|| {
                section.read_ares_int("PowerPlantEnhancer.MaxCount", -1)
            }),
            #[cfg(feature = "phobos")]
            power_plant_damage_factor: section.read_phobos_double("PowerPlant.DamageFactor", 1.0),
        }
    }
}

fn building_int(section: &IniSection, category: ObjectCategory, key: &str) -> i32 {
    if category == ObjectCategory::Building {
        section.read_int(key, 0)
    } else {
        0
    }
}

fn building_bool(section: &IniSection, category: ObjectCategory, key: &str) -> bool {
    category == ObjectCategory::Building && section.read_bool(key, false)
}
