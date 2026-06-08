use crate::rules::ini_parser::{IniSection, is_native_none_type_name};
use crate::rules::sound_ini::SoundRegistry;
use crate::util::native_x87::NativeF64Bits;

#[cfg(feature = "phobos")]
use super::PhobosOreGathering;
use super::WEAPON_SLOT_PRIMARY;
#[cfg(any(test, feature = "test-support"))]
use super::WEAPON_SLOT_SECONDARY;
use super::{BuildCategory, DOCK_CONTACT_LIMIT, FactoryType, HouseMasks, InfantryArt};
use super::{InfantryInfiltration, InfantryPips, ObjectCategory, ObjectType, PipScale};

impl ObjectType {
    pub(crate) fn threat_coefficients(&self) -> super::threat_coefficients::ThreatCoefficients {
        self.threat_coefficients
    }

    pub(crate) fn project_threat_coefficients(
        &mut self,
        coefficients: super::threat_coefficients::ThreatCoefficients,
    ) {
        self.threat_coefficients = coefficients;
    }

    #[cfg(feature = "phobos")]
    pub fn allows_airstrike(&self, is_building: bool) -> bool {
        self.allow_airstrike
            .unwrap_or(if is_building { self.can_c4 } else { true })
    }

    #[cfg(feature = "phobos")]
    pub fn allows_airstrike_weapon(&self, is_building: bool) -> bool {
        self.allow_airstrike.unwrap_or(if is_building {
            self.can_c4 && (!self.resource_destination || !self.resource_gatherer)
        } else {
            true
        })
    }

    pub(crate) fn bind_weapon_offsets(
        &mut self,
        offsets: &crate::rules::weapon_offsets::WeaponOffsets,
    ) {
        self.weapon_offsets = offsets.clone();
    }

    pub fn weapon_flh(&self, index: i32, use_elite: bool) -> crate::rules::flh::Flh {
        self.weapon_offsets.weapon(index, use_elite)
    }

    pub(crate) fn kratos_crawling(&self) -> crate::rules::kratos_crawling_flh::CrawlingFlh<'_> {
        self.weapon_offsets.kratos_crawling()
    }

    pub(crate) fn kratos_freeze(&self) -> &crate::rules::kratos_freeze::FreezeRules {
        &self.kratos_freeze
    }

    pub fn alternate_fire_flh(&self, port: usize) -> crate::rules::flh::Flh {
        self.weapon_offsets.alternate(port)
    }

    pub fn fly_pitch_speed(&self) -> f64 {
        f64::from_bits(self.pitch_speed.bits())
    }

    pub fn fly_roll_angle_radians(&self) -> f64 {
        f64::from_bits(self.roll_angle.bits())
    }

    pub fn fly_roll_angle_f32(&self) -> f32 {
        use crate::util::native_x87::X87Chop53 as X;

        X::load_f64(self.roll_angle)
            .ok()
            .and_then(|angle| X::store_f32(angle).ok())
            .map_or(0.0, |stored| f32::from_bits(stored.bits()))
    }

    pub fn fly_pitch_angle_radians(&self) -> f32 {
        self.pitch_angle.to_num::<f32>()
    }

    pub(crate) fn project_image_state(
        &mut self,
        state: &crate::rules::object_image::ObjectImageState,
    ) {
        self.image = state.image().to_string();
        self.shp_image_loads = state.shp_loads().to_vec();
        self.voxel_image_load = state.voxel_load().map(str::to_string);
        self.voxel_model_slots = state.model_slots.clone();
    }

    pub fn shp_image_loads(&self) -> &[crate::rules::object_image::ObjectImageLoad] {
        &self.shp_image_loads
    }

    pub fn voxel_image_load(&self) -> Option<&str> {
        self.voxel_image_load.as_deref()
    }

    pub(crate) fn additional_super_weapons(&self) -> &[String] {
        &self.additional_super_weapons
    }

    pub(crate) fn project_additional_super_weapons(&mut self, names: &[String]) {
        self.additional_super_weapons = names.to_vec();
    }

    #[cfg(feature = "phobos")]
    pub fn ore_gathering(&self) -> &PhobosOreGathering {
        &self.ore_gathering
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn project_ore_gathering(&mut self, gathering: &PhobosOreGathering) {
        self.ore_gathering = gathering.clone();
    }
    pub(crate) fn emp_rules(&self) -> Option<&crate::rules::ares_emp::EmpTypeRules> {
        self.emp.as_ref()
    }
    pub(crate) fn promotion_abilities(
        &self,
    ) -> Option<&crate::rules::ares_abilities::PromotionAbilities> {
        self.promotion_abilities.as_ref()
    }
    pub(crate) fn self_attach_effect(
        &self,
    ) -> Option<&crate::rules::ares_warhead::AttachEffectRules> {
        self.self_attach_effect.as_ref()
    }
    pub(crate) fn cloak_allowed(&self) -> bool {
        self.cloak_allowed
    }
    pub(crate) fn bind_ares_spotlight(
        &mut self,
        enabled: bool,
        options: crate::rules::ares_spotlight::SpotlightTypeRules,
    ) {
        self.has_spotlight = enabled;
        self.spotlight = options;
    }

    pub(crate) fn spotlight_rules(&self) -> crate::rules::ares_spotlight::SpotlightTypeRules {
        self.spotlight
    }

    pub(crate) fn driver_rules(&self) -> &crate::rules::ares_driver::DriverTypeRules {
        &self.driver
    }

    pub(crate) fn bounty_rules(&self) -> &crate::rules::ares_bounty::BountyTypeRules {
        &self.bounty
    }

    pub(crate) fn bind_bounty_rules(
        &mut self,
        bounty: &crate::rules::ares_bounty::BountyTypeRules,
    ) {
        self.bounty = bounty.clone();
    }

    pub fn aircraft_trailer(&self) -> &crate::rules::aircraft_trailer::AircraftTrailer {
        &self.aircraft_trailer
    }

    pub(crate) fn project_aircraft_trailer(
        &mut self,
        trailer: &crate::rules::aircraft_trailer::AircraftTrailer,
    ) {
        self.aircraft_trailer.clone_from(trailer);
    }

    pub(crate) fn aircraft_crashable_override(&self) -> Option<bool> {
        self.aircraft_crashable
    }

    pub(crate) fn ares_curtain_modifiers(&self) -> [NativeF64Bits; 2] {
        self.curtain_modifiers
    }

    pub(crate) fn crew_rules(&self) -> &crate::rules::ares_crew::CrewTypeRules {
        &self.crew
    }

    pub(crate) fn bind_crew_rules(&mut self, crew: &crate::rules::ares_crew::CrewTypeRules) {
        self.crew = crew.clone();
    }

    pub(crate) fn techno_combat(&self) -> &crate::rules::ares_techno_type::AresTechnoTypeRules {
        &self.techno_combat
    }

    pub(crate) fn ares_prerequisite_lists(
        &self,
    ) -> impl Iterator<Item = &[crate::rules::prerequisite::Prerequisite]> {
        std::iter::once(self.prerequisite.as_slice()).chain(
            self.techno_combat
                .prerequisites()
                .extra_lists()
                .iter()
                .map(Vec::as_slice),
        )
    }

    pub(crate) fn bind_techno_combat_rules(
        &mut self,
        rules: &crate::rules::ares_techno_type::AresTechnoTypeRules,
    ) {
        self.techno_combat = rules.clone();
    }

    pub(crate) fn cloak_power(&self) -> &crate::rules::ares_cloak_power::CloakPowerTypeRules {
        &self.cloak_power
    }

    pub(crate) fn bind_cloak_power_rules(
        &mut self,
        rules: &crate::rules::ares_cloak_power::CloakPowerTypeRules,
    ) {
        self.cloak_power = rules.clone();
    }

    pub fn cloaking_stages(&self, general: i32) -> i32 {
        self.cloak_power.cloaking_stages(general)
    }

    pub fn sensor_array_warn(&self) -> bool {
        self.cloak_power.sensor_array_warn()
    }

    pub(crate) fn cloak_sound_override(&self, decloak: bool) -> Option<Option<&str>> {
        self.cloak_sounds[usize::from(decloak)]
            .as_ref()
            .map(|cue| cue.as_deref())
    }

    pub(crate) fn bind_driver_rules(
        &mut self,
        driver: &crate::rules::ares_driver::DriverTypeRules,
    ) {
        self.driver = driver.clone();
    }

    pub(crate) fn bind_selection_group(&mut self, group: &str) {
        group.clone_into(&mut self.selection_group);
    }

    pub(crate) fn type_selection_key(&self) -> &str {
        if self.selection_group.is_empty() {
            &self.id
        } else {
            &self.selection_group
        }
    }

    pub(crate) fn bind_ares_techno_rules(
        &mut self,
        emp: Option<&crate::rules::ares_emp::EmpTypeRules>,
        abilities: Option<&crate::rules::ares_abilities::PromotionAbilities>,
        attachment: Option<&crate::rules::ares_warhead::AttachEffectRules>,
        cloak_allowed: bool,
        turret_rot_override: Option<i32>,
        aircraft_crashable: Option<bool>,
        curtain_modifiers: [NativeF64Bits; 2],
    ) {
        self.emp = emp.cloned();
        if crate::rules::ares_switch::ares_way() {
            self.promotion_abilities = abilities.cloned();
            self.self_attach_effect = attachment.cloned();
            self.cloak_allowed = cloak_allowed;
            self.turret_rot_override = turret_rot_override;
            self.aircraft_crashable = aircraft_crashable;
            self.curtain_modifiers = curtain_modifiers;
        }
    }

    pub(crate) fn script_conversion(
        &self,
    ) -> Option<&crate::rules::superweapon_type::DeliveryType> {
        self.convert_script.as_ref()
    }

    pub(crate) fn turret_rot_override(&self) -> Option<i32> {
        self.turret_rot_override
    }

    pub(crate) fn secondary_turn_rate(&self) -> i32 {
        self.turret_rot_override.unwrap_or(self.turret_rot)
    }

    pub(crate) fn bind_script_conversion(
        &mut self,
        target: Option<&crate::rules::superweapon_type::DeliveryType>,
    ) {
        self.convert_script = target.cloned();
    }

    pub(crate) fn bind_super_weapon_techno_rules(
        &mut self,
        retained: &crate::rules::superweapon_influence::TechnoSuperWeaponRules,
    ) {
        self.designator_range = retained.designator_range;
        self.inhibitor_range = retained.inhibitor_range;
        self.hunter_seeker_ignore = retained.hunter_seeker_ignore;
        self.chronoshift = retained.chronoshift;
    }

    pub(crate) fn ares_chronoshift(&self) -> crate::rules::superweapon_influence::ChronoshiftRules {
        self.chronoshift
    }

    pub(crate) fn hunter_seeker_ignored(&self) -> bool {
        self.hunter_seeker_ignore
    }

    pub(crate) fn designator_range(&self) -> Option<i32> {
        self.designator_range
    }

    pub(crate) fn inhibitor_range(&self) -> Option<i32> {
        self.inhibitor_range
    }

    pub(crate) fn surface_conversion(
        &self,
        water: bool,
    ) -> Option<&crate::rules::superweapon_type::DeliveryType> {
        if water {
            self.convert_water.as_ref()
        } else {
            self.convert_land.as_ref()
        }
    }

    pub(crate) fn bind_surface_conversions(
        &mut self,
        water: Option<&crate::rules::superweapon_type::DeliveryType>,
        land: Option<&crate::rules::superweapon_type::DeliveryType>,
    ) {
        self.convert_water = water.cloned();
        self.convert_land = land.cloned();
    }

    pub fn no_spawn_alt(&self) -> bool {
        self.no_spawn_alt_model.is_some()
    }

    pub fn no_spawn_alt_model(&self) -> Option<&str> {
        self.no_spawn_alt_model.as_deref()
    }

    pub fn visceroid(&self) -> bool {
        self.small_visceroid || self.large_visceroid
    }

    pub fn water_image(&self) -> Option<&str> {
        self.water_image.as_deref()
    }

    pub(crate) fn bind_water_image(&mut self, image: Option<&str>) {
        self.water_image = image.map(str::to_owned);
    }

    pub const fn nominal(&self) -> bool {
        self.nominal
    }

    pub(crate) const fn saboteur(&self) -> bool {
        self.saboteur
    }

    pub(crate) fn infiltration_rules(
        &self,
    ) -> &crate::rules::ares_infiltration::InfiltrationTypeRules {
        &self.infiltration
    }

    pub fn spy_reveals_production(&self) -> bool {
        self.infiltration.reveal_production
    }

    pub(crate) fn bind_infiltration_rules(
        &mut self,
        infiltration: &crate::rules::ares_infiltration::InfiltrationTypeRules,
    ) {
        self.infiltration = infiltration.clone();
    }

    pub(crate) fn building_type_ext(
        &self,
    ) -> &crate::rules::ares_building_type::BuildingTypeExtRules {
        &self.building_type_ext
    }

    pub fn ares_fake(&self) -> bool {
        self.building_type_ext.fake()
    }

    pub fn ares_firestorm_wall(&self) -> bool {
        self.building_type_ext.firestorm_wall
    }

    pub(crate) fn bind_building_type_ext(
        &mut self,
        ext: &crate::rules::ares_building_type::BuildingTypeExtRules,
    ) {
        self.building_type_ext = ext.clone();
    }

    pub(crate) fn complete_building_type_ext<'a>(
        &mut self,
        foundation_of: impl Fn(&str) -> Option<&'a crate::rules::foundation::Foundation>,
    ) {
        self.building_type_ext
            .complete_initialization(&self.id, &self.foundation, foundation_of);
    }

    pub(crate) fn ares_veterancy(&self) -> &crate::rules::ares_veterancy::VeterancyTypeRules {
        &self.veterancy
    }

    pub(crate) fn bind_ares_veterancy(
        &mut self,
        veterancy: &crate::rules::ares_veterancy::VeterancyTypeRules,
    ) {
        self.veterancy = veterancy.clone();
    }

    pub(crate) fn promotion_eva(&self, elite: bool) -> Option<&str> {
        self.promotion_eva[usize::from(elite)].as_deref()
    }

    pub(crate) fn bind_promotion_eva(&mut self, eva: [Option<String>; 2]) {
        self.promotion_eva = eva;
    }

    pub(crate) fn lost_eva(&self) -> Option<&str> {
        self.lost_eva.as_deref()
    }

    pub(crate) fn bind_lost_eva(&mut self, eva: Option<String>) {
        self.lost_eva = eva;
    }

    pub fn enemy_ui_name(&self) -> Option<&str> {
        self.techno_combat.presentation().enemy_ui_name()
    }

    pub fn slam_sound(&self) -> Option<Option<&str>> {
        self.building_type_ext.slam_sound()
    }

    pub(crate) fn bind_unit_lost_eva(&mut self, eva: Option<String>) {
        self.techno_combat.bind_unit_lost_eva(eva);
    }

    pub(crate) fn unit_lost_eva(&self) -> Option<Option<&str>> {
        self.techno_combat.unit_lost_eva()
    }

    pub(crate) fn academy(&self) -> &crate::rules::ares_veterancy::AcademyTypeRules {
        &self.academy
    }

    pub(crate) fn ares_production(&self) -> &crate::rules::ares_production::ProductionTypeRules {
        &self.production
    }

    pub(crate) fn bind_ares_production(
        &mut self,
        production: &crate::rules::ares_production::ProductionTypeRules,
    ) {
        self.production = production.clone();
    }

    pub fn ares_cursors(&self) -> &crate::rules::ares_mouse_cursor::TechnoCursors {
        &self.ares_cursors
    }

    pub(crate) fn bind_ares_cursors(
        &mut self,
        cursors: crate::rules::ares_mouse_cursor::TechnoCursors,
    ) {
        self.ares_cursors = cursors;
    }

    pub(crate) fn ares_production_mut(
        &mut self,
    ) -> &mut crate::rules::ares_production::ProductionTypeRules {
        &mut self.production
    }

    pub fn wall_build_speed_applies(&self) -> bool {
        self.category == ObjectCategory::Building
            && self.wall
            && self.production.build_time_speed().is_none()
    }

    pub(crate) fn bind_academy(
        &mut self,
        academy: &crate::rules::ares_veterancy::AcademyTypeRules,
    ) {
        self.academy = academy.clone();
    }

    pub const fn no_manual_fire(&self) -> bool {
        self.no_manual_fire
    }

    pub fn no_manual_unload(&self) -> bool {
        self.techno_combat.movement().no_manual_unload()
    }

    pub const fn keep_alive(&self) -> Option<bool> {
        self.keep_alive
    }

    pub fn built_at(&self) -> &[i32] {
        self.factory_owners.built_at()
    }

    pub fn factory_explicit_only(&self) -> bool {
        self.explicit_factory.explicit_only()
    }

    pub fn factory_owners(&self) -> &[crate::rules::ruleset::CountryIdx] {
        self.factory_owners.allowed()
    }

    pub fn forbidden_factory_owners(&self) -> &[crate::rules::ruleset::CountryIdx] {
        self.factory_owners.forbidden()
    }

    pub fn factory_owners_permanent(&self) -> bool {
        self.factory_owners.permanent()
    }

    pub fn factory_has_all_plans(&self) -> bool {
        self.factory_owners.has_all_plans()
    }

    pub fn custom_palette_name(&self) -> Option<&str> {
        self.custom_palette.as_deref()
    }

    pub(crate) fn project_custom_palette(&mut self, name: Option<&str>) {
        self.custom_palette = name.map(str::to_owned);
    }

    pub(crate) fn project_factory_owners(
        &mut self,
        state: &crate::rules::native_processing::AresFactoryOwners,
    ) {
        self.factory_owners.clone_from(state);
    }

    pub(crate) fn factory_owners_hash_state(&self) -> impl std::hash::Hash + '_ {
        (&self.factory_owners, &self.explicit_factory)
    }

    pub(crate) fn project_explicit_factory(
        &mut self,
        state: &crate::rules::native_processing::AresExplicitFactory,
    ) {
        self.explicit_factory.clone_from(state);
    }

    pub fn armor_id(&self) -> crate::rules::armor::ArmorId {
        self.armor_id
    }

    pub(crate) fn bind_armor(&mut self, armor: crate::rules::armor::ArmorId) {
        self.armor_id = armor;
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn shield_type(&self) -> Option<&str> {
        self.shield_type.as_deref()
    }

    #[cfg(feature = "phobos")]
    pub fn immune_to_crit(&self) -> bool {
        self.immune_to_crit
    }

    #[cfg(feature = "phobos")]
    pub fn veteran_crit_chance(&self) -> Option<f64> {
        self.veteran_crit_chance
    }

    #[cfg(feature = "phobos")]
    pub fn phobos_abilities(&self) -> &crate::rules::phobos_crit::PhobosAbilityFlags {
        &self.phobos_abilities
    }

    #[cfg(feature = "phobos")]
    pub fn digital_display_types(&self) -> &[String] {
        &self.digital_display_types
    }

    #[cfg(feature = "phobos")]
    pub fn attach_effect_attach_types(&self) -> &[String] {
        &self.attach_effect_attach_types
    }

    #[cfg(feature = "phobos")]
    pub fn attach_effect_duration_overrides(&self) -> &[i32] {
        &self.attach_effect_duration_overrides
    }

    #[cfg(feature = "phobos")]
    pub fn attach_effect_delays(&self) -> &[i32] {
        &self.attach_effect_delays
    }

    #[cfg(feature = "phobos")]
    pub fn attach_effect_initial_delays(&self) -> &[i32] {
        &self.attach_effect_initial_delays
    }

    #[cfg(feature = "phobos")]
    pub fn attach_effect_recreation_delays(&self) -> &[i32] {
        &self.attach_effect_recreation_delays
    }

    #[cfg(feature = "phobos")]
    pub fn digital_display_disable(&self) -> bool {
        self.digital_display_disable
    }

    #[cfg(feature = "phobos")]
    pub fn open_topped_use_transport_range_modifiers(&self) -> Option<bool> {
        self.open_topped_use_transport_range_modifiers
    }

    #[cfg(feature = "phobos")]
    pub fn digital_display_health_fake_at_disguise(&self) -> Option<bool> {
        self.digital_display_health_fake_at_disguise
    }

    #[cfg(feature = "phobos")]
    pub fn placement_preview(&self) -> bool {
        self.placement_preview
    }

    #[cfg(feature = "phobos")]
    pub fn placement_preview_shape(&self) -> Option<&str> {
        self.placement_preview_shape.as_deref()
    }

    #[cfg(feature = "phobos")]
    pub fn placement_preview_shape_frame(&self) -> Option<i32> {
        self.placement_preview_shape_frame
    }

    #[cfg(feature = "phobos")]
    pub fn placement_preview_offset(&self) -> [i32; 3] {
        self.placement_preview_offset
    }

    #[cfg(feature = "phobos")]
    pub fn placement_preview_remap(&self) -> bool {
        self.placement_preview_remap
    }

    #[cfg(feature = "phobos")]
    pub fn placement_preview_palette(&self) -> Option<&str> {
        self.placement_preview_palette.as_deref()
    }

    #[cfg(feature = "phobos")]
    pub fn placement_preview_translucency(
        &self,
    ) -> Option<crate::rules::phobos_placement_preview::Translucency> {
        self.placement_preview_translucency
    }

    pub const fn voxel_shadow_index(&self) -> i32 {
        self.voxel_shadow_index
    }

    pub(crate) fn set_voxel_shadow_index(&mut self, index: i32) {
        self.voxel_shadow_index = index;
    }

    pub const fn is_dropship(&self) -> bool {
        self.is_dropship
    }

    #[cfg(feature = "phobos")]
    pub(crate) const fn infantry_auto_deploy(&self) -> Option<bool> {
        self.infantry_auto_deploy
    }

    #[cfg(feature = "phobos")]
    pub(crate) const fn prone_speed(&self) -> Option<f64> {
        self.prone_speed
    }

    #[cfg(feature = "phobos")]
    pub(crate) const fn fly_no_wobbles(&self) -> Option<bool> {
        self.fly_no_wobbles
    }

    #[cfg(feature = "phobos")]
    pub(crate) const fn laser_target_color(&self) -> Option<i32> {
        self.laser_target_color
    }

    #[cfg(feature = "phobos")]
    pub(crate) const fn airstrike_line_color(&self) -> Option<[u8; 3]> {
        self.airstrike_line_color
    }

    pub const fn building_light(&self) -> crate::rules::building_light::BuildingLightRules {
        self.building_light
    }

    pub(crate) fn project_building_light(
        &mut self,
        light: crate::rules::building_light::BuildingLightRules,
    ) {
        self.building_light = light;
    }

    pub fn building_upgrade(&self) -> &crate::rules::building_upgrade::BuildingUpgradeRules {
        &self.building_upgrade
    }

    pub(crate) fn project_building_upgrade(
        &mut self,
        upgrade: crate::rules::building_upgrade::BuildingUpgradeRules,
    ) {
        self.building_upgrade = upgrade;
    }

    pub(crate) const fn carries_crate(&self) -> bool {
        self.carries_crate
    }

    pub const fn has_radial_indicator(&self) -> bool {
        self.has_radial_indicator
    }

    pub const fn concentric_radial_indicator(&self) -> bool {
        self.concentric_radial_indicator
    }

    #[cfg(feature = "phobos")]
    pub fn is_power_plant_enhancer(&self) -> bool {
        !self.power_plant_enhancer_power_plants.is_empty()
            && (self.power_plant_enhancer_amount != 0 || self.power_plant_enhancer_factor != 1.0)
    }

    #[cfg(feature = "phobos")]
    pub fn power_plant_enhancer_enhances(&self, building_type: &str) -> bool {
        self.power_plant_enhancer_power_plants
            .iter()
            .any(|name| name.eq_ignore_ascii_case(building_type))
    }

    #[cfg(feature = "phobos")]
    pub const fn power_plant_enhancer_range(&self) -> i32 {
        self.power_plant_enhancer_range
    }

    #[cfg(feature = "phobos")]
    pub(crate) const fn power_plant_enhancer_amount(&self) -> i32 {
        self.power_plant_enhancer_amount
    }

    #[cfg(feature = "phobos")]
    pub(crate) const fn power_plant_enhancer_factor(&self) -> f32 {
        self.power_plant_enhancer_factor
    }

    #[cfg(feature = "phobos")]
    pub(crate) const fn power_plant_enhancer_max_count(&self) -> i32 {
        self.power_plant_enhancer_max_count
    }

    #[cfg(feature = "phobos")]
    pub(crate) const fn power_plant_damage_factor(&self) -> f64 {
        self.power_plant_damage_factor
    }

    pub fn building_sensor_range(
        &self,
        gap_supercharged: bool,
        weapon_range: Option<i32>,
        ares: bool,
        npatch: bool,
    ) -> i32 {

        if ares && let Some(radius) = self.techno_combat.presentation().radial_indicator_radius() {
            return radius;
        }
        if self.psychic_detection_radius > 0 {
            self.psychic_detection_radius
        } else if self.gap_generator {
            if gap_supercharged {
                self.super_gap_radius_in_cells
            } else {
                self.gap_radius_in_cells
            }
        } else if ares && self.sensor_array {

            i32::from(self.sensors_sight)
        } else if (self.sensor_array && !npatch) || self.cloak_generator {
            i32::from(self.cloak_radius_in_cells)
        } else {
            weapon_range
                .filter(|range| *range > 0)
                .map_or(0, |range| range / 256)
        }
    }

    pub fn ares_techno_radial_radius(&self, weapon_range: Option<i32>) -> i32 {
        if let Some(radius) = self.techno_combat.presentation().radial_indicator_radius() {
            radius
        } else if self.gap_generator {
            self.gap_radius_in_cells
        } else {
            weapon_range
                .filter(|range| *range > 0)
                .map_or(0, |range| range >> 8)
        }
    }

    pub const fn attacks_friendlies(&self) -> bool {
        self.attack_friendlies
    }

    pub const fn pip_wrap(&self) -> i32 {
        self.pip_wrap
    }

    pub const fn absorbs_passengers(&self) -> bool {
        self.unit_absorb || self.infantry_absorb
    }

    pub const fn ares_passengers_by_size(&self) -> bool {
        self.ares_passengers_by_size
    }

    pub const fn pips_draw_for_all(&self) -> bool {
        self.pips_draw_for_all
    }

    pub const fn pip(&self) -> u32 {
        self.infantry_pips.pip
    }

    pub const fn occupy_pip(&self) -> u32 {
        self.infantry_pips.occupy_pip
    }

    pub(crate) fn project_infantry_pips(&mut self, pips: InfantryPips) {
        self.infantry_pips = pips;
    }

    pub(crate) fn project_infantry_art(&mut self, art: InfantryArt) {
        self.crawls = art.crawls;
        [
            self.fire_up_frame,
            self.fire_prone_frame,
            self.secondary_fire_frame,
            self.secondary_prone_frame,
        ] = art.discharge_frames;
    }

    pub(crate) fn project_infantry_sequence_bank(
        &mut self,
        bank: &crate::rules::infantry_sequence::InfantrySequenceBank,
    ) {
        self.infantry_sequence_bank = Some(bank.clone());
    }

    pub(crate) fn infantry_sequence_bank(
        &self,
    ) -> Option<&crate::rules::infantry_sequence::InfantrySequenceBank> {
        self.infantry_sequence_bank.as_ref()
    }

    pub(crate) fn bind_sequence_sounds(&mut self, sounds: &crate::rules::sound_ini::SoundRegistry) {
        self.sequence_sounds = self
            .infantry_sequence_bank
            .as_ref()
            .map(|bank| bank.bound_sounds(sounds))
            .unwrap_or_default();
    }

    pub fn sequence_sounds(
        &self,
        action: i32,
    ) -> impl Iterator<Item = &crate::rules::infantry_sequence::SequenceSound> {
        self.sequence_sounds
            .iter()
            .filter(move |sound| i32::from(sound.action) == action)
    }

    pub(crate) fn project_infantry_infiltration(&mut self, flags: InfantryInfiltration) {
        self.infiltrate = flags.infiltrate;
        self.c4 = flags.c4;
        self.engineer = flags.engineer;
        self.agent = flags.agent;

        self.thief = flags.thief.unwrap_or(self.thief);
        self.vehicle_thief = flags.vehicle_thief.unwrap_or(self.vehicle_thief);
    }

    pub fn pip_max(&self, rules: &crate::rules::ruleset::RuleSet) -> i32 {

        if self.category == ObjectCategory::Building {
            let cap = i32::from(self.foundation.dimensions().0) * 60 / 8;
            match self.pip_scale {
                PipScale::Tiberium => {
                    let held = if self.weeder {
                        rules.general.weed_capacity
                    } else {
                        self.storage
                    };
                    return if held < 0 { 0 } else { held.min(cap) };
                }
                PipScale::Power => return cap,
                _ => {}
            }
        }

        match self.pip_scale {
            PipScale::None => 0,
            PipScale::Ammo => self.ammo,
            PipScale::Tiberium => {
                if self.category == ObjectCategory::Infantry {
                    3
                } else {
                    5
                }
            }
            PipScale::Passengers => self.passengers,
            PipScale::Power => 10,

            PipScale::MindControl if rules.ares() => {
                let mind_damage = |slot| {
                    self.weapon_at(slot)
                        .and_then(|name| rules.weapon(name))
                        .filter(|weapon| {
                            weapon
                                .warhead
                                .as_deref()
                                .and_then(|warhead| rules.warhead(warhead))
                                .is_some_and(|warhead| warhead.mind_control)
                        })
                        .map_or(0, |weapon| weapon.damage)
                };
                let primary = mind_damage(0);
                if primary > 0 { primary } else { mind_damage(1) }
            }

            PipScale::MindControl => self
                .weapon_at(0)
                .and_then(|name| rules.weapon(name))
                .map_or(0, |weapon| weapon.damage),
        }
    }

    pub const fn factory_rtti(&self) -> i32 {
        self.factory_rtti
    }

    pub const fn has_factory(&self) -> bool {
        self.factory_rtti != 0
    }

    pub const fn factory_type(&self) -> Option<FactoryType> {
        FactoryType::from_rtti(self.factory_rtti)
    }

    pub(crate) fn target_coord_offset(&self) -> [i32; 3] {
        self.target_coord_offset
    }

    pub(crate) fn set_target_coord_offset(&mut self, offset: [i32; 3]) {
        debug_assert_eq!(self.category, ObjectCategory::Building);
        self.target_coord_offset = offset;
    }

    pub(crate) fn set_half_damage_smoke_locations(
        &mut self,
        location1: [i32; 3],
        location2: [i32; 3],
    ) {
        debug_assert_eq!(self.category, ObjectCategory::Building);
        self.half_damage_smoke_location1 = location1;
        self.half_damage_smoke_location2 = location2;
    }

    pub fn voice_harvest(&self) -> Option<&str> {
        self.voice_harvest.as_deref()
    }

    pub fn voice_move(&self) -> &[String] {
        &self.voice_move
    }

    pub fn voice_enter(&self) -> Option<&str> {
        self.voice_enter.as_deref()
    }

    pub fn voice_capture(&self) -> Option<&str> {
        self.voice_capture.as_deref()
    }

    pub fn voice_attack(&self) -> &[String] {
        &self.voice_attack
    }

    pub fn voice_attack_override(&self, weapon_index: i32, elite: bool) -> Option<&str> {
        self.voice_attack_overrides[usize::from(weapon_index != 0) * 2 + usize::from(elite)]
            .as_deref()
    }

    pub(crate) fn bind_order_voice_references(
        &mut self,
        section: Option<&IniSection>,
        sounds: &SoundRegistry,
    ) {
        self.voice_move = section.map_or_else(Vec::new, |section| {
            sounds.read_rules_sound_list(section, "VoiceMove")
        });
        self.voice_attack = section.map_or_else(Vec::new, |section| {
            sounds.read_rules_sound_list(section, "VoiceAttack")
        });
        self.voice_enter =
            section.and_then(|section| sounds.read_rules_reference(section, "VoiceEnter", None));
        self.voice_capture =
            section.and_then(|section| sounds.read_rules_reference(section, "VoiceCapture", None));
        self.voice_attack_overrides = [
            "VoicePrimaryWeaponAttack",
            "VoicePrimaryEliteWeaponAttack",
            "VoiceSecondaryWeaponAttack",
            "VoiceSecondaryEliteWeaponAttack",
        ]
        .map(|key| section.and_then(|section| sounds.read_rules_reference(section, key, None)));
        if crate::rules::ares_switch::ares_way() {
            self.ares_voice_repair = section
                .and_then(|section| sounds.read_rules_reference(section, "VoiceRepair", None));
        }
    }

    pub(crate) fn ares_voice_repair(&self) -> Option<&str> {
        self.ares_voice_repair.as_deref()
    }

    pub fn voice_deploy(&self) -> Option<&str> {
        self.voice_deploy.as_deref()
    }

    pub fn voice_undeploy(&self) -> Option<&str> {
        self.voice_undeploy.as_deref()
    }

    pub(crate) fn bind_deploy_voice_references(
        &mut self,
        section: Option<&IniSection>,
        sounds: &SoundRegistry,
    ) {
        self.voice_harvest =
            section.and_then(|section| sounds.read_rules_reference(section, "VoiceHarvest", None));
        self.voice_deploy =
            section.and_then(|section| sounds.read_rules_reference(section, "VoiceDeploy", None));
        self.voice_undeploy =
            section.and_then(|section| sounds.read_rules_reference(section, "VoiceUndeploy", None));
    }

    pub fn damage_sound(&self) -> Option<&str> {
        self.damage_sound.as_deref()
    }

    pub fn secret_lab(&self) -> &crate::rules::secret_lab::SecretLabRules {
        &self.secret_lab
    }

    pub(crate) fn set_secret_lab(&mut self, rules: crate::rules::secret_lab::SecretLabRules) {
        self.secret_lab = rules;
    }

    pub fn create_sound(&self) -> Option<&str> {
        self.create_sound.as_deref()
    }

    pub(crate) fn bind_scalar_sound_references(
        &mut self,
        section: Option<&IniSection>,
        sounds: &SoundRegistry,
    ) {
        self.create_sound =
            section.and_then(|section| sounds.read_rules_reference(section, "CreateSound", None));
        self.damage_sound =
            section.and_then(|section| sounds.read_rules_reference(section, "DamageSound", None));

        self.mind_cleared_sound = section
            .and_then(|section| sounds.read_rules_reference(section, "MindClearedSound", None));

        if !crate::rules::ares_switch::ares_way() {
            return;
        }
        for (slot, key) in ["Promote.VeteranSound", "Promote.EliteSound"]
            .into_iter()
            .enumerate()
        {

            self.promotion_sounds[slot] =
                section.and_then(|section| sounds.read_ares_reference(section, key));
        }
        for (slot, key) in ["CloakSound", "DecloakSound"].into_iter().enumerate() {

            self.cloak_sounds[slot] =
                section.and_then(|section| sounds.read_ares_reference(section, key));
        }
        for (slot, key) in ["VehicleThief.EnterSound", "VehicleThief.LeaveSound"]
            .into_iter()
            .enumerate()
        {

            self.vehicle_thief_sounds[slot] = section
                .and_then(|section| sounds.read_ares_reference(section, key))
                .flatten();
        }
        self.techno_combat.bind_sound_references(section, sounds);
        if self.category == ObjectCategory::Building {
            self.building_type_ext
                .bind_sound_references(section, sounds);
        }
    }

    pub(crate) fn promotion_sound_override(&self, elite: bool) -> Option<Option<&str>> {
        self.promotion_sounds[usize::from(elite)]
            .as_ref()
            .map(|cue| cue.as_deref())
    }

    pub(crate) fn vehicle_thief_sound(&self, leaving: bool) -> Option<&str> {
        self.vehicle_thief_sounds[usize::from(leaving)].as_deref()
    }

    pub(crate) fn sound_names(&self) -> impl Iterator<Item = &str> {
        let lists = [
            &self.voice_select,
            &self.voice_select_enslaved,
            &self.voice_select_deactivated,
            &self.voice_move,
            &self.voice_attack,
            &self.voice_die,
            &self.die_sounds,
            &self.move_sound,
            &self.voice_comment,
            &self.voice_feedback,
            &self.voice_special_attack,
        ];
        let scalars = [
            &self.voice_harvest,
            &self.voice_deploy,
            &self.voice_undeploy,
            &self.voice_enter,
            &self.voice_capture,
            &self.ares_voice_repair,
            &self.create_sound,
            &self.damage_sound,
            &self.crashing_sound,
            &self.voice_crashing,
            &self.sinking_sound,
            &self.voice_sinking,
            &self.voice_falling,
            &self.turret_rotate_sound,
            &self.activate_sound,
            &self.deactivate_sound,
            &self.ambient_sound,
            &self.impact_water_sound,
            &self.impact_land_sound,
            &self.crush_sound,
            &self.deploy_sound,
            &self.buildup_sound,
            &self.working_sound,
            &self.not_working_sound,
            &self.undeploy_sound,
            &self.enter_water_sound,
            &self.leave_water_sound,
            &self.packup_sound,
            &self.enter_transport_sound,
            &self.leave_transport_sound,
            &self.chrono_in_sound,
            &self.chrono_out_sound,
            &self.mind_cleared_sound,
            &self.aux_sound1,
            &self.aux_sound2,
        ];
        let overrides = self
            .promotion_sounds
            .iter()
            .chain(&self.cloak_sounds)
            .flatten();
        let airstrike_voices = [false, true]
            .into_iter()
            .filter_map(|abort| self.techno_combat().presentation().airstrike_voice(abort))
            .flatten();
        lists
            .into_iter()
            .flatten()
            .map(String::as_str)
            .chain(
                scalars
                    .into_iter()
                    .chain(&self.voice_attack_overrides)
                    .chain(&self.vehicle_thief_sounds)
                    .chain(overrides)
                    .filter_map(|name| name.as_deref()),
            )
            .chain(airstrike_voices)
            .chain(
                self.sequence_sounds
                    .iter()
                    .map(|sound| sound.sound_id.as_str()),
            )
    }

    pub fn weapon_record_count(&self) -> usize {
        self.weapon_list.len()
    }

    pub fn weapon_at(&self, index: usize) -> Option<&str> {
        self.weapon_list.get(index).and_then(|slot| slot.as_deref())
    }

    pub fn elite_weapon_at(&self, index: usize) -> Option<&str> {
        self.elite_weapon_list
            .get(index)
            .and_then(|slot| slot.as_deref())
    }

    pub fn primary(&self) -> Option<&str> {
        self.weapon_at(WEAPON_SLOT_PRIMARY)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn secondary(&self) -> Option<&str> {
        self.weapon_at(WEAPON_SLOT_SECONDARY)
    }

    pub fn can_attack_move(&self) -> bool {
        matches!(
            self.category,
            ObjectCategory::Infantry | ObjectCategory::Vehicle
        ) && !self.prevent_attack_move
            && self
                .primary()
                .is_some_and(|primary| !is_native_none_type_name(primary))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn elite_primary(&self) -> Option<&str> {
        self.elite_weapon_at(WEAPON_SLOT_PRIMARY)
    }

    #[cfg(test)]
    pub fn elite_secondary(&self) -> Option<&str> {
        self.elite_weapon_at(WEAPON_SLOT_SECONDARY)
    }

    pub const BUILDING_FACING: u8 = 0;

    pub fn gdi_barracks(&self) -> bool {
        self.gdi_barracks
    }

    pub fn armory(&self) -> bool {
        self.armory
    }

    pub fn nod_barracks(&self) -> bool {
        self.nod_barracks
    }

    pub fn yuri_barracks(&self) -> bool {
        self.yuri_barracks
    }

    pub fn flight_level(&self, general_flight_level: i32) -> i32 {
        if self.flight_level == -1 {
            general_flight_level
        } else {
            self.flight_level
        }
    }

    pub fn owner_mask(&self, rules: &crate::rules::ruleset::RuleSet) -> u32 {
        self.house_masks(rules).owner
    }

    pub(crate) fn required_houses_mask(&self, rules: &crate::rules::ruleset::RuleSet) -> u32 {
        self.house_masks(rules).required
    }

    pub(crate) fn forbidden_houses_mask(&self, rules: &crate::rules::ruleset::RuleSet) -> u32 {
        self.house_masks(rules).forbidden
    }

    fn house_masks(&self, rules: &crate::rules::ruleset::RuleSet) -> HouseMasks {
        debug_assert!(
            !crate::util::debug_checks::live_read_check_enabled()
                || self.house_masks == HouseMasks::derive(self, rules),
            "{}: house masks projected against another Country registry",
            self.id
        );
        self.house_masks
    }

    pub(crate) fn project_house_masks(&mut self, masks: HouseMasks) {
        self.house_masks = masks;
    }

    #[inline]
    pub(crate) fn resolved_weapons(&self) -> &crate::rules::ruleset::TypeWeapons {
        &self.resolved_weapons
    }

    pub(crate) fn project_resolved_weapons(&mut self, weapons: crate::rules::ruleset::TypeWeapons) {
        self.resolved_weapons = weapons;
    }

    pub(crate) fn resolved_debris(&self) -> &crate::rules::ruleset::ResolvedDebris {
        &self.resolved_debris
    }

    pub(crate) fn project_resolved_debris(
        &mut self,
        debris: crate::rules::ruleset::ResolvedDebris,
    ) {
        self.resolved_debris = debris;
    }

    pub(crate) fn silo_damage(&self, rules: &crate::rules::ruleset::RuleSet) -> bool {
        debug_assert!(
            !crate::util::debug_checks::live_read_check_enabled()
                || self.silo_damage == self.art_silo_damage(rules.art()),
            "{}: SiloDamage projected from another ART",
            self.id
        );
        self.silo_damage
    }

    pub(crate) fn occupants_fire(&self) -> bool {
        self.can_occupy_fire || self.ra2_occupy_fire
    }

    pub(crate) fn project_silo_damage(&mut self, art: &crate::rules::art_data::ArtRegistry) {
        self.silo_damage = self.art_silo_damage(art);
    }

    fn art_silo_damage(&self, art: &crate::rules::art_data::ArtRegistry) -> bool {
        art.resolve_metadata_entry(&self.id, &self.image)
            .is_some_and(|entry| entry.silo_damage)
    }

    pub fn planned_for_side(&self, side_index: i32) -> bool {
        self.ai_base_planning_side == -1 || self.ai_base_planning_side == side_index
    }

    pub fn dock_contact_capacity(&self) -> u32 {
        self.number_of_docks.clamp(1, DOCK_CONTACT_LIMIT) as u32
    }

    pub fn is_1x1_with_undeploy(&self) -> bool {
        self.undeploys_into.is_some() && self.foundation.dimensions() == (1, 1)
    }

    pub(crate) fn power_drain(&self) -> i32 {
        if self.power < 0 {
            self.power.wrapping_neg()
        } else {
            0
        }
    }

    pub fn can_toggle_power(&self) -> bool {
        self.toggle_power && (self.power_drain() > 0 || self.powered)
    }

    pub fn band_selectable(&self) -> bool {
        self.building_type_ext
            .mass_selectable(self.is_1x1_with_undeploy())
    }

    pub fn factor_slot(&self) -> usize {
        match self.category {
            ObjectCategory::Infantry => 0,
            ObjectCategory::Vehicle => 1,
            ObjectCategory::Aircraft => 2,
            ObjectCategory::Building if self.build_cat == Some(BuildCategory::Combat) => 4,
            ObjectCategory::Building => 3,
        }
    }

    pub fn build_const_eligible(&self) -> bool {
        self.build_const_eligible
    }

    pub fn base_reservation_writer_eligible(&self) -> bool {
        if let Some(normal) = self.building_type_ext.ai_base_normal {
            return self.category == ObjectCategory::Building && normal;
        }
        self.category == ObjectCategory::Building
            && (self.undeploys_into.is_none() || !self.resource_gatherer)
            && !self.is_1x1_with_undeploy()
    }

    pub fn emits_damage_spark(&self) -> bool {
        self.damage_sparks
    }

    pub fn has_rally_line(&self) -> bool {
        matches!(
            self.factory_type(),
            Some(FactoryType::InfantryType | FactoryType::UnitType)
        ) || self.unit_repair
            || self.cloning
            || self.ares_cloning_facility()
    }

    fn ares_cloning_facility(&self) -> bool {
        self.production.cloning_facility()
    }
}
