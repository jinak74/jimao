use super::{ProcessedType, RulesTypeFamily};
use crate::rules::ini_parser::IniFile;
use crate::rules::ini_parser::IniSection;
use crate::rules::ini_parser::is_native_none_type_name;
use crate::rules::object_type::ObjectCategory;
use crate::rules::sound_ini::EvaRegistry;
use crate::util::native_x87::NativeF64Bits;
use std::collections::HashMap;
use std::hash::Hash;
use std::hash::Hasher;

pub(crate) type CountryProjection<'a> = (
    &'a str,
    &'a IniSection,
    i32,
    i32,
    &'a str,
    &'a CountryVeterancyState,
);

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct CountryVeterancyState {
    pub(super) infantry: Vec<String>,
    pub(super) units: Vec<String>,
    pub(super) aircraft: Vec<String>,

    pub(super) ares: AresCountryState,
}

impl Hash for CountryVeterancyState {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.infantry.hash(state);
        self.units.hash(state);
        self.aircraft.hash(state);
        if self.ares != AresCountryState::default() {
            self.ares.hash(state);
        }
    }
}

pub(crate) type SideProjection<'a> = (
    &'a str,
    Option<&'a crate::rules::ares_side_extension::AresSideExtension>,
);

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct AresSideState {
    pub(super) phase: i32,
    pub(super) fields: crate::rules::ares_side_extension::AresSideExtension,
}

impl Default for AresSideState {
    fn default() -> Self {

        Self {
            phase: 0,
            fields: crate::rules::ares_side_extension::AresSideExtension::default(),
        }
    }
}

#[derive(Default)]
pub(super) struct SideRegisteredTypes {
    pub(super) infantry: HashMap<String, String>,
    vehicles: HashMap<String, String>,
    pub(super) aircraft: HashMap<String, String>,
    pub(super) buildings: HashMap<String, String>,
    pub(super) animations: HashMap<String, String>,
}

impl SideRegisteredTypes {
    pub(super) fn collect(families: &HashMap<RulesTypeFamily, Vec<ProcessedType>>) -> Self {
        let mut out = Self::default();
        let fill = |family: RulesTypeFamily, target: &mut HashMap<String, String>| {
            for member in families.get(&family).into_iter().flatten() {
                target
                    .entry(member.native_stored_id.to_ascii_uppercase())
                    .or_insert_with(|| member.native_stored_id.clone());
            }
        };
        fill(RulesTypeFamily::Infantry, &mut out.infantry);
        fill(RulesTypeFamily::Vehicle, &mut out.vehicles);
        fill(RulesTypeFamily::Aircraft, &mut out.aircraft);
        fill(RulesTypeFamily::Building, &mut out.buildings);
        fill(RulesTypeFamily::Animation, &mut out.animations);
        out
    }

    pub(super) fn find(map: &HashMap<String, String>, name: &str) -> Option<String> {
        map.get(&name.to_ascii_uppercase()).cloned()
    }

    pub(super) fn techno(&self, name: &str) -> Option<String> {
        Self::find(&self.infantry, name).or_else(|| Self::find(&self.vehicles, name))
    }
}

impl AresSideState {

    pub(super) fn read_pass(
        &mut self,
        id: &str,
        array_index: i32,
        pass: &IniFile,
        eva: &EvaRegistry,
        types: &SideRegisteredTypes,
        color_index: impl Fn(&str) -> Option<i32>,
    ) {
        let _ares = crate::rules::ares_switch::ares_reads();
        if !(0..=2).contains(&self.phase) {
            return;
        }
        if self.phase == 0 {
            self.initialize_defaults(id, array_index, types);
            self.phase = 1;
        }
        if let Some(section) = pass.section(id) {
            let fields = &mut self.fields;
            fields.base_defense_counts = read_nullable_int_vector(
                section,
                "AI.BaseDefenseCounts",
                fields.base_defense_counts.as_ref(),
            );
            fields.base_defenses = read_nullable_type_vector(
                section,
                "AI.BaseDefenses",
                fields.base_defenses.as_ref(),
                |name| SideRegisteredTypes::find(&types.buildings, name),
            );
            fields.crew = read_ares_type_ref(section, "Crew", &fields.crew, |name| {
                SideRegisteredTypes::find(&types.infantry, name)
            });
            fields.engineer = read_ares_type_ref(section, "Engineer", &fields.engineer, |name| {
                SideRegisteredTypes::find(&types.infantry, name)
            });
            fields.technician =
                read_ares_type_ref(section, "Technician", &fields.technician, |name| {
                    SideRegisteredTypes::find(&types.infantry, name)
                });
            fields.default_disguise = read_ares_type_ref(
                section,
                "DefaultDisguise",
                &fields.default_disguise,
                |name| SideRegisteredTypes::find(&types.infantry, name),
            );

            if let Some(tag) = section.read_name("EVA.Tag", 0x800) {
                if let Some(index) = eva.voice_index_for_tag(tag) {
                    fields.eva_voice_index = index;
                } else if is_native_none_type_name(tag) {
                    fields.eva_voice_index = -1;
                }
            }
            fields.parachute_anim =
                read_ares_type_ref(section, "Parachute.Anim", &fields.parachute_anim, |name| {
                    SideRegisteredTypes::find(&types.animations, name)
                });
            fields.paradrop_aircraft = read_ares_type_ref(
                section,
                "ParaDrop.Aircraft",
                &fields.paradrop_aircraft,
                |name| SideRegisteredTypes::find(&types.aircraft, name),
            );

            fields.paradrop_types = read_nullable_type_vector(
                section,
                "ParaDrop.Types",
                fields.paradrop_types.as_ref(),
                |name| types.techno(name),
            );
            fields.paradrop_num =
                read_nullable_int_vector(section, "ParaDrop.Num", fields.paradrop_num.as_ref());
            fields.sidebar_mix_file_index =
                section.read_ares_int("Sidebar.MixFileIndex", fields.sidebar_mix_file_index);
            fields.sidebar_yuri_file_names =
                section.read_ares_bool("Sidebar.YuriFileNames", fields.sidebar_yuri_file_names);
            if let Some(raw) = section.raw_value("ToolTipColor") {

                fields.tooltip_color = IniSection::read_color_rgb_value(raw, fields.tooltip_color);
            }
            fields.survivor_divisor =
                section.read_ares_nullable_int("SurvivorDivisor", fields.survivor_divisor);

            fields.message_text_color_index = section.read_ares_color_scheme_index(
                "MessageTextColor",
                fields.message_text_color_index,
                &color_index,
            );
            fields.hunter_seeker =
                read_ares_type_ref(section, "HunterSeeker", &fields.hunter_seeker, |name| {
                    SideRegisteredTypes::find(&types.vehicles, name)
                });
            for (key, target) in [
                (
                    "CampaignScore.Background",
                    &mut fields.campaign_score_background,
                ),
                (
                    "CampaignScore.Transition",
                    &mut fields.campaign_score_transition,
                ),
                (
                    "CampaignScore.Animation",
                    &mut fields.campaign_score_animation,
                ),
                ("CampaignScore.Palette", &mut fields.campaign_score_palette),
                (
                    "MultiplayerScore.Background",
                    &mut fields.multiplayer_score_background,
                ),
                ("MultiplayerScore.Bars", &mut fields.multiplayer_score_bars),
                (
                    "MultiplayerScore.Palette",
                    &mut fields.multiplayer_score_palette,
                ),
                (
                    "CampaignScore.UnderParTheme",
                    &mut fields.campaign_score_under_par_theme,
                ),
                (
                    "CampaignScore.OverParTheme",
                    &mut fields.campaign_score_over_par_theme,
                ),
                (
                    "MultiplayerScore.WinTheme",
                    &mut fields.multiplayer_score_win_theme,
                ),
                (
                    "MultiplayerScore.LoseTheme",
                    &mut fields.multiplayer_score_lose_theme,
                ),
                ("GraphicalText.Image", &mut fields.graphical_text_image),
                ("GraphicalText.Palette", &mut fields.graphical_text_palette),
                (
                    "DialogBackground.Image",
                    &mut fields.dialog_background_image,
                ),
                (
                    "DialogBackground.Palette",
                    &mut fields.dialog_background_palette,
                ),
            ] {

                if let Some(value) = section.read_name(key, 0x800) {
                    *target = (!is_native_none_type_name(value)).then(|| {
                        crate::rules::ini_value::truncate_native_bytes(value, 0x1f).to_owned()
                    });
                }
            }
        }
        self.phase = 2;
    }

    fn initialize_defaults(&mut self, id: &str, array_index: i32, types: &SideRegisteredTypes) {
        let nod = id.eq_ignore_ascii_case("Nod");
        let third = id.eq_ignore_ascii_case("ThirdSide");
        let fields = &mut self.fields;
        fields.sidebar_mix_file_index = if nod || third { 2 } else { 1 };
        fields.sidebar_yuri_file_names = third;
        fields.eva_voice_index = if nod {
            1
        } else if third {
            2
        } else {
            0
        };
        fields.tooltip_color = if nod || third {
            [255, 255, 0]
        } else {
            [164, 210, 255]
        };
        fields.message_text_color_index = if nod {
            11
        } else if third {
            25
        } else {
            21
        };

        fields.paradrop_aircraft = Some(SideRegisteredTypes::find(&types.aircraft, "PDPLANE"));
        let score = match array_index {
            0 => [
                "ASCRBKMD.SHP",
                "ASCRTMD.SHP",
                "ASCRAMD.SHP",
                "ASCORE.PAL",
                "MPASCRNL.SHP",
                "mpascrnlbar~~.pcx",
                "MPASCRN.PAL",
            ],
            1 => [
                "SSCRBKMD.SHP",
                "SSCRTMD.SHP",
                "SSCRAMD.SHP",
                "SSCORE.PAL",
                "MPSSCRNL.SHP",
                "mpsscrnlbar~~.pcx",
                "MPSSCRN.PAL",
            ],
            _ => [
                "SYCRBKMD.SHP",
                "SYCRTMD.SHP",
                "SYCRAMD.SHP",
                "YSCORE.PAL",
                "MPYSCRNL.SHP",
                "mpyscrnlbar~~.pcx",
                "MPYSCRN.PAL",
            ],
        };
        fields.campaign_score_background = Some(score[0].to_owned());
        fields.campaign_score_transition = Some(score[1].to_owned());
        fields.campaign_score_animation = Some(score[2].to_owned());
        fields.campaign_score_palette = Some(score[3].to_owned());
        fields.multiplayer_score_background = Some(score[4].to_owned());
        fields.multiplayer_score_bars = Some(score[5].to_owned());
        fields.multiplayer_score_palette = Some(score[6].to_owned());
        fields.campaign_score_under_par_theme = Some("SCORE".to_owned());
        fields.campaign_score_over_par_theme = Some("SCORE".to_owned());
        fields.multiplayer_score_win_theme = Some("SCORE".to_owned());
        fields.multiplayer_score_lose_theme = Some("SCORE".to_owned());
    }
}

pub(super) fn read_ares_type_ref(
    section: &IniSection,
    key: &str,
    current: &Option<Option<String>>,
    resolve: impl Fn(&str) -> Option<String>,
) -> Option<Option<String>> {
    let _ares = crate::rules::ares_switch::ares_reads();
    let Some(name) = section.read_name(key, 0x800) else {
        return current.clone();
    };
    match resolve(name) {
        Some(id) => Some(Some(id)),
        None if is_native_none_type_name(name) => Some(None),
        None => current.clone(),
    }
}

pub(crate) fn read_nullable_type_vector<T: Clone>(
    section: &IniSection,
    key: &str,
    current: Option<&Vec<T>>,
    resolve: impl Fn(&str) -> Option<T>,
) -> Option<Vec<T>> {
    let _ares = crate::rules::ares_switch::ares_reads();
    let Some(value) = section.read_name(key, 0x800) else {
        return current.cloned();
    };
    if value.eq_ignore_ascii_case("<default>") {
        return None;
    }
    Some(
        section
            .read_list(key, 0x800)
            .unwrap_or_default()
            .into_iter()
            .filter_map(resolve)
            .collect(),
    )
}

fn read_nullable_int_vector(
    section: &IniSection,
    key: &str,
    current: Option<&Vec<i32>>,
) -> Option<Vec<i32>> {
    let _ares = crate::rules::ares_switch::ares_reads();
    let Some(value) = section.read_name(key, 0x800) else {
        return current.cloned();
    };
    if value.eq_ignore_ascii_case("<default>") {
        return None;
    }
    Some(section.read_ares_int_list(key).unwrap_or_default())
}

pub(super) fn read_valueable_type(
    section: &IniSection,
    key: &str,
    current: &Option<String>,
    resolve: impl Fn(&str) -> Option<String>,
) -> Option<String> {
    let _ares = crate::rules::ares_switch::ares_reads();
    read_ares_type_ref(section, key, &current.clone().map(Some), resolve).flatten()
}

pub(super) fn read_valueable_type_vector(
    section: &IniSection,
    key: &str,
    current: &[String],
    resolve: impl Fn(&str) -> Option<String>,
) -> Vec<String> {
    let _ares = crate::rules::ares_switch::ares_reads();
    match section.read_list(key, 0x800) {
        Some(tokens) => tokens.into_iter().filter_map(resolve).collect(),
        None => current.to_vec(),
    }
}

pub(super) fn read_valueable_int_vector(
    section: &IniSection,
    key: &str,
    current: &[i32],
) -> Vec<i32> {
    let _ares = crate::rules::ares_switch::ares_reads();
    section
        .read_ares_int_list(key)
        .unwrap_or_else(|| current.to_vec())
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) struct AresCountryState {
    pub(super) phase: i32,
    pub(super) parent_initialized: bool,
    pub(super) buildings: Vec<String>,
    pub(super) loading: crate::rules::country_loading::AresCountryLoading,
    pub(super) presentation: crate::rules::ares_country_presentation::AresCountryPresentation,
    pub(super) paradrop: crate::rules::ares_country_paradrop::AresCountryParadrop,
    pub(super) power_plants: Vec<String>,

    #[serde(default)]
    pub(super) degrades: Option<bool>,

    #[serde(default)]
    pub(super) can_be_driven: Option<bool>,

    #[serde(default = "default_gives_bounty")]
    pub(super) gives_bounty: bool,

    #[serde(default)]
    pub(super) start_in_multiplayer_with_const: bool,

    #[serde(default)]
    pub(super) start_in_multiplayer_types:
        Option<Vec<crate::rules::superweapon_type::TechnoTypeReference>>,
}

fn default_gives_bounty() -> bool {
    true
}

pub(super) fn default_curtain_modifiers() -> [NativeF64Bits; 2] {
    [NativeF64Bits::ONE; 2]
}

impl Default for AresCountryState {
    fn default() -> Self {
        Self {
            phase: 0,
            parent_initialized: false,
            buildings: Vec::new(),
            loading: Default::default(),
            presentation: Default::default(),
            paradrop: Default::default(),
            power_plants: Vec::new(),
            degrades: None,
            can_be_driven: None,
            gives_bounty: default_gives_bounty(),
            start_in_multiplayer_with_const: false,
            start_in_multiplayer_types: None,
        }
    }
}

impl Hash for AresCountryState {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.phase.hash(state);
        self.parent_initialized.hash(state);
        self.buildings.hash(state);
        self.paradrop.hash(state);
        self.power_plants.hash(state);
        if let Some(value) = self.degrades {
            b"ares-country-degrades-v1".hash(state);
            value.hash(state);
        }
        if let Some(value) = self.can_be_driven {
            b"ares-country-driving-v1".hash(state);
            value.hash(state);
        }
        self.gives_bounty.hash(state);
        if self.start_in_multiplayer_with_const {
            b"ares-country-start-with-const-v1".hash(state);
        }
        if let Some(types) = &self.start_in_multiplayer_types {
            b"ares-country-start-types-v1".hash(state);
            types.hash(state);
        }
    }
}

impl CountryVeterancyState {

    pub(crate) fn start_in_multiplayer_types(
        &self,
    ) -> Option<&[crate::rules::superweapon_type::TechnoTypeReference]> {
        self.ares.start_in_multiplayer_types.as_deref()
    }

    pub(crate) fn gives_bounty(&self) -> bool {
        self.ares.gives_bounty
    }

    pub(crate) fn start_in_multiplayer_with_const(&self) -> bool {
        self.ares.start_in_multiplayer_with_const
    }

    pub(crate) fn can_be_driven_override(&self) -> Option<bool> {
        self.ares.can_be_driven
    }

    pub(crate) fn degrades_override(&self) -> Option<bool> {
        self.ares.degrades
    }

    pub(crate) fn loading(&self) -> &crate::rules::country_loading::AresCountryLoading {
        &self.ares.loading
    }

    pub(crate) fn presentation(
        &self,
    ) -> &crate::rules::ares_country_presentation::AresCountryPresentation {
        &self.ares.presentation
    }

    pub(crate) fn power_plants(&self) -> &[String] {
        &self.ares.power_plants
    }

    pub(crate) fn paradrop(&self) -> &crate::rules::ares_country_paradrop::AresCountryParadrop {
        &self.ares.paradrop
    }

    pub(crate) fn contains(&self, category: ObjectCategory, type_id: &str) -> bool {
        let members = match category {
            ObjectCategory::Infantry => &self.infantry,
            ObjectCategory::Vehicle => &self.units,
            ObjectCategory::Aircraft => &self.aircraft,

            ObjectCategory::Building => &self.ares.buildings,
        };
        members.iter().any(|id| id.eq_ignore_ascii_case(type_id))
    }
}
