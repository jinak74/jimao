use super::RulesPassProcessor;
use super::{ARES_GENERAL_LISTS, PARADROP_INFANTRY_KEYS, RulesTypeFamily};
use crate::rules::ini_parser::IniFile;
use crate::rules::missile_spawn::MissileFamily;
use crate::rules::rules_type_references::DEFAULT_PARTICLE_SYSTEMS;
use crate::rules::sound_ini::SoundRegistry;
use crate::util::native_x87::NativeF64Bits;

impl RulesPassProcessor {
    pub(super) fn allocate_ai_references(&mut self, pass: &IniFile) {
        const BUILDING_LISTS: &[&str] = &[
            "BuildConst",
            "BuildPower",
            "BuildRefinery",
            "BuildBarracks",
            "BuildTech",
            "BuildWeapons",
            "AlliedBaseDefenses",
            "SovietBaseDefenses",
            "ThirdBaseDefenses",
            "BuildDefense",
            "BuildPDefense",
            "BuildAA",
            "BuildHelipad",
            "BuildRadar",
            "ConcreteWalls",
            "NSGates",
            "EWGates",
            "BuildNavalYard",
            "BuildDummy",
            "NeutralTechBuildings",
        ];

        let Some(section) = pass.section("AI") else {
            return;
        };
        for key in BUILDING_LISTS {

            let resolved = if crate::rules::ares_switch::ares_way() {
                self.resolve_existing_list_from(section, key, RulesTypeFamily::Building, 0x800)
            } else {
                self.resolve_list_from(section, key, RulesTypeFamily::Building, 0x80)
            };
            self.rules_type_references.read_list(key, resolved);
        }

        self.rules_patrol_scan_minutes =
            section.read_double_bits("PatrolScan", self.rules_patrol_scan_minutes);

        self.rules_comp_easy_bonus = section.read_bool("CompEasyBonus", self.rules_comp_easy_bonus);
    }

    pub(super) fn allocate_general_references(&mut self, pass: &IniFile) {
        const SITES: &[(&str, RulesTypeFamily, bool)] = &[
            ("DamageFireTypes", RulesTypeFamily::Animation, true),
            ("OreTwinkle", RulesTypeFamily::Animation, false),
            ("BarrelExplode", RulesTypeFamily::Animation, false),
            ("BarrelDebris", RulesTypeFamily::VoxelAnimation, true),
            ("BarrelParticle", RulesTypeFamily::ParticleSystem, false),
            ("NukeTakeOff", RulesTypeFamily::Animation, false),
            ("Wake", RulesTypeFamily::Animation, false),
            ("DropPod", RulesTypeFamily::Animation, true),
            ("DeadBodies", RulesTypeFamily::Animation, true),
            ("MetallicDebris", RulesTypeFamily::Animation, true),
            ("BridgeExplosions", RulesTypeFamily::Animation, true),
            ("IonBlast", RulesTypeFamily::Animation, false),
            ("IonBeam", RulesTypeFamily::Animation, false),
            ("WeatherConClouds", RulesTypeFamily::Animation, true),
            ("WeatherConBolts", RulesTypeFamily::Animation, true),
            ("WeatherConBoltExplosion", RulesTypeFamily::Animation, false),
            ("DominatorWarhead", RulesTypeFamily::Warhead, false),
            ("DominatorFirstAnim", RulesTypeFamily::Animation, false),
            ("DominatorSecondAnim", RulesTypeFamily::Animation, false),
            ("ChronoPlacement", RulesTypeFamily::Animation, false),
            ("ChronoBeam", RulesTypeFamily::Animation, false),
            ("ChronoBlast", RulesTypeFamily::Animation, false),
            ("ChronoBlastDest", RulesTypeFamily::Animation, false),
            ("WarpIn", RulesTypeFamily::Animation, false),
            ("WarpOut", RulesTypeFamily::Animation, false),
            ("WarpAway", RulesTypeFamily::Animation, false),
            ("IronCurtainInvokeAnim", RulesTypeFamily::Animation, false),
            ("ForceShieldInvokeAnim", RulesTypeFamily::Animation, false),
            ("WeaponNullifyAnim", RulesTypeFamily::Animation, false),
            ("ChronoSparkle1", RulesTypeFamily::Animation, false),
            ("InfantryExplode", RulesTypeFamily::Animation, false),
            ("FlamingInfantry", RulesTypeFamily::Animation, false),
            ("InfantryHeadPop", RulesTypeFamily::Animation, false),
            ("InfantryNuked", RulesTypeFamily::Animation, false),
            ("InfantryVirus", RulesTypeFamily::Animation, false),
            ("InfantryBrute", RulesTypeFamily::Animation, false),
            ("InfantryMutate", RulesTypeFamily::Animation, false),
            ("Behind", RulesTypeFamily::Animation, false),
            ("MoveFlash", RulesTypeFamily::Animation, false),
            ("Parachute", RulesTypeFamily::Animation, false),
            ("BombParachute", RulesTypeFamily::Animation, false),
            ("DropZoneAnim", RulesTypeFamily::Animation, false),
            ("EMPulseSparkles", RulesTypeFamily::Animation, false),
            ("LargeVisceroid", RulesTypeFamily::Vehicle, false),
            ("SmallVisceroid", RulesTypeFamily::Vehicle, false),
            ("DropPodWeapon", RulesTypeFamily::Weapon, false),
            (
                "ExplosiveVoxelDebris",
                RulesTypeFamily::VoxelAnimation,
                true,
            ),
            ("TireVoxelDebris", RulesTypeFamily::VoxelAnimation, false),
            ("ScrapVoxelDebris", RulesTypeFamily::VoxelAnimation, false),
            ("RepairBay", RulesTypeFamily::Building, true),
            ("GDIGateOne", RulesTypeFamily::Building, false),
            ("GDIGateTwo", RulesTypeFamily::Building, false),
            ("NodGateOne", RulesTypeFamily::Building, false),
            ("NodGateTwo", RulesTypeFamily::Building, false),
            ("WallTower", RulesTypeFamily::Building, false),
            ("Shipyard", RulesTypeFamily::Building, true),
            ("GDIPowerPlant", RulesTypeFamily::Building, false),
            ("NodRegularPower", RulesTypeFamily::Building, false),
            ("NodAdvancedPower", RulesTypeFamily::Building, false),
            ("ThirdPowerPlant", RulesTypeFamily::Building, false),
            ("PrerequisiteProcAlternate", RulesTypeFamily::Vehicle, false),
            ("BaseUnit", RulesTypeFamily::Vehicle, true),
            ("HarvesterUnit", RulesTypeFamily::Vehicle, true),
            ("PadAircraft", RulesTypeFamily::Aircraft, true),
            ("Paratrooper", RulesTypeFamily::Infantry, false),
            ("SecretInfantry", RulesTypeFamily::Infantry, true),
            ("SecretUnits", RulesTypeFamily::Vehicle, true),
            ("SecretBuildings", RulesTypeFamily::Building, true),
            ("AlliedDisguise", RulesTypeFamily::Infantry, false),
            ("SovietDisguise", RulesTypeFamily::Infantry, false),
            ("ThirdDisguise", RulesTypeFamily::Infantry, false),
            ("Engineer", RulesTypeFamily::Infantry, false),
            ("Technician", RulesTypeFamily::Infantry, false),
            ("Pilot", RulesTypeFamily::Infantry, false),
            ("AlliedCrew", RulesTypeFamily::Infantry, false),
            ("SovietCrew", RulesTypeFamily::Infantry, false),
            ("ThirdCrew", RulesTypeFamily::Infantry, false),
            ("AmerParaDropInf", RulesTypeFamily::Infantry, true),
            ("AllyParaDropInf", RulesTypeFamily::Infantry, true),
            ("SovParaDropInf", RulesTypeFamily::Infantry, true),
            ("YuriParaDropInf", RulesTypeFamily::Infantry, true),
            ("AnimToInfantry", RulesTypeFamily::Infantry, true),
            ("LightningWarhead", RulesTypeFamily::Warhead, false),
            ("PrismType", RulesTypeFamily::Building, false),
            ("V3RocketType", RulesTypeFamily::Aircraft, false),
            ("DMislType", RulesTypeFamily::Aircraft, false),
            ("CMislType", RulesTypeFamily::Aircraft, false),
            ("VeinholeTypeClass", RulesTypeFamily::Terrain, false),
            ("DefaultMirageDisguises", RulesTypeFamily::Terrain, true),

            ("VehicleParachute", RulesTypeFamily::Animation, false),
        ];

        let section = if crate::util::ra2_launch::enabled()
            && pass.section("General").is_none()
            && pass.section("AudioVisual").is_some()
        {
            crate::rules::ini_parser::IniSection::empty()
        } else {
            let Some(section) = pass.section("General") else {
                return;
            };
            section
        };
        let ares_way = crate::rules::ares_switch::ares_way();

        self.rules_allow_shrouded_subterannean_moves = section.read_bool(
            "AllowShroudedSubteranneanMoves",
            self.rules_allow_shrouded_subterannean_moves,
        );

        if let Some(delays) = section.read_int_list("AIHateDelays") {
            self.rules_ai_hate_delays = delays;
        }

        self.rules_maximum_cheer_rate =
            section.read_int("MaximumCheerRate", self.rules_maximum_cheer_rate);

        if ares_way {
            let forest_fire = &mut self.ares_global_controls.forest_fire;
            forest_fire.tree_flammability =
                section.read_double_bits("TreeFlammability", forest_fire.tree_flammability);
        }

        self.rules_missile_rot_var =
            section.read_double("MissileROTVar", self.rules_missile_rot_var);
        self.rules_safety_altitude =
            section.read_int("MissileSafetyAltitude", self.rules_safety_altitude);

        self.rules_wind_direction = section.read_int("WindDirection", self.rules_wind_direction);

        self.rules_parachute_max_fall_rate =
            section.read_int("ParachuteMaxFallRate", self.rules_parachute_max_fall_rate);
        self.rules_no_parachute_max_fall_rate = section.read_int(
            "NoParachuteMaxFallRate",
            self.rules_no_parachute_max_fall_rate,
        );

        for (value, key) in self.rules_survivor_divisors.iter_mut().zip([
            "AlliedSurvivorDivisor",
            "SovietSurvivorDivisor",
            "ThirdSurvivorDivisor",
        ]) {
            *value = section.read_int(key, *value);
        }

        self.rules_infantry_repair_step =
            section.read_int("IRepairStep", self.rules_infantry_repair_step);
        self.rules_unit_repair_rate =
            section.read_double_bits("URepairRate", self.rules_unit_repair_rate);
        self.rules_infantry_repair_rate =
            section.read_double_bits("IRepairRate", self.rules_infantry_repair_rate);

        self.rules_charge_to_drain_ratio =
            section.read_double_bits("ChargeToDrainRatio", self.rules_charge_to_drain_ratio);

        self.rules_prism_support = self.rules_prism_support.read_pass(section);
        self.rules_spotlight.read_pass(section);

        self.rules_threat_coefficient_defaults
            .read_defaults(section);

        self.rules_tree_strength = section.read_int("TreeStrength", self.rules_tree_strength);
        self.rules_talk_bubble_time = section.read_talk_bubble_time(self.rules_talk_bubble_time);

        self.rules_attack_cursor_on_disguise = section.read_bool(
            "AttackCursorOnDisguise",
            self.rules_attack_cursor_on_disguise,
        );

        if ares_way {
            self.ares_global_controls
                .drop_pod
                .locomotor
                .read_general(section);
        }

        if ares_way {
            for (key, family) in ARES_GENERAL_LISTS {
                let resolved = self.resolve_existing_list_from(section, key, family, 0x800);
                self.store_general_list(key, resolved);
            }
        }

        const RA2_AUDIOVISUAL_MOVED_KEYS: &[&str] = &[
            "BarrelDebris",
            "BarrelExplode",
            "BarrelParticle",
            "Behind",
            "BombParachute",
            "BridgeExplosions",
            "ChronoBeam",
            "ChronoBlast",
            "ChronoBlastDest",
            "ChronoPlacement",
            "ChronoSparkle1",
            "DamageFireTypes",
            "DeadBodies",
            "DropPod",
            "DropZoneAnim",
            "EMPulseSparkles",
            "FlamingInfantry",
            "InfantryExplode",
            "InfantryHeadPop",
            "InfantryNuked",
            "IonBeam",
            "IonBlast",
            "IronCurtainInvokeAnim",
            "MetallicDebris",
            "MoveFlash",
            "NukeTakeOff",
            "OreTwinkle",
            "Parachute",
            "Wake",
            "WarpAway",
            "WarpIn",
            "WarpOut",
            "WeaponNullifyAnim",
            "WeatherConBoltExplosion",
            "WeatherConBolts",
            "WeatherConClouds",
        ];
        let ra2_av = crate::util::ra2_launch::enabled()
            .then(|| pass.section("AudioVisual"))
            .flatten();
        for &(key, family, is_list) in SITES {

            let src = if ra2_av.is_some() && RA2_AUDIOVISUAL_MOVED_KEYS.contains(&key) {
                ra2_av.unwrap_or(section)
            } else {
                section
            };

            let _npatch = (key == "VehicleParachute").then(crate::rules::ares_switch::npatch_reads);
            if ares_way
                && key != "DefaultMirageDisguises"
                && ARES_GENERAL_LISTS.iter().any(|&(name, _)| name == key)
            {
                continue;
            }
            if is_list {

                let resolved = self.resolve_list_from(src, key, family, 0x80);
                self.store_general_list(key, resolved);
            } else if let Some(side) = ["AlliedDisguise", "SovietDisguise", "ThirdDisguise"]
                .iter()
                .position(|&name| name == key)
            {

                if let Some(resolved) = self.resolve_scalar_from(src, key, family, 0x80) {
                    self.general_type_lists.infantry_disguises[side] = resolved;
                }
            } else if matches!(
                key,
                "LightningWarhead"
                    | "IonBlast"
                    | "IonBeam"
                    | "WeatherConBoltExplosion"
                    | "WeaponNullifyAnim"
                    | "PrismType"
                    | "DropZoneAnim"
                    | "Behind"
                    | "PrerequisiteProcAlternate"
                    | "GDIGateOne"
                    | "GDIGateTwo"
                    | "NodGateOne"
                    | "NodGateTwo"
                    | "WallTower"
                    | "GDIPowerPlant"
                    | "NodRegularPower"
                    | "NodAdvancedPower"
                    | "ThirdPowerPlant"
            ) {

                if let Some(resolved) = self.resolve_scalar_from(src, key, family, 0x80) {
                    let resolved = resolved.unwrap_or_default();
                    match key {
                        "LightningWarhead" => self.select_anim.lightning_warhead = resolved,

                        "IonBlast" => self.rules_ion_blast_anim = resolved,
                        "IonBeam" => self.rules_ion_beam_anim = resolved,
                        "WeatherConBoltExplosion" => {
                            self.select_anim.weather_con_bolt_explosion = resolved;
                        }
                        "WeaponNullifyAnim" => self.select_anim.weapon_nullify_anim = resolved,
                        "DropZoneAnim" => {
                            self.rules_drop_zone_anim = Some(resolved).filter(|id| !id.is_empty());
                        }
                        "Behind" => {
                            self.rules_behind = Some(resolved).filter(|id| !id.is_empty());
                        }
                        "PrismType" => {
                            self.rules_prism_type = Some(resolved).filter(|id| !id.is_empty());
                        }
                        "PrerequisiteProcAlternate" => {
                            self.rules_prerequisite_proc_alternate =
                                Some(resolved).filter(|id| !id.is_empty());
                        }
                        _ => {
                            let types = &mut self.rules_building_types;
                            let slot = match key {
                                "GDIGateOne" => &mut types.gdi_gate_one,
                                "GDIGateTwo" => &mut types.gdi_gate_two,
                                "NodGateOne" => &mut types.nod_gate_one,
                                "NodGateTwo" => &mut types.nod_gate_two,
                                "WallTower" => &mut types.wall_tower,
                                "GDIPowerPlant" => &mut types.gdi_power_plant,
                                "NodRegularPower" => &mut types.nod_regular_power,
                                "NodAdvancedPower" => &mut types.nod_advanced_power,
                                _ => &mut types.third_power_plant,
                            };
                            *slot = Some(resolved).filter(|id| !id.is_empty());
                        }
                    }
                }
            } else if let Some(missile) = [
                ("V3RocketType", MissileFamily::V3Rocket),
                ("DMislType", MissileFamily::DMisl),
                ("CMislType", MissileFamily::CMisl),
            ]
            .into_iter()
            .find_map(|(name, missile)| (name == key).then_some(missile))
            {

                if let Some(resolved) = self.resolve_scalar_from(src, key, family, 0x80) {
                    self.missile_spawn.set_type(missile, resolved);
                }
            } else {
                let resolved = self.resolve_scalar_from(src, key, family, 0x80);

                if ares_way && key == "DropPodWeapon" {
                    self.ares_global_controls
                        .drop_pod
                        .locomotor
                        .read_weapon(resolved.clone());
                }
                self.rules_type_references.read_pointer(key, resolved);
            }
        }
    }

    fn store_general_list(&mut self, key: &str, resolved: Option<Vec<String>>) {

        if crate::rules::ares_switch::ares_way() && key == "DropPod" {
            self.ares_global_controls
                .drop_pod
                .locomotor
                .read_anims(resolved);
            return;
        }
        let lists = &mut self.general_type_lists;
        let slot = match key {
            "MetallicDebris" => &mut lists.metallic_debris,
            "BridgeExplosions" => &mut lists.bridge_explosions,
            "WeatherConClouds" => &mut lists.weather_con_clouds,
            "WeatherConBolts" => &mut lists.weather_con_bolts,
            "AnimToInfantry" => &mut lists.anim_to_infantry,
            "DefaultMirageDisguises" => &mut lists.default_mirage_disguises,
            "SecretInfantry" => &mut lists.secret_lab_choices[0],
            "SecretUnits" => &mut lists.secret_lab_choices[1],
            "SecretBuildings" => &mut lists.secret_lab_choices[2],
            _ => match PARADROP_INFANTRY_KEYS.iter().position(|&name| name == key) {
                Some(side) => &mut lists.paradrop_infantry[side],
                None => {
                    self.rules_type_references.read_list(key, resolved);
                    return;
                }
            },
        };
        if let Some(resolved) = resolved {
            *slot = resolved;
        }
    }
}

impl RulesPassProcessor {
    pub(super) fn allocate_combat_references(&mut self, pass: &IniFile) {
        let Some(section) = pass.section("CombatDamage") else {
            return;
        };

        self.rules_ammo_crate_damage =
            section.read_int("AmmoCrateDamage", self.rules_ammo_crate_damage);

        self.rules_ion_cannon_damage =
            section.read_int("IonCannonDamage", self.rules_ion_cannon_damage);

        self.rules_tiberium_explosion_damage = section.read_int(
            "TiberiumExplosionDamage",
            self.rules_tiberium_explosion_damage,
        );

        let ares_way = crate::rules::ares_switch::ares_way();
        if !ares_way {
            for key in [
                "Scorches",
                "Scorches1",
                "Scorches2",
                "Scorches3",
                "Scorches4",
            ] {
                self.allocate_list_from(section, key, RulesTypeFamily::Smudge, 0x80);
            }
        }

        let splash_list = if ares_way {
            self.resolve_existing_list_from(
                section,
                "SplashList",
                RulesTypeFamily::Animation,
                0x800,
            )
        } else {
            self.resolve_list_from(section, "SplashList", RulesTypeFamily::Animation, 0x80)
        };
        if let Some(list) = splash_list {
            self.select_anim.splash_list = list;
        }

        for key in ["FlameDamage", "FlameDamage2", "C4Warhead", "CrushWarhead"] {
            let warhead = self.resolve_scalar_from(section, key, RulesTypeFamily::Warhead, 0x80);
            self.rules_type_references.read_pointer(key, warhead);
        }

        let mut missile_spawn = std::mem::take(&mut self.missile_spawn);
        missile_spawn.read_warheads(|key| {
            self.resolve_scalar_from(section, key, RulesTypeFamily::Warhead, 0x80)
        });
        self.missile_spawn = missile_spawn;
        let warhead =
            self.resolve_scalar_from(section, "IvanWarhead", RulesTypeFamily::Warhead, 0x80);
        self.rules_type_references
            .read_pointer("IvanWarhead", warhead);
        if let Some(weapon) =
            self.resolve_scalar_from(section, "DeathWeapon", RulesTypeFamily::Weapon, 0x80)
        {
            self.rules_death_weapon = weapon;
        }

        self.rules_mind_control_attack_line_frames = section.read_int(
            "MindControlAttackLineFrames",
            self.rules_mind_control_attack_line_frames,
        );
        let anim = self.resolve_scalar_from(
            section,
            "DrainAnimationType",
            RulesTypeFamily::Animation,
            0x80,
        );
        self.rules_type_references
            .read_pointer("DrainAnimationType", anim);

        self.rules_drain_money_frame_delay =
            section.read_int("DrainMoneyFrameDelay", self.rules_drain_money_frame_delay);
        self.rules_drain_money_amount =
            section.read_int("DrainMoneyAmount", self.rules_drain_money_amount);
        for key in ["ControlledAnimationType", "PermaControlledAnimationType"] {
            let anim = self.resolve_scalar_from(section, key, RulesTypeFamily::Animation, 0x80);
            self.rules_type_references.read_pointer(key, anim);
        }

        if let Some(resolved) =
            self.resolve_scalar_from(section, "IonCannonWarhead", RulesTypeFamily::Warhead, 0x80)
        {
            self.rules_ion_cannon_warhead = resolved.unwrap_or_default();
        }
        for (key, _) in DEFAULT_PARTICLE_SYSTEMS {
            let system =
                self.resolve_scalar_from(section, key, RulesTypeFamily::ParticleSystem, 0x80);
            self.rules_type_references.read_pointer(key, system);
        }
    }

    pub(super) fn allocate_radiation_references(&mut self, pass: &IniFile) {
        if let Some(section) = pass.section("Radiation") {
            let warhead =
                self.resolve_scalar_from(section, "RadSiteWarhead", RulesTypeFamily::Warhead, 0x80);
            self.rules_type_references
                .read_pointer("RadSiteWarhead", warhead);
        }
    }

    #[cfg(feature = "phobos")]
    pub(super) fn allocate_radiation_types(&mut self, pass: &IniFile) {
        if let Some(catalog) = self.phobos_radiation_types.as_mut() {
            catalog.apply_pass(pass);
        }
    }

    #[cfg(feature = "phobos")]
    pub(super) fn allocate_shield_types(&mut self, pass: &IniFile) {
        if let Some(catalog) = self.phobos_shield_types.as_mut() {
            catalog.apply_pass(pass);
        }
    }

    #[cfg(feature = "phobos")]
    pub(super) fn allocate_insignia_types(&mut self, pass: &IniFile) {
        if let Some(catalog) = self.phobos_insignia_types.as_mut() {
            catalog.apply_pass(pass);
        }
    }

    #[cfg(feature = "phobos")]
    pub(super) fn allocate_digital_display_types(&mut self, pass: &IniFile) {
        if let Some(catalog) = self.phobos_digital_display_types.as_mut() {
            catalog.apply_pass(pass);
        }
    }

    #[cfg(feature = "phobos")]
    pub(super) fn allocate_attach_effect_references(&mut self, pass: &IniFile) {
        let Some(list) = pass.section("AttachEffectTypes") else {
            return;
        };
        for key in list.physical_keys() {
            let Some(name) = list.read_name(key, 2048) else {
                continue;
            };
            let section = pass.section(name).or_else(|| {
                pass.section_names()
                    .into_iter()
                    .find(|candidate| candidate.eq_ignore_ascii_case(name))
                    .and_then(|candidate| pass.section(candidate))
            });
            let Some(section) = section else {
                continue;
            };
            for weapon_key in ["ExpireWeapon", "RevengeWeapon"] {
                if let Some(weapon) = section.read_type_name(weapon_key, 0x100) {
                    self.find_or_allocate(RulesTypeFamily::Weapon, weapon);
                }
            }
            if let Some(warhead) = section.read_type_name("ReflectDamage.Warhead", 0x100) {
                self.find_or_allocate(RulesTypeFamily::Warhead, warhead);
            }
        }
    }

    #[cfg(feature = "phobos")]
    pub(super) fn allocate_attach_effect_types(&mut self, pass: &IniFile) {
        let Some(mut catalog) = self.phobos_attach_effect_types.take() else {
            return;
        };
        catalog.apply_pass(pass);

        for entry in catalog.types() {
            for name in [
                entry.expire_weapon.as_deref(),
                entry.revenge_weapon.as_deref(),
            ]
            .into_iter()
            .flatten()
            {
                self.find_or_allocate(RulesTypeFamily::Weapon, name);
            }
            if let Some(name) = entry.reflect_damage_warhead.as_deref() {
                self.find_or_allocate(RulesTypeFamily::Warhead, name);
            }
        }
        self.phobos_attach_effect_types = Some(catalog);
    }

    pub(super) fn allocate_audio_visual_references(
        &mut self,
        pass: &IniFile,
        fixed_sounds: &SoundRegistry,
    ) {
        use crate::util::native_x87::MaskedX87Chop53 as X87;

        let Some(section) = pass.section("AudioVisual") else {
            return;
        };
        let ares_way = crate::rules::ares_switch::ares_way();

        self.rules_detail = self.rules_detail.read_pass(section);
        self.rules_global_sounds.read_pass(pass, fixed_sounds);

        self.rules_shroud_grow = section.read_bool("ShroudGrow", self.rules_shroud_grow);

        self.rules_drop_zone_radius =
            section.read_range("DropZoneRadius", self.rules_drop_zone_radius);

        self.rules_gravity = section.read_int("Gravity", self.rules_gravity);

        self.rules_shroud_rate = section.read_double_bits("ShroudRate", self.rules_shroud_rate);
        self.rules_fog_rate = section.read_double_bits("FogRate", self.rules_fog_rate);

        self.rules_ambient_change_rate =
            section.read_double_bits("AmbientChangeRate", self.rules_ambient_change_rate);
        self.rules_ambient_change_step =
            section.read_double_bits("AmbientChangeStep", self.rules_ambient_change_step);

        for (key, current) in ["ExtraUnitLight", "ExtraInfantryLight", "ExtraAircraftLight"]
            .into_iter()
            .zip(&mut self.rules_class_extra_lights)
        {
            let value = section.read_double(key, f64::from(*current / 1000));
            *current = X87::ftol_i32_low_masked(X87::mul(
                X87::load_f64(NativeF64Bits::from_bits(value.to_bits())),
                X87::load_i32(1000),
            ));
        }

        self.rules_line_trail_override = section.read_color_rgb(
            "LineTrailColorOverride",
            self.rules_line_trail_override,
            None,
        );

        self.rules_chrono_beam_color =
            section.read_color_rgb("ChronoBeamColor", self.rules_chrono_beam_color, None);
        self.rules_color_add_selectors.read_pass(section);
        for key in ["DropPodPuff", "VeinAttack", "Dig", "AtmosphereEntry"] {
            let resolved = self.resolve_scalar_from(section, key, RulesTypeFamily::Animation, 0x80);
            if key == "Dig" {
                self.rules_type_references
                    .read_pointer(key, resolved.clone());
            }

            if ares_way {
                self.ares_global_controls
                    .drop_pod
                    .locomotor
                    .read_audio_visual(key, resolved);
            }
        }
        let tree_fire =
            self.resolve_list_from(section, "TreeFire", RulesTypeFamily::Animation, 0x80);
        if ares_way && let Some(tree_fire) = tree_fire {
            self.ares_global_controls.forest_fire.tree_fire = tree_fire;
        }

        let on_fire = self.resolve_list_from(section, "OnFire", RulesTypeFamily::Animation, 0x80);
        self.rules_type_references.read_list("OnFire", on_fire);
        let _ = self.resolve_scalar_from(section, "Smoke", RulesTypeFamily::Animation, 0x80);
        let _ = self.resolve_scalar_from(section, "Smoke", RulesTypeFamily::Animation, 0x80);
        for key in ["SmallFire", "LargeFire"] {
            let _ = self.resolve_scalar_from(section, key, RulesTypeFamily::Animation, 0x80);
        }

        let webbed =
            self.resolve_scalar_from(section, "WebbedInfantry", RulesTypeFamily::Animation, 0x80);
        self.rules_type_references
            .read_pointer("WebbedInfantry", webbed);
    }

    pub(super) fn process_special_weapons(&mut self, pass: &IniFile) {
        let Some(section) = pass.section("SpecialWeapons") else {
            return;
        };
        for (key, family) in [
            ("NukeWarhead", RulesTypeFamily::Warhead),
            ("NukeProjectile", RulesTypeFamily::Projectile),
            ("NukeDown", RulesTypeFamily::Projectile),
            ("MutateWarhead", RulesTypeFamily::Warhead),
            ("MutateExplosionWarhead", RulesTypeFamily::Warhead),
            ("EMPulseWarhead", RulesTypeFamily::Warhead),
            ("EMPulseProjectile", RulesTypeFamily::Projectile),
        ] {

            let resolved = self.resolve_scalar_from(section, key, family, 0x80);
            self.rules_type_references.read_pointer(key, resolved);
        }
        self.process_warhead_family(pass);
    }
}
