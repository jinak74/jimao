use crate::rules::object_type::ObjectCategory;

use super::RuleSet;

impl RuleSet {

    pub fn type_selection_key<'a>(&'a self, category: ObjectCategory, type_id: &'a str) -> &'a str {
        if self.ares
            && let Some(object) = self.object_in_category(category, type_id)
        {
            return object.type_selection_key();
        }
        type_id
    }

    pub fn type_select_uses_deploy(&self) -> bool {
        if self.ares {
            self.ares_global_controls.type_select_use_deploy()
        } else {
            !self.npatch_fixes()
        }
    }

    pub fn prism_support_modifier(&self) -> i32 {
        if self.npatch_fixes() {
            self.general.prism_support.npatch_modifier
        } else {
            self.general.prism_support.modifier
        }
    }

    pub(crate) fn ares_chrono_infantry_crush(&self) -> bool {
        self.ares_global_controls.chrono_infantry_crush()
    }

    pub(crate) fn ares_general(&self) -> &crate::rules::native_processing::AresGeneralRules {
        self.ares_global_controls.general()
    }

    pub fn ares_enemy_wrench(&self) -> bool {
        self.ares_global_controls.general().enemy_wrench()
    }

    pub fn ares_enemy_insignia(&self) -> bool {
        self.ares_global_controls.general().enemy_insignia()
    }

    pub(crate) fn ares_random_crate_money(&self) -> i32 {
        self.ares_global_controls.random_crate_money()
    }

    pub(crate) fn ares_repair_stop_on_insufficient_funds(&self) -> bool {
        self.ares_global_controls
            .repair_stop_on_insufficient_funds()
    }

    pub(crate) fn bounty_rules(&self) -> &crate::rules::ares_bounty::BountyGlobalRules {
        self.ares_global_controls.bounty()
    }

    pub fn ares_cloak_power(&self) -> &crate::rules::ares_cloak_power::CloakPowerGlobalRules {
        self.ares_global_controls.cloak_power()
    }

    pub(crate) fn ares_veterancy(&self) -> &crate::rules::ares_veterancy::VeterancyGlobalRules {
        self.ares_global_controls.veterancy()
    }

    pub fn ares_mouse_cursors(&self) -> &crate::rules::ares_mouse_cursor::MouseCursors {
        &self.ares_mouse_cursors
    }

    pub fn ares_super_weapon_cursors(
        &self,
        id: &str,
    ) -> Option<crate::rules::ares_mouse_cursor::SuperWeaponCursors> {
        let sw = self.super_weapon(id)?;
        (sw.kind.has_ares_handler()
            || sw
                .action
                .as_deref()
                .is_some_and(|action| action.eq_ignore_ascii_case("Custom")))
        .then(|| {
            self.ares_super_weapon_cursors
                .get(&sw.id.to_ascii_uppercase())
                .copied()
                .unwrap_or_default()
        })
    }

    pub fn ares_toggle_power_allowed(&self) -> bool {
        self.ares_building_globals().toggle_power_allowed
    }

    pub(crate) fn ares_techno_combat(
        &self,
    ) -> &crate::rules::ares_techno_type::TechnoCombatGlobalRules {
        self.ares_global_controls.techno_combat()
    }

    pub(crate) fn ares_building_globals(
        &self,
    ) -> &crate::rules::ares_building_type::BuildingGlobalRules {
        self.ares_global_controls.building()
    }

    pub(crate) fn ares_warhead_globals(&self) -> &crate::rules::ares_warhead::WarheadGlobalRules {
        self.ares_global_controls.warhead()
    }

    pub(crate) fn ares_tiberium_globals(
        &self,
    ) -> &crate::rules::ares_tiberium::TiberiumGlobalRules {
        self.ares_global_controls.tiberium()
    }

    pub(crate) fn ares_firestorm_globals(
        &self,
    ) -> &crate::rules::ares_firestorm::FirestormGlobalRules {
        self.ares_global_controls.firestorm()
    }

    pub(crate) fn hunter_seeker_buildings(&self) -> &[String] {
        self.ares_global_controls.hunter_seeker_buildings()
    }

    pub(crate) fn ares_drop_pod(&self) -> &crate::rules::superweapon_type::AresDropPodGlobalRules {
        self.ares_global_controls.drop_pod()
    }

    pub(crate) fn forest_fire(&self) -> &crate::rules::terrain_object_type::ForestFireRules {
        self.ares_global_controls.forest_fire()
    }

    pub fn ares_ai_bypasses_build_limit(&self, difficulty_index: usize) -> bool {
        if self.ares {
            self.ares_global_controls
                .ai_bypasses_build_limit(difficulty_index)
        } else {
            false
        }
    }

    pub(crate) fn ares_emp_ai_recover_mission(
        &self,
    ) -> Option<crate::rules::mission_data::MissionType> {
        if self.ares {
            self.ares_global_controls.emp_ai_recover_mission()
        } else {
            None
        }
    }

    pub(crate) fn bind_emp_sparkles(&mut self, name: Option<String>) {
        self.emp_sparkles = name;
    }
    pub(crate) fn emp_sparkles(&self) -> Option<&str> {
        self.emp_sparkles.as_deref()
    }

    pub(crate) fn reveal_trigger_radius(&self) -> i32 {
        self.reveal_trigger_radius
    }

    pub fn overlay_registry(&self) -> &crate::rules::overlay_types::OverlayTypeRegistry {
        &self.overlay_registry
    }

    pub fn retain_overlay_registry(
        &self,
    ) -> std::sync::Arc<crate::rules::overlay_types::OverlayTypeRegistry> {
        std::sync::Arc::clone(&self.overlay_registry)
    }
}

impl RuleSet {

    #[cfg(feature = "phobos")]
    pub fn insignia_types(&self) -> &crate::rules::insignia_type::InsigniaTypeCatalog {
        &self.insignia_types
    }

    #[cfg(feature = "phobos")]
    pub fn phobos_draw_globals(&self) -> &crate::rules::insignia_type::PhobosDrawGlobals {
        &self.phobos_draw_globals
    }

    #[cfg(feature = "phobos")]
    pub fn shield_type(&self, name: &str) -> Option<&crate::rules::phobos_shields::ShieldType> {
        self.shield_types.entry(name)
    }

    #[cfg(feature = "phobos")]
    pub fn shield_globals(&self) -> &crate::rules::phobos_shields::ShieldGlobals {
        &self.shield_globals
    }

    #[cfg(feature = "phobos")]
    pub fn invulnerability_globals(
        &self,
    ) -> &crate::rules::invulnerability_rules::InvulnerabilityGlobals {
        &self.invulnerability_globals
    }

    #[cfg(feature = "phobos")]
    pub fn crit_globals(&self) -> &crate::rules::phobos_crit::CritGlobals {
        &self.crit_globals
    }

    #[cfg(feature = "phobos")]
    pub fn digital_display_types(
        &self,
    ) -> &crate::rules::digital_display::DigitalDisplayTypeCatalog {
        &self.digital_display_types
    }

    #[cfg(feature = "phobos")]
    pub fn attach_effect_types(&self) -> &crate::rules::attach_effect::AttachEffectTypeCatalog {
        &self.attach_effect_types
    }

    #[cfg(feature = "phobos")]
    pub fn attach_effect_globals(&self) -> &crate::rules::attach_effect::AttachEffectGlobals {
        &self.attach_effect_globals
    }

    #[cfg(feature = "phobos")]
    pub fn country_attach_effect_types(&self, id: &str) -> &[String] {
        self.country_rules(id)
            .map_or(&[], |country| country.attach_effect_attach_types.as_slice())
    }

    #[cfg(feature = "phobos")]
    pub fn digital_display_globals(&self) -> &crate::rules::digital_display::DigitalDisplayGlobals {
        &self.digital_display_globals
    }

    #[cfg(feature = "phobos")]
    pub fn digital_display_indices<'a>(
        &'a self,
        object: &'a crate::rules::object_type::ObjectType,
    ) -> impl Iterator<Item = usize> + 'a {
        let explicit = object.digital_display_types();
        let names: &[String] = if !explicit.is_empty() {
            explicit
        } else {
            match object.category {
                crate::rules::object_type::ObjectCategory::Building => {
                    &self.digital_display_globals.buildings_default
                }
                crate::rules::object_type::ObjectCategory::Infantry => {
                    &self.digital_display_globals.infantry_default
                }
                crate::rules::object_type::ObjectCategory::Vehicle => {
                    &self.digital_display_globals.vehicles_default
                }
                crate::rules::object_type::ObjectCategory::Aircraft => {
                    &self.digital_display_globals.aircraft_default
                }
            }
        };
        names
            .iter()
            .filter_map(|name| self.digital_display_types.index_of(name))
    }

    #[cfg(feature = "phobos")]
    pub fn placement_preview_globals(
        &self,
    ) -> &crate::rules::phobos_placement_preview::PlacementPreviewGlobals {
        &self.placement_preview_globals
    }

    pub fn skirmish_colors(&self) -> crate::rules::skirmish_colors::SkirmishColorMode {
        self.skirmish_color_mode
    }
}
