#[cfg(feature = "phobos")]
use crate::rules::ini_parser::IniFile;
#[cfg(feature = "phobos")]
use crate::rules::ini_value::truncate_native_bytes;
use crate::rules::ruleset::RadiationRules;
use crate::util::fixed_math::SimFixed;

pub(crate) const DEFAULT_RADIATION_TYPE: &str = "Radiation";

#[cfg(feature = "phobos")]
const NAME_PAYLOAD_BYTES: usize = 0x1F;

#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct RadiationType {
    name: String,
    duration_multiple: Option<i32>,
    application_delay: Option<i32>,
    application_delay_building: Option<i32>,
    building_damage_max_count: Option<i32>,
    level_max: Option<i32>,
    level_delay: Option<i32>,
    light_delay: Option<i32>,
    level_factor: Option<f64>,
    light_factor: Option<f64>,
    tint_factor: Option<f64>,
    color: Option<(u8, u8, u8)>,
    site_warhead: Option<String>,
    site_warhead_detonate: Option<bool>,
    site_warhead_detonate_full: Option<bool>,
    has_owner: Option<bool>,
    has_invoker: Option<bool>,
}

impl RadiationType {
    fn named(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            ..Self::default()
        }
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn name(&self) -> &str {
        &self.name
    }
}

impl std::hash::Hash for RadiationType {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.name.hash(state);
        self.duration_multiple.hash(state);
        self.application_delay.hash(state);
        self.application_delay_building.hash(state);
        self.building_damage_max_count.hash(state);
        self.level_max.hash(state);
        self.level_delay.hash(state);
        self.light_delay.hash(state);
        self.level_factor.map(f64::to_bits).hash(state);
        self.light_factor.map(f64::to_bits).hash(state);
        self.tint_factor.map(f64::to_bits).hash(state);
        self.color.hash(state);
        self.site_warhead.hash(state);
        self.site_warhead_detonate.hash(state);
        self.site_warhead_detonate_full.hash(state);
        self.has_owner.hash(state);
        self.has_invoker.hash(state);
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct EffectiveRadiation<'a> {
    pub(crate) duration_multiple: i32,

    pub(crate) application_delay: i32,
    pub(crate) application_delay_building: i32,
    pub(crate) building_damage_max_count: i32,
    pub(crate) level_max: i32,
    pub(crate) level_delay: i32,
    pub(crate) light_delay: i32,
    pub(crate) level_factor: f64,
    pub(crate) light_factor: SimFixed,
    pub(crate) tint_factor: SimFixed,
    pub(crate) color: (u8, u8, u8),

    pub(crate) site_warhead: &'a str,
    pub(crate) site_warhead_detonate: bool,
    pub(crate) site_warhead_detonate_full: bool,
    pub(crate) has_owner: bool,
    pub(crate) has_invoker: bool,
}

impl EffectiveRadiation<'_> {

    pub(crate) fn from_globals(rules: &RadiationRules) -> EffectiveRadiation<'_> {
        EffectiveRadiation {
            duration_multiple: rules.duration_multiple,
            application_delay: rules.application_delay,
            #[cfg(feature = "phobos")]
            application_delay_building: rules.application_delay_building,
            #[cfg(not(feature = "phobos"))]
            application_delay_building: 0,
            #[cfg(feature = "phobos")]
            building_damage_max_count: rules.building_damage_max_count,
            #[cfg(not(feature = "phobos"))]
            building_damage_max_count: -1,
            level_max: rules.level_max,
            level_delay: rules.level_delay,
            light_delay: rules.light_delay,
            level_factor: rules.level_factor,
            light_factor: rules.light_factor,
            tint_factor: rules.tint_factor,
            color: rules.color,
            site_warhead: &rules.site_warhead,
            #[cfg(feature = "phobos")]
            site_warhead_detonate: rules.site_warhead_detonate,
            #[cfg(not(feature = "phobos"))]
            site_warhead_detonate: false,
            #[cfg(feature = "phobos")]
            site_warhead_detonate_full: rules.site_warhead_detonate_full,
            #[cfg(not(feature = "phobos"))]
            site_warhead_detonate_full: true,
            #[cfg(feature = "phobos")]
            has_owner: rules.has_owner,
            #[cfg(not(feature = "phobos"))]
            has_owner: false,
            #[cfg(feature = "phobos")]
            has_invoker: rules.has_invoker,
            #[cfg(not(feature = "phobos"))]
            has_invoker: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct RadiationTypeCatalog {
    types: Vec<RadiationType>,
}

impl RadiationTypeCatalog {

    pub(crate) fn with_default() -> Self {
        Self {
            types: vec![RadiationType::named(DEFAULT_RADIATION_TYPE)],
        }
    }

    #[cfg(all(test, feature = "phobos"))]
    pub(crate) fn entries(&self) -> &[RadiationType] {
        &self.types
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
        self.types.iter().map(|entry| entry.name.as_str())
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn entry(&self, name: &str) -> Option<&RadiationType> {
        self.types
            .iter()
            .find(|entry| entry.name.eq_ignore_ascii_case(name))
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn bound_entry(&self, name: Option<&str>) -> Option<&RadiationType> {
        match name {
            Some(name) => self
                .entry(name)
                .or_else(|| self.entry(DEFAULT_RADIATION_TYPE)),
            None => self.entry(DEFAULT_RADIATION_TYPE),
        }
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn effective<'a>(
        &'a self,
        rules: &'a RadiationRules,
        name: Option<&str>,
    ) -> EffectiveRadiation<'a> {
        let Some(entry) = self.bound_entry(name) else {
            return EffectiveRadiation::from_globals(rules);
        };
        EffectiveRadiation {
            duration_multiple: entry.duration_multiple.unwrap_or(rules.duration_multiple),
            application_delay: entry.application_delay.unwrap_or(rules.application_delay),
            #[cfg(feature = "phobos")]
            application_delay_building: entry
                .application_delay_building
                .unwrap_or(rules.application_delay_building),
            #[cfg(not(feature = "phobos"))]
            application_delay_building: entry.application_delay_building.unwrap_or(0),
            #[cfg(feature = "phobos")]
            building_damage_max_count: entry
                .building_damage_max_count
                .unwrap_or(rules.building_damage_max_count),
            #[cfg(not(feature = "phobos"))]
            building_damage_max_count: entry.building_damage_max_count.unwrap_or(-1),
            level_max: entry.level_max.unwrap_or(rules.level_max),
            level_delay: entry.level_delay.unwrap_or(rules.level_delay),
            light_delay: entry.light_delay.unwrap_or(rules.light_delay),
            level_factor: entry.level_factor.unwrap_or(rules.level_factor),

            light_factor: SimFixed::saturating_from_num(
                entry
                    .light_factor
                    .unwrap_or(rules.light_factor.to_num::<f64>()) as f32,
            ),
            tint_factor: SimFixed::saturating_from_num(
                entry
                    .tint_factor
                    .unwrap_or(rules.tint_factor.to_num::<f64>()) as f32,
            ),
            color: entry.color.unwrap_or(rules.color),
            site_warhead: entry.site_warhead.as_deref().unwrap_or(&rules.site_warhead),
            #[cfg(feature = "phobos")]
            site_warhead_detonate: entry
                .site_warhead_detonate
                .unwrap_or(rules.site_warhead_detonate),
            #[cfg(not(feature = "phobos"))]
            site_warhead_detonate: entry.site_warhead_detonate.unwrap_or(false),
            #[cfg(feature = "phobos")]
            site_warhead_detonate_full: entry
                .site_warhead_detonate_full
                .unwrap_or(rules.site_warhead_detonate_full),
            #[cfg(not(feature = "phobos"))]
            site_warhead_detonate_full: entry.site_warhead_detonate_full.unwrap_or(true),
            #[cfg(feature = "phobos")]
            has_owner: entry.has_owner.unwrap_or(rules.has_owner),
            #[cfg(not(feature = "phobos"))]
            has_owner: entry.has_owner.unwrap_or(false),
            #[cfg(feature = "phobos")]
            has_invoker: entry.has_invoker.unwrap_or(rules.has_invoker),
            #[cfg(not(feature = "phobos"))]
            has_invoker: entry.has_invoker.unwrap_or(false),
        }
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn apply_pass(&mut self, pass: &IniFile) {
        if let Some(list) = pass.section("RadiationTypes") {

            for key in list.physical_keys() {
                let Some(name) = list.read_name(key, 2048) else {
                    continue;
                };

                if self.entry(name).is_none() {
                    self.types.push(RadiationType::named(&truncate_native_bytes(
                        name,
                        NAME_PAYLOAD_BYTES,
                    )));
                }
            }
        }

        for index in 0..self.types.len() {
            let name = self.types[index].name.clone();
            let Some(section) = pass.section(&name) else {
                continue;
            };
            let entry = &mut self.types[index];
            if section.is_present("RadDurationMultiple") {
                entry.duration_multiple = Some(section.read_int("RadDurationMultiple", 0));
            }
            if section.is_present("RadApplicationDelay") {
                entry.application_delay = Some(section.read_int("RadApplicationDelay", 0));
            }
            if section.is_present("RadApplicationDelay.Building") {
                entry.application_delay_building =
                    Some(section.read_int("RadApplicationDelay.Building", 0));
            }
            if section.is_present("RadBuildingDamageMaxCount") {
                entry.building_damage_max_count =
                    Some(section.read_int("RadBuildingDamageMaxCount", 0));
            }
            if section.is_present("RadLevelMax") {
                entry.level_max = Some(section.read_int("RadLevelMax", 0));
            }

            if section.is_present("RadLevelDelay") {
                entry.level_delay = Some(section.read_int("RadLevelDelay", 0).max(1));
            }
            if section.is_present("RadLightDelay") {
                entry.light_delay = Some(section.read_int("RadLightDelay", 0).max(1));
            }
            if section.is_present("RadLevelFactor") {
                entry.level_factor = Some(section.read_double("RadLevelFactor", 0.0));
            }
            if section.is_present("RadLightFactor") {
                entry.light_factor = Some(section.read_double("RadLightFactor", 0.0));
            }
            if section.is_present("RadTintFactor") {
                entry.tint_factor = Some(section.read_double("RadTintFactor", 0.0));
            }
            if section.is_present("RadColor") {

                let [red, green, blue] = section.read_color_rgb("RadColor", [0, 0, 0], None);
                entry.color = Some((red, green, blue));
            }
            if section.is_present("RadSiteWarhead") {

                entry.site_warhead = Some(
                    section
                        .read_name("RadSiteWarhead", 0x80)
                        .unwrap_or("")
                        .to_owned(),
                );
            }
            if section.is_present("RadSiteWarhead.Detonate") {
                entry.site_warhead_detonate =
                    Some(section.read_bool("RadSiteWarhead.Detonate", false));
            }
            if section.is_present("RadSiteWarhead.Detonate.Full") {
                entry.site_warhead_detonate_full =
                    Some(section.read_bool("RadSiteWarhead.Detonate.Full", true));
            }
            if section.is_present("RadHasOwner") {
                entry.has_owner = Some(section.read_bool("RadHasOwner", false));
            }
            if section.is_present("RadHasInvoker") {
                entry.has_invoker = Some(section.read_bool("RadHasInvoker", false));
            }
        }
    }
}

pub(crate) fn effective_radiation<'a>(
    rules: &'a crate::rules::ruleset::RuleSet,
    rad_type: Option<&str>,
) -> EffectiveRadiation<'a> {
    #[cfg(feature = "phobos")]
    {
        rules
            .radiation
            .radiation_types
            .effective(&rules.radiation, rad_type)
    }
    #[cfg(not(feature = "phobos"))]
    {
        let _ = rad_type;
        EffectiveRadiation::from_globals(&rules.radiation)
    }
}

#[cfg(all(test, tests_rules_o_z, feature = "phobos"))]
#[path = "phobos_radiation_tests.rs"]
mod tests;
