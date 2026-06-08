use crate::rules::color_add::ColorAddTable;
use crate::rules::error::RulesError;
#[cfg(test)]
use crate::rules::ini_parser::IniSection;
use crate::rules::ini_parser::{IniFile, is_native_none_type_name};
use crate::rules::sound_ini::{EvaRegistry, SoundRegistry};

use crate::rules::object_image::ImageTheater;
#[cfg(test)]
use crate::rules::object_type::ObjectCategory;
#[cfg(test)]
use crate::rules::prerequisite::Prerequisite;
#[cfg(test)]
use crate::rules::prerequisite::PrerequisiteGroup;
#[cfg(test)]
use crate::rules::projectile_type::ProjectileArtState;
use crate::rules::ruleset::RuleSet;
#[cfg(test)]
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use super::{threat_coefficients, voxel_frame_catalog, voxel_model_plan};

mod ares_house_state;
mod ares_rules_ext;
mod general_projections;
mod pass_families;
mod pass_houses;
mod pass_processor;
mod pass_references;
mod pass_techno;
mod processed_layers;
mod processed_type;
mod registry_state;
mod type_projections;

#[cfg(test)]
use ares_house_state::AresCountryState;
use ares_house_state::{
    AresSideState, SideRegisteredTypes, default_curtain_modifiers, read_ares_type_ref,
    read_valueable_int_vector, read_valueable_type, read_valueable_type_vector,
};
pub(crate) use ares_house_state::{
    CountryProjection, CountryVeterancyState, SideProjection, read_nullable_type_vector,
};
pub(crate) use ares_rules_ext::{AresGeneralRules, AresGlobalControls};
use pass_processor::RulesPassProcessor;
pub(crate) use processed_type::{
    AnimTypeReferences, AresExplicitFactory, AresFactoryOwners, TechnoTypeReferences,
    UrbanTypeKind, VoxelAnimTypeReferences, WeaponSlots, WeaponState,
};
use processed_type::{
    EXPLICIT_RULE_TYPE_FAMILIES, PROJECTED_RULE_TYPE_FAMILIES, ProcessedType, RulesTypeFamily,
    SelectAnimRulesState, find_existing_type, find_or_construct_type, read_member,
};
pub(crate) use registry_state::{
    NativeRulesRegistryState, NativeTypeConstructionEvent, NativeTypeConstructionTrace,
    NativeTypeConstructorFamily,
};

pub(crate) fn abstract_type_stored_id(incoming: &str) -> String {
    incoming.chars().take(0x18).collect()
}

pub(crate) fn anim_type_runtime_keys<'a>(
    names: impl IntoIterator<Item = &'a str>,
) -> impl Iterator<Item = std::borrow::Cow<'a, str>> {

    let mut seen = std::collections::HashSet::new();
    names.into_iter().enumerate().map(move |(index, name)| {
        if seen.insert(name.to_ascii_uppercase()) {
            std::borrow::Cow::Borrowed(name)
        } else {
            std::borrow::Cow::Owned(format!("\0ANIM:{index}:{name}"))
        }
    })
}

pub(crate) fn anim_type_runtime_key<'a>(
    names: impl Iterator<Item = &'a str> + Clone,
    index: usize,
) -> Option<std::borrow::Cow<'a, str>> {
    let name = names.clone().nth(index)?;
    Some(
        if names
            .take(index)
            .any(|prior| prior.eq_ignore_ascii_case(name))
        {
            std::borrow::Cow::Owned(format!("\0ANIM:{index}:{name}"))
        } else {
            std::borrow::Cow::Borrowed(name)
        },
    )
}

pub(crate) fn house_type_index_of_name<'a>(
    incoming: &str,
    countries: impl Iterator<Item = (&'a str, Option<&'a str>)>,
) -> i32 {
    if incoming.eq_ignore_ascii_case("<random>") {
        return -2;
    }
    countries
        .enumerate()
        .find_map(|(index, (id, alias))| {
            (alias.is_some_and(|alias| alias.eq_ignore_ascii_case(incoming))
                || id.eq_ignore_ascii_case(incoming))
            .then(|| i32::try_from(index).expect("native Country index exceeds i32"))
        })
        .unwrap_or(-1)
}

pub(crate) fn house_type_mask_from_indices(indices: impl Iterator<Item = i32>) -> u32 {
    indices
        .filter(|&index| index != -1)
        .fold(0, |mask, index| mask | 1u32.wrapping_shl(index as u32))
}

pub(crate) fn ares_country_index_of_name<'a>(
    incoming: &str,
    countries: impl Iterator<Item = &'a str>,
) -> Option<crate::rules::ruleset::CountryIdx> {
    ares_type_index_of_name(incoming, countries).map(|index| {
        crate::rules::ruleset::CountryIdx(
            u16::try_from(index).expect("COUNTRY_LIMIT keeps the Country registry within u16"),
        )
    })
}

pub(crate) fn ares_type_index_of_name<'a>(
    incoming: &str,
    mut ids: impl Iterator<Item = &'a str>,
) -> Option<usize> {
    if is_native_none_type_name(incoming) {
        return None;
    }
    ids.position(|id| id.eq_ignore_ascii_case(incoming))
}

pub(crate) fn super_weapon_index_of_name<'a>(
    incoming: &str,
    mut ids: impl Iterator<Item = &'a str>,
) -> Option<usize> {
    ids.position(|id| id.eq_ignore_ascii_case(incoming))
}

pub(crate) const HOUSE_TYPE_PLAYER_AT_SELECTORS: std::ops::Range<i32> =
    0x117B..0x117B + crate::skirmish_launch::SKIRMISH_MAX_SLOT_COUNT as i32;

pub(crate) fn house_type_player_at(incoming: &str) -> Option<u8> {

    const _: () = assert!(crate::skirmish_launch::SKIRMISH_MAX_SLOT_COUNT <= 26 + 26 * 4);
    let letters = incoming.strip_prefix("<Player @ ")?.strip_suffix('>')?;
    let slot = match letters.as_bytes() {
        [letter @ b'A'..=b'Z'] => letter - b'A',

        [first @ b'A'..=b'D', letter @ b'A'..=b'Z'] => 26 + (first - b'A') * 26 + (letter - b'A'),
        _ => return None,
    };
    (usize::from(slot) < crate::skirmish_launch::SKIRMISH_MAX_SLOT_COUNT).then_some(slot)
}

pub fn house_type_player_at_text(index: i32) -> Option<String> {
    if !HOUSE_TYPE_PLAYER_AT_SELECTORS.contains(&index) {
        return None;
    }
    let slot = (index - HOUSE_TYPE_PLAYER_AT_SELECTORS.start) as u8;
    let text = if slot < 26 {
        char::from(b'A' + slot).to_string()
    } else {

        let block = (slot - 26) / 26;
        format!(
            "{}{}",
            char::from(b'A' + block),
            char::from(b'A' + (slot - 26) % 26)
        )
    };
    Some(format!("<Player @ {text}>"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RulesLayerKind {
    RulesMd,
    LangRule,
    GameMode,
    Scenario,
    Tmcj4f,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum RulesProcessContext {
    Ordinary,
    ScenarioReset {
        theater: ImageTheater,

        skip_root_color_add_and_mode: bool,
    },
}

#[derive(Debug, Clone)]
struct RulesLayer {
    kind: RulesLayerKind,
    ini: IniFile,
}

#[derive(Debug, Clone)]
pub struct RulesLayerStack {
    layers: Vec<RulesLayer>,

    ships_ares: bool,

    ares_keys_off: bool,

    kratos_setting: crate::util::kratos_launch::KratosSetting,

    npatch_setting: crate::util::npatch_launch::NpatchSetting,
}

impl RulesLayerStack {
    pub fn new(rulesmd: IniFile) -> Self {
        Self {
            layers: vec![RulesLayer {
                kind: RulesLayerKind::RulesMd,
                ini: rulesmd,
            }],

            ships_ares: crate::rules::ares_switch::ares_way(),
            ares_keys_off: false,
            kratos_setting: crate::util::kratos_launch::KratosSetting::Auto,
            npatch_setting: crate::util::npatch_launch::NpatchSetting::Auto,
        }
    }

    pub fn with_ares_mix(mut self, ships_ares: bool) -> Self {
        self.ships_ares = ships_ares;
        self
    }

    pub fn with_ares_keys_off(mut self, off: bool) -> Self {
        self.ares_keys_off = off;
        self
    }

    pub fn with_kratos_setting(
        mut self,
        setting: crate::util::kratos_launch::KratosSetting,
    ) -> Self {
        self.kratos_setting = setting;
        self
    }

    pub fn with_npatch_setting(
        mut self,
        setting: crate::util::npatch_launch::NpatchSetting,
    ) -> Self {
        self.npatch_setting = setting;
        self
    }

    pub fn push(&mut self, kind: RulesLayerKind, ini: IniFile) {
        self.layers.push(RulesLayer { kind, ini });
    }

    pub fn iter_passes(&self) -> impl Iterator<Item = (RulesLayerKind, &IniFile)> {
        self.layers.iter().map(|layer| (layer.kind, &layer.ini))
    }

    pub fn content_hash(&self) -> u64 {
        self.content_hash_for_layers(self.layers.len())
    }

    fn content_hash_for_layers(&self, layer_count: usize) -> u64 {
        let mut hasher = crate::util::state_hasher::StateHasher::new();
        "JIMAO_RULES_LAYER_STACK_V1".hash(&mut hasher);
        layer_count.hash(&mut hasher);
        for layer in &self.layers[..layer_count] {
            layer.kind.hash(&mut hasher);
            layer.ini.content_hash().hash(&mut hasher);
        }
        hasher.finish()
    }

    pub fn process(&self) -> Result<ProcessedRulesLayers, RulesError> {
        self.process_with_fixed_art(&IniFile::empty())
    }

    pub fn process_with_fixed_art(
        &self,
        fixed_art: &IniFile,
    ) -> Result<ProcessedRulesLayers, RulesError> {
        self.process_with_fixed_art_and_registry_state(
            fixed_art,
            NativeRulesRegistryState::new(self.ships_ares),
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn process_with_fixed_art_and_sounds(
        &self,
        fixed_art: &IniFile,
        fixed_sounds: &SoundRegistry,
    ) -> Result<ProcessedRulesLayers, RulesError> {
        self.process_with_fixed_art_and_registry_state_recovering(
            fixed_art,
            NativeRulesRegistryState::new(self.ships_ares),
            RulesProcessContext::Ordinary,
            &EvaRegistry::default(),
            fixed_sounds,
        )
        .map_err(NativeRulesProcessingFailure::into_error)
    }

    pub(crate) fn process_with_fixed_art_and_registry_state(
        &self,
        fixed_art: &IniFile,
        registry_state: NativeRulesRegistryState,
    ) -> Result<ProcessedRulesLayers, RulesError> {
        self.process_with_fixed_art_and_registry_state_recovering(
            fixed_art,
            registry_state,
            RulesProcessContext::Ordinary,
            &EvaRegistry::default(),
            &crate::rules::sound_ini::SoundRegistry::default(),
        )
        .map_err(NativeRulesProcessingFailure::into_error)
    }

    pub(crate) fn process_with_fixed_art_and_registry_state_recovering(
        &self,
        fixed_art: &IniFile,
        registry_state: NativeRulesRegistryState,
        context: RulesProcessContext,
        fixed_eva: &EvaRegistry,
        fixed_sounds: &SoundRegistry,
    ) -> Result<ProcessedRulesLayers, NativeRulesProcessingFailure> {
        self.process_internal(
            fixed_art,
            registry_state,
            context,
            fixed_eva,
            None::<fn(RuleSet)>,
            fixed_sounds,
        )
        .map(|(processed, _)| processed)
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn process_scenario<F, T>(
        &self,
        fixed_art: &IniFile,
        registry_state: NativeRulesRegistryState,
        context: RulesProcessContext,
        fixed_eva: &EvaRegistry,
        after_map: Option<F>,
        fixed_sounds: &SoundRegistry,
    ) -> Result<(ProcessedRulesLayers, Option<T>), NativeRulesProcessingFailure>
    where
        F: FnOnce(RuleSet) -> T,
    {
        self.process_internal(
            fixed_art,
            registry_state,
            context,
            fixed_eva,
            after_map,
            fixed_sounds,
        )
    }

    fn process_internal<F, T>(
        &self,
        fixed_art: &IniFile,
        registry_state: NativeRulesRegistryState,
        context: RulesProcessContext,
        fixed_eva: &EvaRegistry,
        mut after_map: Option<F>,
        fixed_sounds: &SoundRegistry,
    ) -> Result<(ProcessedRulesLayers, Option<T>), NativeRulesProcessingFailure>
    where
        F: FnOnce(RuleSet) -> T,
    {

        let (registry_state, mut root_color_add_reread, reset_color_add_after_root, theater) =
            match context {
                RulesProcessContext::Ordinary => {
                    (registry_state, None, false, ImageTheater::Uninitialized)
                }
                RulesProcessContext::ScenarioReset {
                    theater,
                    skip_root_color_add_and_mode,
                } => (
                    registry_state.destructive_reset(),
                    (!skip_root_color_add_and_mode).then_some(&self.layers[0].ini),
                    true,
                    theater,
                ),
            };
        let _ares_way = crate::rules::ares_switch::read_ares_way(registry_state.reads_ares_way);
        let mut processor = RulesPassProcessor::with_registry_state(registry_state);
        processor.image_theater = theater;
        let mut after_map_result = None;
        for (index, (kind, ini)) in self.iter_passes().enumerate() {
            if index > 0
                && kind != RulesLayerKind::LangRule
                && let Some(root) = root_color_add_reread.take()
            {

                processor.rules_color_add.apply_pass(root);
            }
            if let Err(error) = processor.apply_pass(
                ini,
                fixed_art,
                fixed_eva,
                kind == RulesLayerKind::RulesMd,
                fixed_sounds,
            ) {
                let (_, partial_trace) = processor.finish();
                return Err(NativeRulesProcessingFailure {
                    error,
                    partial_trace: Box::new(partial_trace),
                });
            }
            if index == 0 && reset_color_add_after_root {

                processor.rules_color_add = ColorAddTable::default();
            }
            if kind == RulesLayerKind::Scenario
                && let Some(after_map) = after_map.take()
            {
                let prefix = self.finish_rules(
                    processor.clone(),
                    fixed_art,
                    self.content_hash_for_layers(index + 1),
                );
                let rules = match RuleSet::from_processed_rules(&prefix) {
                    Ok(rules) => rules,
                    Err(error) => {
                        let (_, partial_trace) =
                            prefix.into_ini_and_native_type_construction_trace();
                        return Err(NativeRulesProcessingFailure {
                            error,
                            partial_trace: Box::new(partial_trace),
                        });
                    }
                };
                after_map_result = Some(after_map(rules));
            }
        }
        if let Some(root) = root_color_add_reread {
            processor.rules_color_add.apply_pass(root);
        }
        if matches!(context, RulesProcessContext::ScenarioReset { .. }) {

            processor.init_overlay_theater();
            processor.init_anim_theater();
        }
        Ok((
            self.finish_rules(
                processor,
                fixed_art,
                self.content_hash_for_layers(self.layers.len()),
            ),
            after_map_result,
        ))
    }

    fn finish_rules(
        &self,
        mut processor: RulesPassProcessor,
        fixed_art: &IniFile,
        content_hash: u64,
    ) -> ProcessedRulesLayers {

        let (_, reads) = crate::rules::ares_switch::record(|| {
            if let Some(infantry) = processor.families.get_mut(&RulesTypeFamily::Infantry) {
                for kind in infantry {
                    if !kind.body.read_bool("Fearless", false) {
                        let image = kind
                            .body
                            .read_name("Image", 2048)
                            .unwrap_or(&kind.native_stored_id);
                        kind.weapon_slots
                            .offsets
                            .read_kratos_infantry_flh(fixed_art.section_or_empty(image));
                    }
                }
            }
        });
        processor.ares_reads.absorb(reads);
        let ares_inputs = crate::rules::ares_switch::AresInputs::from_passes(
            &processor.ares_reads,
            self.ships_ares,
            self.ares_keys_off,
        );
        let kratos_inputs = crate::rules::kratos_switch::KratosInputs::from_passes(
            &processor.ares_reads,
            self.kratos_setting,
        );
        let npatch_inputs = crate::rules::npatch_switch::NPatchInputs::from_passes(
            &processor.ares_reads,
            self.npatch_setting,
        );
        let (ini, native_type_construction_trace) = processor.finish();
        ProcessedRulesLayers {
            ini,
            content_hash,
            native_type_construction_trace,
            ares_inputs,
            kratos_inputs,
            npatch_inputs,
        }
    }

}

#[derive(Debug)]
pub(crate) struct NativeRulesProcessingFailure {
    error: RulesError,
    partial_trace: Box<NativeTypeConstructionTrace>,
}

impl NativeRulesProcessingFailure {
    pub(crate) fn into_parts(self) -> (RulesError, NativeTypeConstructionTrace) {
        (self.error, *self.partial_trace)
    }

    fn into_error(self) -> RulesError {
        self.error
    }
}

pub(crate) fn process_native_rules_cold_start(
    registry_state: NativeRulesRegistryState,
    selected_rules_root: &IniFile,
    fixed_art: &IniFile,
    langrule: Option<&IniFile>,
    fixed_eva: &EvaRegistry,
    fixed_sounds: &SoundRegistry,
) -> Result<NativeTypeConstructionTrace, RulesError> {
    process_native_rules_cold_start_inner(
        registry_state,
        selected_rules_root,
        fixed_art,
        langrule,
        fixed_eva,
        fixed_sounds,
    )
    .map(|(trace, _phase_event_counts)| trace)
}

fn process_native_rules_cold_start_inner(
    registry_state: NativeRulesRegistryState,
    selected_rules_root: &IniFile,
    fixed_art: &IniFile,
    langrule: Option<&IniFile>,
    fixed_eva: &EvaRegistry,
    fixed_sounds: &SoundRegistry,
) -> Result<(NativeTypeConstructionTrace, [usize; 5]), RulesError> {
    let _ares_way = crate::rules::ares_switch::read_ares_way(registry_state.reads_ares_way);
    let mut processor = RulesPassProcessor::with_registry_state(registry_state);

    processor.allocate_colors(selected_rules_root);
    processor.rules_color_add.apply_pass(selected_rules_root);
    processor.allocate_audio_visual_references(selected_rules_root, fixed_sounds);
    let after_audio_visual = processor.native_type_construction_events.len();
    if let Some(langrule) = langrule {
        processor.apply_pass(langrule, fixed_art, fixed_eva, false, fixed_sounds)?;
    }
    processor.allocate_explicit_family(
        selected_rules_root,
        "Animations",
        RulesTypeFamily::Animation,
        0x20,
    );
    let after_animation_master = processor.native_type_construction_events.len();
    processor.process_anim_family(fixed_art, fixed_sounds);
    let after_animation_bodies = processor.native_type_construction_events.len();
    processor.allocate_explicit_family(
        selected_rules_root,
        "BuildingTypes",
        RulesTypeFamily::Building,
        0x20,
    );
    let after_building_master = processor.native_type_construction_events.len();
    processor.process_techno_family(
        RulesTypeFamily::Building,
        selected_rules_root,
        fixed_art,
        fixed_sounds,
    );
    let after_building_bodies = processor.native_type_construction_events.len();
    let (_, trace) = processor.finish();
    Ok((
        trace,
        [
            after_audio_visual,
            after_animation_master,
            after_animation_bodies,
            after_building_master,
            after_building_bodies,
        ],
    ))
}

pub(crate) fn process_native_noncampaign_rules_prepass(
    registry_state: NativeRulesRegistryState,
    selected_rules_root: &IniFile,
) -> NativeTypeConstructionTrace {
    process_native_noncampaign_rules_prepass_inner(registry_state, selected_rules_root).0
}

pub(crate) fn process_native_campaign_rules_prepass(
    registry_state: NativeRulesRegistryState,
    scenario_named_ini: Option<&IniFile>,
    fixed_art: &IniFile,
    fixed_eva: &EvaRegistry,
    fixed_sounds: &SoundRegistry,
) -> Result<NativeTypeConstructionTrace, NativeRulesProcessingFailure> {
    let _ares_way = crate::rules::ares_switch::read_ares_way(registry_state.reads_ares_way);
    let mut processor = RulesPassProcessor::with_registry_state(registry_state);
    if let Some(ini) = scenario_named_ini
        && let Err(error) = processor.apply_pass(ini, fixed_art, fixed_eva, false, fixed_sounds)
    {
        let (_, partial_trace) = processor.finish();
        return Err(NativeRulesProcessingFailure {
            error,
            partial_trace: Box::new(partial_trace),
        });
    }
    let (_, trace) = processor.finish();
    Ok(trace)
}

fn process_native_noncampaign_rules_prepass_inner(
    registry_state: NativeRulesRegistryState,
    selected_rules_root: &IniFile,
) -> (NativeTypeConstructionTrace, [usize; 3]) {
    let _ares_way = crate::rules::ares_switch::read_ares_way(registry_state.reads_ares_way);
    let mut processor = RulesPassProcessor::with_registry_state(registry_state);
    processor.allocate_explicit_family(
        selected_rules_root,
        "Countries",
        RulesTypeFamily::Country,
        0x20,
    );
    let after_countries = processor.native_type_construction_events.len();
    processor.allocate_general_references(selected_rules_root);
    let after_general = processor.native_type_construction_events.len();
    processor.process_house_family(selected_rules_root, true);
    let after_house_bodies = processor.native_type_construction_events.len();
    let (_, trace) = processor.finish();
    (trace, [after_countries, after_general, after_house_bodies])
}

pub(crate) fn read_native_multiplayer_country(
    registry: NativeRulesRegistryState,
    root: &IniFile,
    settings: &IniFile,
    current: i32,
) -> (i32, NativeTypeConstructionTrace) {
    let _ares_way = crate::rules::ares_switch::read_ares_way(registry.reads_ares_way);
    let mut processor = RulesPassProcessor::with_registry_state(registry);
    processor.allocate_explicit_family(root, "Countries", RulesTypeFamily::Country, 0x20);
    let name = settings
        .section_or_empty("MultiPlayer")
        .read_string("Side", "", 0x80);
    let index = if name.is_empty() {
        current
    } else if let Some(player) = house_type_player_at(&name) {
        HOUSE_TYPE_PLAYER_AT_SELECTORS.start + i32::from(player)
    } else {
        let found = processor.country_index_of_name(&name);
        if found != -1 {
            found
        } else {

            processor
                .find_or_construct_within_bound(RulesTypeFamily::Country, &name)
                .map_or(current, |index| {
                    i32::try_from(index).expect("Country index is within JIM's u16 bound")
                })
        }
    };
    (index, processor.finish().1)
}

pub(crate) fn refresh_native_multiplayer_country_bodies(
    registry: NativeRulesRegistryState,
    root: &IniFile,
) -> NativeTypeConstructionTrace {
    let _ares_way = crate::rules::ares_switch::read_ares_way(registry.reads_ares_way);
    let mut processor = RulesPassProcessor::with_registry_state(registry);
    processor.process_house_family(root, true);
    processor.finish().1
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
struct GeneralTypeLists {
    metallic_debris: Vec<String>,
    bridge_explosions: Vec<String>,
    weather_con_clouds: Vec<String>,
    weather_con_bolts: Vec<String>,

    paradrop_infantry: [Vec<String>; 4],

    anim_to_infantry: Vec<String>,

    default_mirage_disguises: Vec<String>,

    infantry_disguises: [Option<String>; 3],

    secret_lab_choices: [Vec<String>; 3],
}

const PARADROP_INFANTRY_KEYS: [&str; 4] = [
    "AmerParaDropInf",
    "AllyParaDropInf",
    "SovParaDropInf",
    "YuriParaDropInf",
];

const ARES_GENERAL_LISTS: [(&str, RulesTypeFamily); 17] = [
    ("AmerParaDropInf", RulesTypeFamily::Infantry),
    ("AllyParaDropInf", RulesTypeFamily::Infantry),
    ("SovParaDropInf", RulesTypeFamily::Infantry),
    ("YuriParaDropInf", RulesTypeFamily::Infantry),
    ("AnimToInfantry", RulesTypeFamily::Infantry),
    ("SecretInfantry", RulesTypeFamily::Infantry),
    ("SecretUnits", RulesTypeFamily::Vehicle),
    ("SecretBuildings", RulesTypeFamily::Building),
    ("HarvesterUnit", RulesTypeFamily::Vehicle),
    ("BaseUnit", RulesTypeFamily::Vehicle),
    ("PadAircraft", RulesTypeFamily::Aircraft),
    ("Shipyard", RulesTypeFamily::Building),
    ("RepairBay", RulesTypeFamily::Building),
    ("WeatherConClouds", RulesTypeFamily::Animation),
    ("WeatherConBolts", RulesTypeFamily::Animation),
    ("BridgeExplosions", RulesTypeFamily::Animation),
    ("DefaultMirageDisguises", RulesTypeFamily::Terrain),
];

#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct ProcessedRulesLayers {
    ini: IniFile,
    content_hash: u64,
    native_type_construction_trace: NativeTypeConstructionTrace,

    ares_inputs: crate::rules::ares_switch::AresInputs,

    #[serde(default)]
    kratos_inputs: crate::rules::kratos_switch::KratosInputs,

    #[serde(default)]
    npatch_inputs: crate::rules::npatch_switch::NPatchInputs,
}

#[cfg(all(test, tests_rules_a_n))]
#[path = "native_processing_tests.rs"]
mod tests;

#[cfg(all(test, tests_rules_a_n))]
#[path = "ares_country_veterancy_tests.rs"]
mod ares_country_veterancy_tests;

#[cfg(all(test, tests_rules_a_n))]
#[path = "ares_factory_owners_tests.rs"]
mod ares_factory_owners_tests;

#[cfg(all(test, tests_rules_a_n))]
#[path = "side_registry_tests.rs"]
mod side_registry_tests;

#[cfg(all(test, tests_rules_a_n))]
#[path = "ares_side_sidebar_tests.rs"]
mod ares_side_sidebar_tests;

#[cfg(all(test, tests_rules_a_n))]
#[path = "ares_country_paradrop_tests.rs"]
mod ares_country_paradrop_tests;

#[cfg(all(test, tests_rules_a_n))]
#[path = "ares_country_power_plants_tests.rs"]
mod ares_country_power_plants_tests;

#[cfg(all(test, tests_rules_a_n))]
#[path = "ares_country_presentation_tests.rs"]
mod ares_country_presentation_tests;

#[cfg(all(test, tests_rules_a_n))]
#[path = "ares_side_defaults_tests.rs"]
mod ares_side_defaults_tests;

#[cfg(all(test, tests_rules_a_n))]
#[path = "native_tech_level_tests.rs"]
mod native_tech_level_tests;

#[cfg(all(test, tests_rules_a_n))]
#[path = "projectile_art_tests.rs"]
mod projectile_art_tests;

#[cfg(all(test, tests_rules_a_n))]
#[path = "weapon_speed_tests.rs"]
mod weapon_speed_tests;

#[cfg(all(test, tests_rules_a_n))]
#[path = "weapon_registry_tests.rs"]
mod weapon_registry_tests;

#[cfg(all(test, tests_rules_a_n))]
#[path = "guided_controls_tests.rs"]
mod guided_controls_tests;

#[cfg(all(test, tests_rules_a_n))]
#[path = "select_anim_rules_tests.rs"]
mod select_anim_rules_tests;

#[cfg(all(test, tests_rules_a_n))]
#[path = "approach_rules_tests.rs"]
mod approach_rules_tests;

#[cfg(all(test, tests_rules_a_n))]
#[path = "chrono_beam_rules_tests.rs"]
mod chrono_beam_rules_tests;

#[cfg(all(test, tests_rules_a_n))]
#[path = "control_line_rules_tests.rs"]
mod control_line_rules_tests;

#[cfg(all(test, tests_rules_a_n))]
#[path = "disguise_cursor_rules_tests.rs"]
mod disguise_cursor_rules_tests;

#[cfg(all(test, tests_rules_a_n))]
#[path = "native_type_reader_tests.rs"]
mod native_type_reader_tests;

#[cfg(all(test, tests_rules_a_n))]
#[path = "ares_side_eva_tests.rs"]
mod ares_side_eva_tests;

#[cfg(all(test, tests_rules_a_n))]
#[path = "ares_country_loading_tests.rs"]
mod ares_country_loading_tests;
