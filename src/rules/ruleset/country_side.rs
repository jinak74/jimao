use crate::rules::native_processing::house_type_index_of_name;
use crate::rules::object_type::{BuildCategory, ObjectCategory, ObjectType};
use crate::rules::warhead_type::WarheadType;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};

use super::{
    CountryDifficultyBiases, CountryIdx, CountryRules, RuleSet, STOCK_UNKNOWN_INSIGNIA, SideIdx,
};

impl RuleSet {

    pub fn country_starts_veteran(&self, country: &str, object: &ObjectType) -> bool {
        self.country_rules(country)
            .is_some_and(|rules| rules.veteran_types.contains(object.category, &object.id))
    }

    pub fn country_multiplay(&self, id: &str) -> bool {
        self.country_rules(id)
            .is_some_and(|country| country.multiplay)
    }

    pub fn country_multiplay_passive(&self, id: &str) -> bool {
        self.country_rules(id)
            .is_some_and(|country| country.multiplay_passive)
    }

    pub fn country_flag(&self, id: &str) -> Option<&str> {
        if self.ares {
            self.country_rules(id)
                .and_then(|country| country.presentation.flag.as_deref())
        } else {
            None
        }
    }

    pub fn country_flag_surface(&self, id: &str) -> Option<String> {
        if self.ares {
            self.country_rules(id).map(|country| {
                country
                    .presentation
                    .flag
                    .clone()
                    .unwrap_or_else(|| STOCK_UNKNOWN_INSIGNIA.to_owned())
            })
        } else {
            None
        }
    }

    pub fn country_insignia_pcx(&self, index: u16) -> Option<String> {
        let id = self.country_name(CountryIdx(index))?;
        self.country_flag_surface(id)
    }

    pub fn country_status_key(&self, id: &str) -> Option<&str> {
        if self.ares {
            self.country_rules(id)
                .and_then(|country| country.presentation.status.as_deref())
        } else {
            None
        }
    }

    pub fn country_taunt_pattern(&self, id: &str) -> Option<&str> {
        if self.ares {
            self.country_rules(id)
                .and_then(|country| country.presentation.taunt.as_deref())
        } else {
            None
        }
    }

    pub fn country_taunt_pattern_by_index(&self, index: u16) -> Option<&str> {
        let id = self.country_name(CountryIdx(index))?;
        self.country_taunt_pattern(id)
    }

    pub fn country_list_index(&self, id: &str) -> i32 {
        if self.ares {
            self.country_rules(id)
                .map_or(100, |country| country.presentation.list_index)
        } else {
            100
        }
    }

    pub fn country_random_weight(&self, id: &str) -> i32 {
        if self.ares {
            self.country_rules(id)
                .map_or(1, |country| country.presentation.random_weight)
        } else {
            1
        }
    }

    pub fn country_ai_random_weight(&self, id: &str) -> i32 {
        if self.ares {
            self.country_rules(id)
                .map_or(1, |country| country.presentation.ai_weight())
        } else {
            self.country_random_weight(id)
        }
    }

    pub fn ares_power_plants(&self, id: &str, side: i32) -> Vec<i32> {
        let index = |name: &Option<String>| {
            name.as_deref()
                .and_then(|name| self.building_type_index(name))
        };
        let country = self
            .country_rules(id)
            .map_or(&[][..], |country| country.power_plants.as_slice());
        if !country.is_empty() {
            return country
                .iter()
                .filter_map(|name| self.building_type_index(name))
                .collect();
        }
        let plants = &self.general.building_types;
        let slots = match side {
            0 => [&plants.gdi_power_plant, &None],
            1 => [&plants.nod_regular_power, &plants.nod_advanced_power],
            2 => [&plants.third_power_plant, &None],
            _ => [&None, &None],
        };
        slots.into_iter().filter_map(index).collect()
    }

    pub fn country_paradrop_lists(&self, id: &str) -> Option<(&[String], &[i32])> {
        if self.ares {
            self.country_rules(id)?.paradrop.lists()
        } else {
            None
        }
    }

    pub fn country_paradrop_aircraft(&self, id: &str) -> Option<&str> {
        if self.ares {
            self.country_rules(id)?.paradrop.aircraft.as_deref()
        } else {
            None
        }
    }

    pub fn country_parachute_anim(&self, id: &str) -> Option<&str> {
        if self.ares {
            self.country_rules(id)?.paradrop.parachute_anim.as_deref()
        } else {
            None
        }
    }

    pub fn country_observer_background(&self, id: &str) -> Option<&str> {
        self.country_rules(id)?
            .presentation
            .observer_background
            .as_deref()
    }

    pub fn country_observer_flag(&self, id: &str) -> Option<&str> {
        self.country_rules(id)?
            .presentation
            .observer_flag
            .as_deref()
    }

    pub fn country_observer_flag_alt_palette(&self, id: &str) -> bool {
        self.country_rules(id)
            .is_some_and(|country| country.presentation.observer_flag_alt_palette)
    }

    pub(crate) fn country_can_be_driven(&self, id: &str) -> bool {
        self.country_rules(id).is_some_and(|country| {
            country
                .veteran_types
                .can_be_driven_override()
                .unwrap_or(country.multiplay_passive)
        })
    }

    pub(crate) fn country_degrades(&self, id: &str) -> Option<bool> {
        self.country_rules(id)
            .and_then(|country| country.veteran_types.degrades_override())
    }

    pub(crate) fn country_start_in_multiplayer_types(
        &self,
        id: &str,
    ) -> Option<&[crate::rules::superweapon_type::TechnoTypeReference]> {
        self.country_rules(id)
            .and_then(|country| country.veteran_types.start_in_multiplayer_types())
    }

    pub(crate) fn country_start_in_multiplayer_with_const(&self, id: &str) -> bool {
        self.country_rules(id)
            .is_some_and(|country| country.veteran_types.start_in_multiplayer_with_const())
    }

    pub(crate) fn country_gives_bounty(&self, id: &str) -> bool {
        self.country_rules(id)
            .is_some_and(|country| country.veteran_types.gives_bounty())
    }

    pub(crate) fn country_difficulty_biases(&self, id: &str) -> CountryDifficultyBiases {
        self.country_rules(id)
            .map_or_else(CountryDifficultyBiases::default, |country| {
                let bits = |value: f64| NativeF64Bits::from_bits(value.to_bits());
                CountryDifficultyBiases {
                    firepower: bits(country.firepower),
                    ground_speed: bits(country.ground_speed),
                    air_speed: bits(country.air_speed),
                    armor: bits(country.armor),
                    rof: bits(country.rof),
                    cost: bits(country.cost),
                    build_time: bits(country.build_time),
                }
            })
    }

    pub fn country_wall_owner(&self, id: &str) -> bool {
        self.country_rules(id)
            .is_none_or(|country| country.wall_owner)
    }

    pub fn country_income_mult(&self, id: &str) -> NativeF32Bits {
        self.country_rules(id)
            .map_or(NativeF32Bits::ONE, |country| country.income_mult)
    }

    pub(crate) fn country_cost_mults(&self, id: &str) -> [NativeF32Bits; 5] {
        self.country_rules(id)
            .map_or([NativeF32Bits::ONE; 5], |country| country.cost_mults)
    }

    pub fn country_speed_mults(&self, id: &str) -> [NativeF32Bits; 3] {
        self.country_rules(id)
            .map_or([NativeF32Bits::ONE; 3], |country| country.speed_mults)
    }

    pub(crate) fn country_armor_mult_for_type(&self, id: &str, object: &ObjectType) -> f32 {
        let Some(country) = self.country_rules(id) else {
            return 1.0;
        };
        match object.category {
            ObjectCategory::Infantry => country.armor_infantry_mult,
            ObjectCategory::Vehicle => country.armor_units_mult,
            ObjectCategory::Aircraft => country.armor_aircraft_mult,
            ObjectCategory::Building if object.build_cat == Some(BuildCategory::Combat) => {
                country.armor_defenses_mult
            }
            ObjectCategory::Building => country.armor_buildings_mult,
        }
    }

    pub(crate) fn country_build_time_mult_for_type(
        &self,
        id: &str,
        object: &ObjectType,
    ) -> NativeF32Bits {
        let Some(country) = self.country_rules(id) else {
            return NativeF32Bits::ONE;
        };
        country.build_time_mults[object.factor_slot()]
    }

    pub fn country_parent_name(&self, country: &str) -> Option<&str> {
        self.country_rules(country)
            .map(|fields| fields.parent_country.as_str())
    }

    pub fn country_owner_mask(&self, country: &str) -> u32 {
        let parent = self.country_parent_name(country).unwrap_or(country);
        let index = house_type_index_of_name(parent, self.country_lookup_members());
        1u32.wrapping_shl(index as u32)
    }

    pub fn house_type_mask(&self, tokens: &[String]) -> u32 {
        crate::rules::native_processing::house_type_mask_from_indices(
            tokens
                .iter()
                .map(|token| house_type_index_of_name(token, self.country_lookup_members())),
        )
    }

    pub fn country_index(&self, id: &str) -> Option<CountryIdx> {
        crate::util::native_string::with_ascii_uppercase(id, |key| {
            self.country_indices.get(key).copied()
        })
    }

    pub fn ares_find_country(&self, token: &str) -> Option<CountryIdx> {
        crate::rules::native_processing::ares_country_index_of_name(
            token,
            self.country_ids.iter().map(String::as_str),
        )
    }

    pub(crate) fn scenario_country_name(&self, country: Option<&str>) -> Option<&str> {
        let index = match country {
            Some(name) => self.country_index_of_name(name)?,
            None => CountryIdx(0),
        };
        self.country_name(index)
    }

    pub(crate) fn country_index_of_name(&self, name: &str) -> Option<CountryIdx> {

        let found = (!name.eq_ignore_ascii_case("<random>"))
            .then(|| {
                crate::util::native_string::with_ascii_uppercase(name, |key| {
                    self.country_name_indices.get(key).copied()
                })
            })
            .flatten();
        debug_assert!(
            !crate::util::debug_checks::live_read_check_enabled()
                || found.map_or(-1, |index| i32::from(index.0)).max(-1)
                    == house_type_index_of_name(name, self.country_lookup_members()).max(-1),
            "the Country name index answers {found:?} for {name:?}, unlike the scan"
        );
        found
    }

    pub fn cooperative_country_candidates(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        self.country_lookup_members()
    }

    fn country_lookup_members(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        self.country_ids.iter().map(|id| {
            (
                id.as_str(),
                self.countries
                    .get(id)
                    .and_then(|country| country.name.as_deref()),
            )
        })
    }

    pub fn country_color_scheme(&self, country: &str) -> i32 {
        self.country_rules(country)
            .map_or(0, |fields| fields.color_scheme)
    }

    pub fn trigger_house_type_index(&self, owner: &str) -> Option<CountryIdx> {
        if owner.eq_ignore_ascii_case("<none>") {
            return self.country_name(CountryIdx(0)).map(|_| CountryIdx(0));
        }
        self.country_index_of_name(owner)
    }

    pub fn country_name(&self, index: CountryIdx) -> Option<&str> {
        self.country_ids.get(index.0 as usize).map(String::as_str)
    }

    pub fn side_index(&self, id: &str) -> Option<SideIdx> {
        crate::util::native_string::with_ascii_uppercase(id, |key| {
            self.side_indices.get(key).copied()
        })
    }

    pub fn personalities(&self) -> &crate::rules::personality::PersonalityCatalog {
        &self.personalities
    }

    pub fn commander_feedback(&self) -> crate::rules::personality::CommanderFeedbackRules {
        self.commander_feedback.clone()
    }

    pub fn end_game_screens(&self) -> &crate::rules::end_game::EndGameCatalog {
        &self.end_game_screens
    }

    #[cfg(feature = "phobos")]
    pub fn allow_damage_on_self_for(&self, warhead: &WarheadType) -> bool {
        warhead
            .allow_damage_on_self()
            .unwrap_or(self.general.allow_damage_on_self)
    }

    #[cfg(not(feature = "phobos"))]
    pub fn allow_damage_on_self_for(&self, _warhead: &WarheadType) -> bool {
        false
    }

    #[cfg(feature = "phobos")]
    pub fn decloak_damaged_targets_for(&self, warhead: &WarheadType) -> bool {
        warhead
            .decloak_damaged_targets()
            .unwrap_or(self.general.decloak_damaged_targets)
    }

    #[cfg(feature = "phobos")]
    pub fn infantry_auto_deploy_for(&self, ty: &ObjectType) -> bool {
        ty.infantry_auto_deploy()
            .unwrap_or(self.general.infantry_auto_deploy)
    }

    #[cfg(feature = "phobos")]
    pub fn prone_speed_for(&self, ty: &ObjectType) -> f64 {
        ty.prone_speed().unwrap_or(if ty.crawls {
            self.general.prone_speed_crawls
        } else {
            self.general.prone_speed_no_crawls
        })
    }

    #[cfg(feature = "phobos")]
    pub fn mind_control_ignore_size_for(&self, ty: &ObjectType) -> bool {
        ty.mind_control_ignore_size
            .unwrap_or(self.mind_control.mind_control_ignore_size)
    }

    #[cfg(feature = "phobos")]
    pub fn multi_mind_control_release_victim_for(&self, ty: &ObjectType) -> bool {
        ty.multi_mind_control_release_victim
            .unwrap_or(self.mind_control.multi_mind_control_release_victim)
    }

    #[cfg(feature = "phobos")]
    pub fn mind_control_link_visible_to_house_for(
        &self,
        ty: &ObjectType,
    ) -> crate::rules::phobos_shields::AffectedHouse {
        ty.mind_control_link_visible_to_house
            .unwrap_or(self.mind_control.mind_control_link_visible_to_house)
    }

    pub fn structure_type_selectable(&self, id: &str) -> bool {
        #[cfg(feature = "phobos")]
        {
            if self.ares && self.general.building_type_selectable {
                return true;
            }
        }
        self.object(id)
            .is_some_and(|object| object.undeploys_into.is_some())
    }

    #[cfg(feature = "phobos")]
    pub fn missing_cameo(&self) -> &str {
        &self.general.missing_cameo
    }

    #[cfg(feature = "phobos")]
    pub fn side_gdi_positions(&self, index: i32) -> bool {
        usize::try_from(index)
            .ok()
            .and_then(|index| self.side_gdi_positions.get(index).copied())
            .unwrap_or(index == 0)
    }

    #[cfg(feature = "phobos")]
    pub fn fly_no_wobbles_for(&self, ty: &ObjectType) -> bool {
        crate::rules::phobos_fly_wobble::resolve(
            ty.fly_no_wobbles(),
            self.fly_no_wobbles,
            ty.is_dropship(),
        )
    }

    #[cfg(feature = "phobos")]
    pub fn side_sw_sidebar_art(
        &self,
        index: i32,
    ) -> Option<&crate::rules::phobos_sw_sidebar::SuperWeaponSidebarSideArt> {
        usize::try_from(index)
            .ok()
            .and_then(|index| self.side_sw_sidebar_art.get(index))
    }

    pub fn side_name(&self, index: SideIdx) -> Option<&str> {
        self.side_ids.get(index.0 as usize).map(String::as_str)
    }

    pub fn allocated_sides(&self) -> impl Iterator<Item = (SideIdx, &str)> {
        self.side_ids.iter().enumerate().map(|(index, id)| {
            (
                SideIdx(u8::try_from(index).expect("SIDE_LIMIT keeps the Side registry within u8")),
                id.as_str(),
            )
        })
    }

    pub fn side_sidebar_mix_file_index(&self, index: SideIdx) -> Option<i32> {
        if self.ares {
            self.side_extensions
                .get(usize::from(index.0))
                .map(|extension| extension.sidebar_mix_file_index)
        } else {
            None
        }
    }

    pub fn side_sidebar_yuri_file_names(&self, index: SideIdx) -> Option<bool> {
        if self.ares {
            self.side_extensions
                .get(usize::from(index.0))
                .map(|extension| extension.sidebar_yuri_file_names)
        } else {
            None
        }
    }

    pub fn side_eva_voice_index(&self, side: i32) -> Option<i32> {
        self.side_extension(side)
            .map(|extension| extension.eva_voice_index)
    }

    fn side_extension(
        &self,
        side: i32,
    ) -> Option<&crate::rules::ares_side_extension::AresSideExtension> {
        self.side_extensions.get(usize::try_from(side).ok()?)
    }

    fn ares_default_side_index(side: i32) -> usize {
        match side {
            1 => 1,
            2 => 2,
            _ => 0,
        }
    }

    pub(crate) fn side_crew(&self, side: i32) -> Option<Option<&str>> {
        if self.ares {
            let extension = self.side_extension(side)?;
            Some(match &extension.crew {
                Some(value) => value.as_deref(),
                None => match side {
                    1 => self.general.soviet_crew.as_deref(),
                    2 => self.general.third_crew.as_deref(),
                    _ => self.general.allied_crew.as_deref(),
                },
            })
        } else {
            None
        }
    }

    pub(crate) fn side_engineer(&self, side: i32) -> Option<Option<&str>> {
        let extension = self.side_extension(side)?;
        Some(match &extension.engineer {
            Some(value) => value.as_deref(),
            None => self.general.engineer_infantry.as_deref(),
        })
    }

    pub(crate) fn side_technician(&self, side: i32) -> Option<Option<&str>> {
        if self.ares {
            let extension = self.side_extension(side)?;
            Some(match &extension.technician {
                Some(value) => value.as_deref(),
                None => self.general.technician.as_deref(),
            })
        } else {
            None
        }
    }

    pub(crate) fn side_disguise(&self, side: i32) -> Option<Option<&str>> {
        if self.ares {
            let extension = self.side_extension(side)?;
            Some(match &extension.default_disguise {
                Some(value) => value.as_deref(),
                None => {
                    self.general.infantry_disguises[Self::ares_default_side_index(side)].as_deref()
                }
            })
        } else {
            None
        }
    }

    pub(crate) fn side_survivor_divisor(&self, side: i32) -> Option<i32> {
        if self.ares {
            let extension = self.side_extension(side)?;
            Some(extension.survivor_divisor.unwrap_or(match side {
                1 => self.general.soviet_survivor_divisor,
                2 => self.general.third_survivor_divisor,
                _ => self.general.allied_survivor_divisor,
            }))
        } else {
            None
        }
    }

    pub(crate) fn side_base_defenses(&self, side: i32) -> Option<&[String]> {
        let extension = self.side_extension(side)?;
        Some(
            extension
                .base_defenses
                .as_deref()
                .unwrap_or_else(|| match side {
                    1 => &self.soviet_base_defense_types,
                    2 => &self.third_base_defense_types,
                    _ => &self.allied_base_defense_types,
                }),
        )
    }

    pub(crate) fn side_base_defense_counts(&self, side: i32) -> Option<&[i32]> {
        if self.ares {
            let extension = self.side_extension(side)?;
            Some(
                extension
                    .base_defense_counts
                    .as_deref()
                    .unwrap_or_else(|| match side {
                        1 => &self.soviet_base_defense_counts,
                        2 => &self.third_base_defense_counts,
                        _ => &self.allied_base_defense_counts,
                    }),
            )
        } else {
            None
        }
    }

    pub(crate) fn side_paradrop(&self, side: i32) -> Option<(&[String], &[i32])> {
        if self.ares {
            let extension = self.side_extension(side)?;
            if let (Some(types), Some(counts)) =
                (&extension.paradrop_types, &extension.paradrop_num)
            {
                return Some((types, counts));
            }
            let lists = match side {
                1 => &self.general.sov_paradrop,
                2 => &self.general.yuri_paradrop,
                _ => &self.general.ally_paradrop,
            };
            Some((lists.infantry.as_slice(), lists.counts.as_slice()))
        } else {
            None
        }
    }

    pub(crate) fn side_paradrop_aircraft(&self, side: i32) -> Option<&str> {
        if self.ares {
            self.side_extension(side)?
                .paradrop_aircraft
                .as_ref()?
                .as_deref()
        } else {
            None
        }
    }

    pub(crate) fn side_parachute_override(&self, side: i32) -> Option<Option<&str>> {
        if self.ares {
            let extension = self.side_extension(side)?;
            extension
                .parachute_anim
                .as_ref()
                .map(|name| name.as_deref())
        } else {
            None
        }
    }

    pub fn side_tooltip_color(&self, side: i32) -> Option<[u8; 3]> {
        if self.ares {
            self.side_extension(side)
                .map(|extension| extension.tooltip_color)
        } else {
            None
        }
    }

    pub fn side_message_text_color_index(&self, side: i32) -> Option<i32> {
        if self.ares {
            self.side_extension(side)
                .map(|extension| extension.message_text_color_index)
        } else {
            None
        }
    }

    pub(crate) fn side_hunter_seeker(&self, side: i32) -> Option<&str> {
        self.side_extension(side)?
            .hunter_seeker
            .as_ref()?
            .as_deref()
    }

    pub fn parachute_animations(&self) -> impl Iterator<Item = &str> {
        self.side_extensions
            .iter()
            .filter_map(|extension| extension.parachute_anim.as_ref()?.as_deref())
            .chain(
                self.countries
                    .values()
                    .filter_map(|country| country.paradrop.parachute_anim.as_deref()),
            )
            .chain(
                self.all_objects()
                    .filter_map(|object| object.techno_combat().presentation().parachute_anim()),
            )
    }

    pub fn side_graphical_text(&self, side: i32) -> Option<(Option<&str>, Option<&str>)> {
        let extension = self.side_extension(side)?;
        Some((
            extension.graphical_text_image.as_deref(),
            extension.graphical_text_palette.as_deref(),
        ))
    }

    pub fn country_side_index(&self, id: &str) -> Option<SideIdx> {
        let country = self.country_index(id)?;
        self.country_sides
            .get(country.0 as usize)
            .copied()
            .flatten()
    }

    pub fn country_side_index_raw(&self, id: &str) -> Option<i32> {
        let country = self.country_index(id)?;
        self.country_sides
            .get(usize::from(country.0))
            .map(|side| side.map_or(-1, |index| i32::from(index.0)))
    }

    pub fn country_display_name_sources(&self, id: &str) -> (Option<&str>, Option<&str>) {
        match self.country_rules(id) {
            Some(rules) => (rules.ui_name.as_deref(), rules.name.as_deref()),
            None => (None, None),
        }
    }

    pub(super) fn country_rules(&self, id: &str) -> Option<&CountryRules> {
        let index = self.country_index(id)?;
        self.countries.get(self.country_name(index)?)
    }
}
