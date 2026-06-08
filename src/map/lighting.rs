#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::panic, clippy::unreachable)
)]

use std::collections::HashMap;

use crate::rules::art_data::AnimTypeRuntimeConfig;
use crate::rules::ini_parser::IniFile;
use crate::util::lookup_hash::LookupMap;

pub const LIGHT_UNIT: i32 = 1000;

pub const LIGHT_CLAMP_MIN: i32 = 0;

pub const LIGHT_CLAMP_MAX: i32 = 2000;

pub const LIGHT_SCALE16_IDENTITY: i32 = 0x10000;

pub const GROUND_LEVEL_UNIT_SCALE: i32 = LIGHT_UNIT;

pub const LEPTONS_PER_CELL: i32 = crate::util::lepton::LEPTONS_PER_CELL_I32;

const HALF_CELL_LEPTONS: i32 = LEPTONS_PER_CELL / 2;
const BOTTOM_LEVEL_OFFSET: i32 = 4;
const DETAIL_LOW_RGB_MASK: i32 = !127;
const DETAIL_MEDIUM_RGB_MASK: i32 = !63;
const DETAIL_HIGH_RGB_MASK: i32 = !31;

pub const DEFAULT_TINT: [f32; 3] = [1.0, 1.0, 1.0];

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct LightingConfig {

    pub ambient: f32,

    pub red: f32,

    pub green: f32,

    pub blue: f32,

    pub ground: f32,

    pub level: f32,

    pub ion_ambient: f32,

    pub ion_red: f32,

    pub ion_green: f32,

    pub ion_blue: f32,

    pub ion_ground: f32,

    pub ion_level: f32,
}

impl Default for LightingConfig {
    fn default() -> Self {
        Self {
            ambient: 1.0,
            red: 1.0,
            green: 1.0,
            blue: 1.0,
            ground: 0.05,
            level: 0.008,
            ion_ambient: 0.87,
            ion_red: 0.30,
            ion_green: 0.40,
            ion_blue: 0.75,
            ion_ground: 0.0,
            ion_level: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LightingProfileUnits {
    pub ambient_percent: i32,
    pub red_percent: i32,
    pub green_percent: i32,
    pub blue_percent: i32,
    pub ground_units: i32,
    pub level_units: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellRelightProfile {
    pub units: LightingProfileUnits,
    pub top_level_units: i32,
}

impl From<LightingProfileUnits> for CellRelightProfile {
    fn from(units: LightingProfileUnits) -> Self {
        Self {
            units,
            top_level_units: units.level_units,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ParsedLightingProfiles {
    pub normal: LightingProfileUnits,
    pub ion: LightingProfileUnits,

    pub dominator: LightingProfileUnits,

    pub dominator_change_rate: i32,

    pub nuke_change_rate: i32,
}

pub type LightRgbKey = [i32; 3];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LightProfileId(pub usize);

#[derive(Debug, Clone, PartialEq)]
pub struct LightProfile {
    pub id: LightProfileId,

    pub rgb_key: LightRgbKey,

    normal_rgb_key: LightRgbKey,
    alternate_rgb_key: LightRgbKey,
    use_alternate: bool,
}

#[derive(Debug, Clone)]
pub struct LightProfileCache {
    profiles: Vec<LightProfile>,
    by_key: HashMap<LightRgbKey, LightProfileId>,

    constructor_alternate_rgb: Option<LightRgbKey>,
}

impl LightProfileCache {
    pub fn new() -> Self {
        let mut cache = Self {
            profiles: Vec::new(),
            by_key: HashMap::new(),
            constructor_alternate_rgb: None,
        };
        cache.profile_id_for_rgb(DEFAULT_TINT);
        cache
    }

    pub fn default_profile_id(&self) -> LightProfileId {
        LightProfileId(0)
    }

    pub fn profile_id_for_rgb(&mut self, rgb: [f32; 3]) -> LightProfileId {
        let key = rgb_to_key(rgb);
        self.profile_id_for_key(key)
    }

    pub fn profile_id_for_key(&mut self, key: LightRgbKey) -> LightProfileId {
        if let Some(id) = self.by_key.get(&key).copied() {
            return id;
        }
        let id = LightProfileId(self.profiles.len());
        self.profiles.push(LightProfile {
            id,
            rgb_key: key,
            normal_rgb_key: key.map(|v| v.clamp(0, 2000)),
            alternate_rgb_key: self
                .constructor_alternate_rgb
                .unwrap_or(key)
                .map(|v| v.clamp(0, 2000)),
            use_alternate: self.constructor_alternate_rgb.is_some(),
        });
        self.by_key.insert(key, id);
        id
    }

    pub fn get(&self, id: LightProfileId) -> Option<&LightProfile> {
        self.profiles.get(id.0)
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.profiles.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.profiles.is_empty()
    }
}

impl Default for LightProfileCache {
    fn default() -> Self {
        Self::new()
    }
}

impl LightProfile {
    fn neutral_scheme() -> Self {
        Self {
            id: LightProfileId(0),
            rgb_key: [1000; 3],
            normal_rgb_key: [1000; 3],
            alternate_rgb_key: [1000; 3],
            use_alternate: false,
        }
    }

    fn palette_rgb(&self) -> LightRgbKey {
        if self.use_alternate {
            self.alternate_rgb_key
        } else {
            self.normal_rgb_key
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct CellLight {
    pub profile_id: LightProfileId,

    pub rgb_key: LightRgbKey,

    pub raw_rgb: LightRgbKey,

    pub scale16: i32,

    pub raw_additive_intensity: i32,

    pub additive_intensity: i32,

    pub raw_top_scalar: i32,

    pub raw_bottom_scalar: i32,
    pub top_scalar: i32,
    pub common_scalar: i32,
    pub bottom_scalar: i32,
}

impl CellLight {

    pub fn refresh_retained_scalars(&mut self, profile: LightingProfileUnits, level: u8) {
        let ambient = (profile.ambient_percent.wrapping_mul(1000) / 100) as i16;
        let base = ambient.wrapping_add(self.additive_intensity as i16);
        let level_units = profile.level_units as i16;
        let ground = profile.ground_units as i16;
        let height = i16::from(level as i8);
        let top = base.wrapping_add(level_units.wrapping_mul(height).wrapping_sub(ground));
        let bottom = base.wrapping_add(
            level_units
                .wrapping_mul(height.wrapping_add(4))
                .wrapping_sub(ground),
        );
        let scaled = |value: i16| {

            (i32::from(value).wrapping_mul(self.scale16) >> 16) as i16
        };
        self.raw_top_scalar = i32::from(top);
        self.raw_bottom_scalar = i32::from(bottom);
        self.top_scalar = i32::from(top).clamp(LIGHT_CLAMP_MIN, LIGHT_CLAMP_MAX);
        self.common_scalar = i32::from(scaled(top)).clamp(LIGHT_CLAMP_MIN, LIGHT_CLAMP_MAX);
        self.bottom_scalar = i32::from(scaled(bottom)).clamp(LIGHT_CLAMP_MIN, LIGHT_CLAMP_MAX);
    }

    pub fn new(
        profile_id: LightProfileId,
        rgb_key: LightRgbKey,
        raw_rgb: LightRgbKey,
        scale16: i32,
        raw_additive_intensity: i32,
        additive_intensity: i32,
        raw_top_scalar: i32,
        raw_bottom_scalar: i32,
        top_scalar: i32,
        common_scalar: i32,
        bottom_scalar: i32,
    ) -> Self {
        Self {
            profile_id,
            rgb_key,
            raw_rgb,
            scale16,
            raw_additive_intensity,
            additive_intensity,
            raw_top_scalar,
            raw_bottom_scalar,
            top_scalar,
            common_scalar,
            bottom_scalar,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn compatibility(
        profile_id: LightProfileId,
        rgb_key: LightRgbKey,
        common_scalar: i32,
    ) -> Self {
        let scalar = common_scalar.clamp(LIGHT_CLAMP_MIN, LIGHT_CLAMP_MAX);
        Self::new(
            profile_id,
            rgb_key,
            rgb_key,
            LIGHT_SCALE16_IDENTITY,
            0,
            0,
            common_scalar,
            common_scalar,
            scalar,
            scalar,
            scalar,
        )
    }
}

pub fn native_lighting_cells(
    terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
    size_width: i32,
) -> impl Iterator<Item = (u16, u16)> {
    terrain
        .native_cell_iterator(size_width)
        .map(|cell| (cell.rx, cell.ry))
}

#[derive(Debug, Clone)]
pub struct CellLightGrid {

    cells: LookupMap<(u16, u16), CellLight>,
    profiles: LightProfileCache,
    detail_level: u32,

    scheme_profile: LightProfile,

    restore_history: Option<LightRgbKey>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SavedCellLighting {

    pub cells: Vec<((u16, u16), i32, i32, i32)>,
}

impl CellLightGrid {
    pub fn new() -> Self {
        Self {
            cells: LookupMap::default(),
            profiles: LightProfileCache::new(),
            detail_level: 2,
            scheme_profile: LightProfile::neutral_scheme(),
            restore_history: None,
        }
    }

    #[cfg(test)]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            cells: LookupMap::with_capacity_and_hasher(capacity, Default::default()),
            profiles: LightProfileCache::new(),
            detail_level: 2,
            scheme_profile: LightProfile::neutral_scheme(),
            restore_history: None,
        }
    }

    fn with_detail_level(detail_level: u32) -> Self {
        Self {
            cells: LookupMap::default(),
            profiles: LightProfileCache::new(),
            detail_level: detail_level.min(2),
            scheme_profile: LightProfile::neutral_scheme(),
            restore_history: None,
        }
    }

    pub fn saved_local_lighting(&self) -> SavedCellLighting {
        let mut cells: Vec<_> = self
            .cells()
            .map(|(cell, light)| {
                (
                    cell,
                    light.scale16,
                    i32::from(light.additive_intensity as i16),
                    light.top_scalar,
                )
            })
            .collect();
        cells.sort_by_key(|row| row.0);
        SavedCellLighting { cells }
    }

    pub fn stage_saved_local_lighting(
        &mut self,
        saved: &SavedCellLighting,
        process_normal_rgb: LightRgbKey,
    ) {
        self.apply_saved_local_lighting(saved);
        self.restore_history = Some(process_normal_rgb);
    }

    pub fn take_saved_local_lighting(&mut self) -> Option<(SavedCellLighting, LightRgbKey)> {
        self.restore_history
            .take()
            .map(|normal| (self.saved_local_lighting(), normal))
    }

    pub fn apply_saved_local_lighting(&mut self, saved: &SavedCellLighting) {
        for &(cell, scale16, additive, top) in &saved.cells {
            if let Some(light) = self.cells.get_mut(&cell) {
                light.scale16 = scale16;
                light.additive_intensity = additive;
                light.raw_additive_intensity = additive;
                light.top_scalar = top;
            }
        }
    }

    pub fn profiles(&self) -> &LightProfileCache {
        &self.profiles
    }

    pub fn set_alternate_rgb(&mut self, rgb: Option<LightRgbKey>) {
        for profile in self
            .profiles
            .profiles
            .iter_mut()
            .chain(std::iter::once(&mut self.scheme_profile))
        {
            if let Some(rgb) = rgb {
                profile.alternate_rgb_key = rgb.map(|v| v.clamp(0, 2000));
            }
            profile.use_alternate = rgb.is_some();
        }
    }

    pub fn set_constructor_alternate_rgb(&mut self, rgb: Option<LightRgbKey>) {
        self.profiles.constructor_alternate_rgb = rgb.map(|rgb| rgb.map(|v| v.clamp(0, 2000)));
    }

    pub fn constructor_alternate_rgb(&self) -> Option<LightRgbKey> {
        self.profiles.constructor_alternate_rgb
    }

    pub fn retint_normal_rgb(&mut self, rgb: LightRgbKey) {
        let rgb = rgb.map(|v| v.clamp(0, 2000));
        for profile in self
            .profiles
            .profiles
            .iter_mut()
            .chain(std::iter::once(&mut self.scheme_profile))
        {
            profile.normal_rgb_key = rgb;
            profile.use_alternate = false;
        }
        self.profiles.by_key.clear();

        self.profiles.by_key.insert([1000; 3], LightProfileId(0));
        for profile in self.profiles.profiles.iter().skip(1) {
            self.profiles
                .by_key
                .entry(profile.normal_rgb_key)
                .or_insert(profile.id);
        }
    }

    pub fn palette_rgb(&self, id: LightProfileId) -> LightRgbKey {
        self.profiles
            .get(id)
            .map_or([1000; 3], LightProfile::palette_rgb)
    }

    pub fn color_scheme_rgb(&self) -> LightRgbKey {
        self.scheme_profile.palette_rgb()
    }

    pub fn color_scheme_normal_rgb(&self) -> LightRgbKey {
        self.scheme_profile.normal_rgb_key
    }

    pub fn restore_color_scheme_normal_rgb(&mut self, rgb: LightRgbKey) {
        self.scheme_profile.normal_rgb_key = rgb;
    }

    pub fn reset_cell_converts(&mut self, constructor_rgb: Option<LightRgbKey>) {
        self.profiles = LightProfileCache::new();
        self.set_constructor_alternate_rgb(constructor_rgb);
        if let Some(rgb) = self.profiles.constructor_alternate_rgb {
            self.profiles.profiles[0].alternate_rgb_key = rgb;
            self.profiles.profiles[0].use_alternate = true;
        }
        for light in self.cells.values_mut() {
            light.profile_id = LightProfileId(0);
        }
    }

    pub fn palette_rows(&self, id: LightProfileId) -> u32 {
        self.profiles.get(id).map_or(53, |profile| {
            if profile.rgb_key.iter().sum::<i32>() < 2000 {
                27
            } else {
                53
            }
        })
    }

    pub fn refresh_retained_scalars<I>(&mut self, heights: I, profile: LightingProfileUnits)
    where
        I: IntoIterator<Item = ((u16, u16), u8)>,
    {
        for (cell, height) in heights {
            if let Some(light) = self.cells.get_mut(&cell) {
                light.refresh_retained_scalars(profile, height);
            }
        }
    }

    pub fn insert_light(&mut self, cell: (u16, u16), light: CellLight) {
        self.cells.insert(cell, light);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn insert_profiled_light(&mut self, cell: (u16, u16), rgb: [f32; 3], common_scalar: f32) {
        let profile_id = self.profiles.profile_id_for_rgb(rgb);
        let rgb_key = rgb_to_key(rgb);
        self.insert_light(
            cell,
            CellLight::compatibility(profile_id, rgb_key, light_float_to_units(common_scalar)),
        );
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_compat_tint(&mut self, cell: (u16, u16), tint: [f32; 3]) {
        self.insert_profiled_light(cell, tint, 1.0);
    }

    pub fn cells(&self) -> impl Iterator<Item = ((u16, u16), &CellLight)> {
        self.cells.iter().map(|(cell, light)| (*cell, light))
    }

    pub fn cell_light_at(&self, cell: (u16, u16)) -> Option<&CellLight> {
        self.cells.get(&cell)
    }

    pub fn tint_at(&self, cell: (u16, u16)) -> Option<[f32; 3]> {
        let light = self.cells.get(&cell)?;
        Some(self.tint_for_light(light))
    }

    pub fn tint_or_default(&self, cell: (u16, u16)) -> [f32; 3] {
        self.tint_at(cell).unwrap_or(DEFAULT_TINT)
    }

    pub fn techno_tint_at(&self, cell: (u16, u16)) -> [f32; 3] {
        self.tint_or_default(cell)
    }

    pub fn body_tint_at(&self, cell: (u16, u16), extra_light: i32) -> [f32; 3] {
        self.tint_for_top_scalar_with_extra_or_default(cell, extra_light)
    }

    pub fn building_body_tint_at(&self, cell: (u16, u16)) -> [f32; 3] {
        self.techno_tint_at(cell)
    }

    pub fn overlay_tint_at(&self, cell: (u16, u16)) -> [f32; 3] {
        self.tint_or_default(cell)
    }

    pub fn terrain_object_tint_for_type(
        &self,
        cell: (u16, u16),
        spawns_tiberium: bool,
    ) -> [f32; 3] {
        if spawns_tiberium {
            self.tint_for_top_scalar_or_default(cell)
        } else {
            self.tint_for_common_scalar_or_default(cell)
        }
    }

    pub fn terrain_tile_tint_at(&self, cell: (u16, u16)) -> [f32; 3] {
        self.tint_for_common_scalar_or_default(cell)
    }

    pub fn anim_tint_at(&self, cell: (u16, u16), art: Option<&AnimTypeRuntimeConfig>) -> [f32; 3] {
        if art.is_some_and(|config| config.use_normal_light) {
            return DEFAULT_TINT;
        }
        self.tint_or_default(cell)
    }

    pub fn bridge_body_tint_at(&self, cell: (u16, u16)) -> [f32; 3] {
        self.tint_or_default(cell)
    }

    fn tint_for_light(&self, light: &CellLight) -> [f32; 3] {
        self.tint_for_light_scalar(light, light.common_scalar)
    }

    fn tint_for_top_scalar_or_default(&self, cell: (u16, u16)) -> [f32; 3] {
        let Some(light) = self.cells.get(&cell) else {
            return DEFAULT_TINT;
        };
        self.tint_for_light_scalar(light, light.top_scalar)
    }

    fn tint_for_top_scalar_with_extra_or_default(
        &self,
        cell: (u16, u16),
        extra_light: i32,
    ) -> [f32; 3] {
        let Some(light) = self.cells.get(&cell) else {
            return self.tint_for_profile_scalar(
                self.profiles.default_profile_id(),
                extra_light_scalar(LIGHT_UNIT, extra_light),
            );
        };
        self.tint_for_light_scalar(light, extra_light_scalar(light.top_scalar, extra_light))
    }

    fn tint_for_common_scalar_or_default(&self, cell: (u16, u16)) -> [f32; 3] {
        let Some(light) = self.cells.get(&cell) else {
            return DEFAULT_TINT;
        };
        self.tint_for_light_scalar(light, light.common_scalar)
    }

    fn tint_for_light_scalar(&self, light: &CellLight, scalar: i32) -> [f32; 3] {
        self.tint_for_profile_scalar(light.profile_id, scalar)
    }

    fn tint_for_profile_scalar(&self, profile_id: LightProfileId, scalar: i32) -> [f32; 3] {
        let profile = self
            .profiles
            .get(profile_id)
            .or_else(|| self.profiles.get(self.profiles.default_profile_id()))
            .expect("default light profile is always present");
        let scalar = scalar as f32 / LIGHT_UNIT as f32;
        key_to_rgb(profile.palette_rgb()).map(|channel| channel * scalar)
    }
}

fn extra_light_scalar(top_scalar: i32, extra_light: i32) -> i32 {
    top_scalar.wrapping_add(extra_light)
}

impl Default for CellLightGrid {
    fn default() -> Self {
        Self::new()
    }
}

fn rgb_to_key(rgb: [f32; 3]) -> LightRgbKey {
    [
        (rgb[0] * LIGHT_UNIT as f32).round() as i32,
        (rgb[1] * LIGHT_UNIT as f32).round() as i32,
        (rgb[2] * LIGHT_UNIT as f32).round() as i32,
    ]
}

fn key_to_rgb(key: LightRgbKey) -> [f32; 3] {
    [
        key[0] as f32 / LIGHT_UNIT as f32,
        key[1] as f32 / LIGHT_UNIT as f32,
        key[2] as f32 / LIGHT_UNIT as f32,
    ]
}

pub fn parse_lighting(ini: &IniFile) -> LightingConfig {
    let section = match ini.section("Lighting") {
        Some(s) => s,
        None => return LightingConfig::default(),
    };
    LightingConfig {
        ambient: section.read_double("Ambient", 1.0) as f32,
        red: section.read_double("Red", 1.0) as f32,
        green: section.read_double("Green", 1.0) as f32,
        blue: section.read_double("Blue", 1.0) as f32,
        ground: section.read_double("Ground", 0.05) as f32,
        level: section.read_double("Level", 0.008) as f32,
        ion_ambient: section.read_double("IonAmbient", 0.87) as f32,
        ion_red: section.read_double("IonRed", 0.30) as f32,
        ion_green: section.read_double("IonGreen", 0.40) as f32,
        ion_blue: section.read_double("IonBlue", 0.75) as f32,
        ion_ground: section.read_double("IonGround", 0.0) as f32,
        ion_level: section.read_double("IonLevel", 0.0) as f32,
    }
}

pub fn parse_lighting_profiles(ini: &IniFile) -> ParsedLightingProfiles {
    let Some(section) = ini.section("Lighting") else {
        return ParsedLightingProfiles::default();
    };
    let percent =
        |key: &str, default: f64| quantize_scenario_light(section.read_double(key, default), 100);

    let ground_level = |key: &str, default: f64| {
        quantize_scenario_light(section.read_double(key, default), GROUND_LEVEL_UNIT_SCALE)
    };
    ParsedLightingProfiles {
        normal: LightingProfileUnits {
            ambient_percent: percent("Ambient", 1.0),
            red_percent: percent("Red", 1.0),
            green_percent: percent("Green", 1.0),
            blue_percent: percent("Blue", 1.0),
            ground_units: ground_level("Ground", 0.05),
            level_units: ground_level("Level", 0.008),
        },
        ion: LightingProfileUnits {
            ambient_percent: percent("IonAmbient", 0.87),
            red_percent: percent("IonRed", 0.30),
            green_percent: percent("IonGreen", 0.40),
            blue_percent: percent("IonBlue", 0.75),
            ground_units: ground_level("IonGround", 0.0),
            level_units: ground_level("IonLevel", 0.0),
        },

        dominator: LightingProfileUnits {
            ambient_percent: percent("DominatorAmbient", 1.5),
            red_percent: percent("DominatorRed", 0.85),
            green_percent: percent("DominatorGreen", 0.2),
            blue_percent: percent("DominatorBlue", 0.3),
            ground_units: ground_level("DominatorGround", 0.0),
            level_units: ground_level("DominatorLevel", 0.0),
        },
        dominator_change_rate: ground_level(
            "DominatorAmbientChangeRate",
            f64::from(DOMINATOR_CHANGE_RATE_DEFAULT as f32 * 0.001_f32),
        ),

        nuke_change_rate: crate::util::native_x87::MaskedX87Chop53::ftol_i32_low_masked(
            crate::util::native_x87::MaskedX87Chop53::load_f64(
                crate::util::native_x87::NativeF64Bits::from_bits(
                    section
                        .read_double("NukeAmbientChangeRate", f64::from(NUKE_CHANGE_RATE_DEFAULT))
                        .to_bits(),
                ),
            ),
        ),
    }
}

const DOMINATOR_CHANGE_RATE_DEFAULT: i32 = 1;

pub const NUKE_CHANGE_RATE_DEFAULT: i32 = 1;

impl Default for ParsedLightingProfiles {
    fn default() -> Self {
        Self {
            normal: LightingProfileUnits {
                ambient_percent: 100,
                red_percent: 100,
                green_percent: 100,
                blue_percent: 100,
                ground_units: 50,
                level_units: 8,
            },
            ion: LightingProfileUnits {
                ambient_percent: 87,
                red_percent: 30,
                green_percent: 40,
                blue_percent: 75,
                ground_units: 0,
                level_units: 0,
            },
            dominator: LightingProfileUnits {
                ambient_percent: 150,
                red_percent: 85,
                green_percent: 20,
                blue_percent: 30,
                ground_units: 0,
                level_units: 0,
            },
            dominator_change_rate: DOMINATOR_CHANGE_RATE_DEFAULT,
            nuke_change_rate: NUKE_CHANGE_RATE_DEFAULT,
        }
    }
}

fn quantize_scenario_light(value: f64, scale: i32) -> i32 {
    (value * f64::from(scale) + 0.01) as i32
}

#[cfg(any(test, feature = "test-support"))]
pub fn build_cell_light_grid_from_heights<I>(heights: I, config: &LightingConfig) -> CellLightGrid
where
    I: IntoIterator<Item = ((u16, u16), u8)>,
{
    build_cell_light_grid_from_heights_and_units(heights, scenario_profile_units(config))
}

#[cfg(any(test, feature = "test-support"))]
pub fn build_cell_light_grid_from_heights_and_units<I>(
    heights: I,
    profile: LightingProfileUnits,
) -> CellLightGrid
where
    I: IntoIterator<Item = ((u16, u16), u8)>,
{
    build_cell_light_grid_from_heights_and_units_with_detail(heights, profile.into(), 2)
}

pub fn build_cell_light_grid_from_heights_and_units_with_detail<I>(
    heights: I,
    profile: CellRelightProfile,
    detail_level: u32,
) -> CellLightGrid
where
    I: IntoIterator<Item = ((u16, u16), u8)>,
{
    let mut grid = CellLightGrid::with_detail_level(detail_level);
    for (cell, z) in heights {
        let sample = sample_cell_light(cell, z, profile, &[]);
        let light = sample.finalize(&mut grid.profiles, grid.detail_level);
        grid.insert_light(cell, light);
    }
    grid
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PointLight {

    pub center_x: i32,

    pub center_y: i32,

    pub radius_leptons: i32,

    pub intensity: i32,

    pub tint: [i32; 3],

    pub active: bool,

    pub detail: bool,
}

impl PointLight {

    pub(crate) fn update_parameters(&mut self, intensity: i32, tint: [i32; 3]) -> bool {
        if self.intensity == intensity && self.tint[0] == tint[0] && self.tint[0] == tint[2] {
            return false;
        }
        self.intensity = intensity;
        self.tint = tint;
        true
    }
}

#[derive(Debug, Clone)]
pub struct DeferredCellLightRefresh {
    cells: Vec<((u16, u16), u8)>,
    profile: CellRelightProfile,
    detail_level: u32,
    lights: Vec<PointLight>,
    samples: Vec<Option<CellLightSample>>,
    gathered: usize,
}

#[derive(Debug, Clone)]
struct CellLightSample {
    cell: (u16, u16),
    neutral: bool,
    raw_rgb: LightRgbKey,
    raw_additive_intensity: i32,
    raw_top_scalar: i32,
    raw_bottom_scalar: i32,
}

impl CellLightSample {
    fn finalize(self, profiles: &mut LightProfileCache, detail_level: u32) -> CellLight {
        if self.neutral {
            neutral_cell_light(profiles)
        } else {
            build_cell_light_from_raw(
                profiles,
                self.raw_rgb,
                self.raw_additive_intensity,
                self.raw_top_scalar,
                self.raw_bottom_scalar,
                detail_level,
            )
        }
    }
}

impl DeferredCellLightRefresh {
    #[cfg(test)]
    pub fn new<I>(heights: I, config: &LightingConfig, lights: Vec<PointLight>) -> Self
    where
        I: IntoIterator<Item = ((u16, u16), u8)>,
    {
        Self::new_with_profile(heights, normal_profile_units(config).into(), 2, lights)
    }

    pub fn new_with_profile<I>(
        heights: I,
        profile: CellRelightProfile,
        detail_level: u32,
        lights: Vec<PointLight>,
    ) -> Self
    where
        I: IntoIterator<Item = ((u16, u16), u8)>,
    {
        let cells: Vec<((u16, u16), u8)> = heights.into_iter().collect();
        Self {
            samples: vec![None; cells.len()],
            cells,
            profile,
            detail_level: detail_level.min(2),
            lights,
            gathered: 0,
        }
    }

    pub fn gather(&mut self, budget: usize) -> bool {
        let remaining = self.cells.len().saturating_sub(self.gathered);
        let count = budget.min(remaining);
        for _ in 0..count {
            let index = self.cells.len() - 1 - self.gathered;
            let (cell, height) = self.cells[index];
            self.samples[index] = Some(sample_cell_light(cell, height, self.profile, &self.lights));
            self.gathered += 1;
        }
        self.is_gathered()
    }

    pub fn gather_all(&mut self) {
        self.gather(self.cells.len());
    }

    pub fn is_gathered(&self) -> bool {
        self.gathered == self.cells.len()
    }

    #[cfg(test)]
    pub fn commit(self) -> Option<CellLightGrid> {
        if !self.is_gathered() {
            return None;
        }
        let mut grid = CellLightGrid::with_detail_level(self.detail_level);
        for sample in self.samples.into_iter().flatten() {
            let cell = sample.cell;
            let light = sample.finalize(&mut grid.profiles, self.detail_level);
            grid.insert_light(cell, light);
        }
        Some(grid)
    }

    pub fn commit_into(self, grid: &mut CellLightGrid) -> bool {
        if !self.is_gathered() {
            return false;
        }
        grid.detail_level = self.detail_level;
        for sample in self.samples.into_iter().flatten() {
            let cell = sample.cell;
            let light = sample.finalize(&mut grid.profiles, self.detail_level);
            grid.insert_light(cell, light);
        }
        true
    }
}

pub fn point_light_area_cells(
    light: &PointLight,
    width: u16,
    height: u16,
    mut height_at: impl FnMut(u16, u16) -> Option<u8>,
) -> Vec<((u16, u16), u8)> {
    if light.radius_leptons <= 0 || width == 0 || height == 0 {
        return Vec::new();
    }
    let radius_cells = light.radius_leptons / LEPTONS_PER_CELL + 1;
    let source_rx = light.center_x.div_euclid(LEPTONS_PER_CELL);
    let source_ry = light.center_y.div_euclid(LEPTONS_PER_CELL);
    let mut cells = Vec::new();
    for ry in source_ry - radius_cells..=source_ry + radius_cells {
        for rx in source_rx - radius_cells..=source_rx + radius_cells {
            if rx < 0 || ry < 0 || rx >= i32::from(width) || ry >= i32::from(height) {
                continue;
            }
            let rx = rx as u16;
            let ry = ry as u16;
            let Some(cell_height) = height_at(rx, ry) else {
                continue;
            };
            let center_x = i32::from(rx) * LEPTONS_PER_CELL + HALF_CELL_LEPTONS;
            let center_y = i32::from(ry) * LEPTONS_PER_CELL + HALF_CELL_LEPTONS;
            let dx = i64::from(center_x - light.center_x);
            let dy = i64::from(center_y - light.center_y);
            if integer_sqrt(dx * dx + dy * dy) <= i64::from(light.radius_leptons) {
                cells.push(((rx, ry), cell_height));
            }
        }
    }
    cells
}

pub fn point_light_from_object(
    center: [i32; 2],
    visibility_leptons: i32,
    intensity: i32,
    tint: [i32; 3],
) -> Option<PointLight> {
    if intensity == 0 {
        return None;
    }
    let radius_leptons = visibility_leptons.max(0);
    if radius_leptons == 0 {
        return None;
    }
    Some(PointLight {
        center_x: center[0],
        center_y: center[1],
        radius_leptons,
        intensity,
        tint,
        active: true,
        detail: true,
    })
}

pub fn radiation_point_light(
    rx: u16,
    ry: u16,
    radius_leptons: i32,
    intensity: i32,
    tint: [i32; 3],
) -> PointLight {
    PointLight {
        center_x: i32::from(rx) * LEPTONS_PER_CELL + HALF_CELL_LEPTONS,
        center_y: i32::from(ry) * LEPTONS_PER_CELL + HALF_CELL_LEPTONS,
        radius_leptons: radius_leptons.max(0),
        intensity,
        tint,
        active: true,
        detail: true,
    }
}

pub fn accumulate_point_lights(grid: &mut CellLightGrid, lights: &[PointLight]) {
    if lights.is_empty() {
        return;
    }
    let cells: Vec<((u16, u16), CellLight)> = grid
        .cells()
        .map(|(cell, light)| (cell, light.clone()))
        .collect();
    for (cell, base_light) in cells {
        let mut raw_rgb = base_light.raw_rgb;
        let mut raw_additive = base_light.raw_additive_intensity;
        let mut raw_top = base_light.raw_top_scalar;
        let mut raw_bottom = base_light.raw_bottom_scalar;
        accumulate_light_sample(
            cell,
            lights,
            &mut raw_rgb,
            &mut raw_additive,
            &mut raw_top,
            &mut raw_bottom,
        );
        let updated = build_cell_light_from_raw(
            &mut grid.profiles,
            raw_rgb,
            raw_additive,
            raw_top,
            raw_bottom,
            grid.detail_level,
        );
        grid.insert_light(cell, updated);
    }
}

fn initial_height_scalars(profile: CellRelightProfile, level: u8) -> (i32, i32) {
    let units = scenario_units_from_profile(profile.units);
    let height = i32::from(level as i8);
    (
        units
            .ambient
            .wrapping_add(profile.top_level_units.wrapping_mul(height))
            .wrapping_sub(units.ground),
        units
            .ambient
            .wrapping_add(
                units
                    .level
                    .wrapping_mul(height.wrapping_add(BOTTOM_LEVEL_OFFSET)),
            )
            .wrapping_sub(units.ground),
    )
}

fn sample_cell_light(
    cell: (u16, u16),
    height: u8,
    profile: CellRelightProfile,
    lights: &[PointLight],
) -> CellLightSample {
    if cell == (0, 0) {
        return CellLightSample {
            cell,
            neutral: true,
            raw_rgb: [LIGHT_UNIT, LIGHT_UNIT, LIGHT_UNIT],
            raw_additive_intensity: 0,
            raw_top_scalar: LIGHT_UNIT,
            raw_bottom_scalar: LIGHT_UNIT,
        };
    }
    let units = scenario_units_from_profile(profile.units);
    let mut raw_rgb = [units.red, units.green, units.blue];
    let mut raw_additive_intensity = 0;
    let (mut raw_top_scalar, mut raw_bottom_scalar) = initial_height_scalars(profile, height);
    accumulate_light_sample(
        cell,
        lights,
        &mut raw_rgb,
        &mut raw_additive_intensity,
        &mut raw_top_scalar,
        &mut raw_bottom_scalar,
    );
    CellLightSample {
        cell,
        neutral: false,
        raw_rgb,
        raw_additive_intensity,
        raw_top_scalar,
        raw_bottom_scalar,
    }
}

fn accumulate_light_sample(
    cell: (u16, u16),
    lights: &[PointLight],
    raw_rgb: &mut LightRgbKey,
    raw_additive: &mut i32,
    raw_top: &mut i32,
    raw_bottom: &mut i32,
) {
    let cell_center_x = i32::from(cell.0) * LEPTONS_PER_CELL + HALF_CELL_LEPTONS;
    let cell_center_y = i32::from(cell.1) * LEPTONS_PER_CELL + HALF_CELL_LEPTONS;
    for light in lights {
        if !light.active || !light.detail || light.radius_leptons <= 0 {
            continue;
        }
        let dx = i64::from(cell_center_x - light.center_x);
        let dy = i64::from(cell_center_y - light.center_y);
        let distance_sq = dx * dx + dy * dy;
        let radius = i64::from(light.radius_leptons);
        if distance_sq > radius * radius {
            continue;
        }
        let distance = integer_sqrt(distance_sq);
        let factor = ((radius - distance) * i64::from(LIGHT_UNIT)) / radius;
        let intensity = signed_div_1000(i64::from(light.intensity) * factor);
        *raw_additive += intensity;
        *raw_top += intensity;
        *raw_bottom += intensity;
        for (channel, raw) in raw_rgb.iter_mut().enumerate() {
            *raw += signed_div_1000(i64::from(light.tint[channel]) * factor);
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
fn light_float_to_units(value: f32) -> i32 {
    (value * LIGHT_UNIT as f32).round() as i32
}

fn integer_sqrt(value: i64) -> i64 {
    (value as f64).sqrt() as i64
}

#[derive(Debug, Clone, Copy)]
struct ScenarioLightUnits {
    ambient: i32,
    red: i32,
    green: i32,
    blue: i32,
    ground: i32,
    level: i32,
}

#[derive(Debug, Clone, Copy)]
struct NormalizedLight {
    scale16: i32,
    common_scalar: i32,
    rgb_key: LightRgbKey,
}

fn scenario_profile_units(config: &LightingConfig) -> LightingProfileUnits {
    LightingProfileUnits {
        ambient_percent: (f64::from(config.ambient) * 100.0 + 0.01) as i32,
        red_percent: (f64::from(config.red) * 100.0 + 0.01) as i32,
        green_percent: (f64::from(config.green) * 100.0 + 0.01) as i32,
        blue_percent: (f64::from(config.blue) * 100.0 + 0.01) as i32,
        ground_units: quantize_scenario_light(f64::from(config.ground), GROUND_LEVEL_UNIT_SCALE),
        level_units: quantize_scenario_light(f64::from(config.level), GROUND_LEVEL_UNIT_SCALE),
    }
}

pub fn normal_profile_units(config: &LightingConfig) -> LightingProfileUnits {
    scenario_profile_units(config)
}

fn scenario_units_from_profile(profile: LightingProfileUnits) -> ScenarioLightUnits {
    ScenarioLightUnits {
        ambient: profile.ambient_percent.wrapping_mul(10),
        red: profile.red_percent.wrapping_mul(10),
        green: profile.green_percent.wrapping_mul(10),
        blue: profile.blue_percent.wrapping_mul(10),
        ground: profile.ground_units,
        level: profile.level_units,
    }
}

fn build_cell_light_from_raw(
    profiles: &mut LightProfileCache,
    raw_rgb: LightRgbKey,
    raw_additive_intensity: i32,
    raw_top_scalar: i32,
    raw_bottom_scalar: i32,
    detail_level: u32,
) -> CellLight {
    let top_high = raw_top_scalar.min(LIGHT_CLAMP_MAX);

    let normalized = normalize_light_at_detail(raw_rgb, top_high, detail_level);
    let common_high = normalized.common_scalar;
    let scaled_bottom = ((i64::from(raw_bottom_scalar) * i64::from(normalized.scale16)) >> 16)
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    let bottom_high = scaled_bottom.min(LIGHT_CLAMP_MAX);
    let top_scalar = clamp_light_scalar(top_high);
    let common_scalar = clamp_light_scalar(common_high);
    let bottom_scalar = clamp_light_scalar(bottom_high);
    let profile_id = profiles.profile_id_for_key(normalized.rgb_key);
    CellLight::new(
        profile_id,
        normalized.rgb_key,
        raw_rgb,
        normalized.scale16,
        raw_additive_intensity,
        raw_additive_intensity,
        raw_top_scalar,
        raw_bottom_scalar,
        top_scalar,
        common_scalar,
        bottom_scalar,
    )
}

fn neutral_cell_light(profiles: &mut LightProfileCache) -> CellLight {
    let rgb_key = [LIGHT_UNIT, LIGHT_UNIT, LIGHT_UNIT];
    let profile_id = profiles.profile_id_for_key(rgb_key);
    CellLight::new(
        profile_id,
        rgb_key,
        rgb_key,
        LIGHT_SCALE16_IDENTITY,
        0,
        0,
        LIGHT_UNIT,
        LIGHT_UNIT,
        LIGHT_UNIT,
        LIGHT_UNIT,
        LIGHT_UNIT,
    )
}

#[cfg(any(test, feature = "test-support"))]
fn normalize_light(raw_rgb: LightRgbKey, common_scalar: i32) -> NormalizedLight {
    normalize_light_at_detail(raw_rgb, common_scalar, 2)
}

fn normalize_light_at_detail(
    raw_rgb: LightRgbKey,
    common_scalar: i32,
    detail_level: u32,
) -> NormalizedLight {
    let mut rgb = [
        raw_rgb[0].clamp(0, LIGHT_CLAMP_MAX),
        raw_rgb[1].clamp(0, LIGHT_CLAMP_MAX),
        raw_rgb[2].clamp(0, LIGHT_CLAMP_MAX),
    ];
    let mut common = common_scalar;
    let mut scale16 = LIGHT_SCALE16_IDENTITY;

    if rgb != [LIGHT_UNIT, LIGHT_UNIT, LIGHT_UNIT] {
        let max_channel = rgb[0].max(rgb[1]).max(rgb[2]);
        scale16 = ((i64::from(max_channel) * i64::from(LIGHT_SCALE16_IDENTITY))
            / i64::from(LIGHT_UNIT)) as i32;
        if scale16 < 66 {
            scale16 = LIGHT_SCALE16_IDENTITY;
            rgb = [LIGHT_UNIT, LIGHT_UNIT, LIGHT_UNIT];
            common = 0;
        } else {
            if rgb[0] >= rgb[1] && rgb[0] >= rgb[2] {
                let max = rgb[0].max(1);
                rgb[1] = normalize_channel(rgb[1], max);
                rgb[2] = normalize_channel(rgb[2], max);
                rgb[0] = LIGHT_UNIT;
            } else if rgb[1] >= rgb[2] {
                let scale = scale16.max(1);
                rgb[0] = normalize_channel_by_scale(rgb[0], scale);
                rgb[2] = normalize_channel_by_scale(rgb[2], scale);
                rgb[1] = LIGHT_UNIT;
            } else {
                let scale = scale16.max(1);
                rgb[0] = normalize_channel_by_scale(rgb[0], scale);
                rgb[1] = normalize_channel_by_scale(rgb[1], scale);
                rgb[2] = LIGHT_UNIT;
            }
            common = ((i64::from(scale16) * i64::from(common)) >> 16)
                .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        }
    }
    if common > LIGHT_CLAMP_MAX {
        common = LIGHT_CLAMP_MAX;
    }

    NormalizedLight {
        scale16,
        common_scalar: common,
        rgb_key: quantize_rgb_key(rgb, detail_level),
    }
}

fn normalize_channel(channel: i32, max_channel: i32) -> i32 {
    ((i64::from(channel) * i64::from(LIGHT_UNIT)) / i64::from(max_channel)) as i32
}

fn normalize_channel_by_scale(channel: i32, scale16: i32) -> i32 {
    ((i64::from(channel) * i64::from(LIGHT_SCALE16_IDENTITY)) / i64::from(scale16)) as i32
}

fn quantize_rgb_key(rgb: LightRgbKey, detail_level: u32) -> LightRgbKey {
    if rgb == [LIGHT_UNIT, LIGHT_UNIT, LIGHT_UNIT] {
        return rgb;
    }
    let mask = match detail_level {
        0 => DETAIL_LOW_RGB_MASK,
        1 => DETAIL_MEDIUM_RGB_MASK,
        _ => DETAIL_HIGH_RGB_MASK,
    };
    [
        (rgb[0].clamp(0, LIGHT_UNIT)) & mask,
        (rgb[1].clamp(0, LIGHT_UNIT)) & mask,
        (rgb[2].clamp(0, LIGHT_UNIT)) & mask,
    ]
}

fn clamp_light_scalar(value: i32) -> i32 {
    value.clamp(LIGHT_CLAMP_MIN, LIGHT_CLAMP_MAX)
}

fn signed_div_1000(value: i64) -> i32 {
    (value / i64::from(LIGHT_UNIT)) as i32
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::rules::art_data::ArtRegistry;

    #[test]
    fn test_parse_lighting_uses_yr_defaults() {
        let ini = IniFile::from_str("[Lighting]\nFixtureOnly=1\n");
        let config = parse_lighting(&ini);
        assert!((config.ambient - 1.0).abs() < 0.001);
        assert!((config.red - 1.0).abs() < 0.001);
        assert!((config.green - 1.0).abs() < 0.001);
        assert!((config.blue - 1.0).abs() < 0.001);
        assert!((config.ground - 0.05).abs() < 0.001);
        assert!((config.level - 0.008).abs() < 0.001);
        assert!((config.ion_ambient - 0.87).abs() < 0.001);
        assert!((config.ion_red - 0.30).abs() < 0.001);
        assert!((config.ion_green - 0.40).abs() < 0.001);
        assert!((config.ion_blue - 0.75).abs() < 0.001);
        assert_eq!(
            parse_lighting_profiles(&ini),
            ParsedLightingProfiles::default()
        );
    }

    #[test]
    fn gsi_04_20_lighting_profiles_use_native_integer_scales_and_truncation() {
        let ini = IniFile::from_str(
            "[Lighting]\n\
             Ambient=.8798\nRed=.3198\nGreen=.4198\nBlue=.7598\n\
             Ground=.0039\nLevel=.0319\n\
             IonAmbient=.8698\nIonRed=.2998\nIonGreen=.3998\nIonBlue=.7498\n\
             IonGround=.0079\nIonLevel=.0119\n",
        );
        let parsed = parse_lighting_profiles(&ini);
        assert_eq!(
            parsed.normal,
            LightingProfileUnits {
                ambient_percent: 87,
                red_percent: 31,
                green_percent: 41,
                blue_percent: 75,
                ground_units: 3,
                level_units: 31,
            }
        );
        assert_eq!(
            parsed.ion,
            LightingProfileUnits {
                ambient_percent: 86,
                red_percent: 29,
                green_percent: 39,
                blue_percent: 74,
                ground_units: 7,
                level_units: 11,
            }
        );

        let grid = build_cell_light_grid_from_heights_and_units([((3, 4), 2)], parsed.ion);
        let light = grid.cell_light_at((3, 4)).expect("light");

        assert_eq!(light.top_scalar, 875);
        assert_eq!(light.common_scalar, 647);
        assert_eq!(light.raw_rgb, [290, 390, 740]);
    }

    #[test]
    fn sentinel_cell_zero_zero_uses_neutral_light() {
        let grid = build_cell_light_grid_from_heights([((0, 0), 0)], &LightingConfig::default());
        let light = grid.cell_light_at((0, 0)).expect("light");

        assert_eq!(light.scale16, LIGHT_SCALE16_IDENTITY);
        assert_eq!(light.additive_intensity, 0);
        assert_eq!(light.rgb_key, [LIGHT_UNIT, LIGHT_UNIT, LIGHT_UNIT]);
        assert_eq!(light.common_scalar, LIGHT_UNIT);
        assert_eq!(light.top_scalar, LIGHT_UNIT);
        assert_eq!(light.bottom_scalar, LIGHT_UNIT);
        assert_eq!(grid.tint_or_default((0, 0)), DEFAULT_TINT);
    }

    #[test]
    fn gsi_13_10_unit_and_infantry_extra_light_precedes_colour_profile() {
        let mut grid = CellLightGrid::new();
        grid.insert_profiled_light((1, 2), [1.0, 0.88, 0.88], 1.0);

        let unit = grid.body_tint_at((1, 2), 200);
        let infantry = grid.body_tint_at((1, 2), -125);
        for (actual, expected) in unit.into_iter().zip([1.2, 1.056, 1.056]) {
            assert!((actual - expected).abs() < 0.0001);
        }
        for (actual, expected) in infantry.into_iter().zip([0.875, 0.77, 0.77]) {
            assert!((actual - expected).abs() < 0.0001);
        }
        assert!(
            (unit[1] - 1.08).abs() > 0.001,
            "extra is not an RGB post-add"
        );
    }

    #[test]
    fn gsi_13_10_extra_light_is_signed_unclamped_wrapping_scalar_math() {
        let mut grid = CellLightGrid::new();
        grid.insert_profiled_light((1, 1), DEFAULT_TINT, 1.9);
        grid.insert_profiled_light((2, 2), DEFAULT_TINT, 0.1);

        let over = grid.body_tint_at((1, 1), 200);
        let negative = grid.body_tint_at((2, 2), -200);
        for channel in over {
            assert!((channel - 2.1).abs() < 0.0001);
        }
        for channel in negative {
            assert!((channel + 0.1).abs() < 0.0001);
        }
        assert_eq!(extra_light_scalar(i32::MAX, 1), i32::MIN);
        assert_eq!(extra_light_scalar(i32::MIN, -1), i32::MAX);
    }

    #[test]
    fn gsi_13_10_missing_cell_uses_neutral_top_scalar_before_extra_light() {
        let grid = CellLightGrid::new();
        let tint = grid.body_tint_at((99, 99), 200);
        for channel in tint {
            assert!((channel - 1.2).abs() < 0.0001);
        }
        assert_eq!(grid.body_tint_at((99, 99), 0), DEFAULT_TINT);
    }

    #[test]
    fn use_normal_light_anim_ignores_a_colour_shifted_cell() {

        let config = LightingConfig {
            ambient: 1.0,
            red: 1.0,
            green: 0.88,
            blue: 0.88,
            ground: 0.0,
            level: 0.039,
            ..LightingConfig::default()
        };
        let grid = build_cell_light_grid_from_heights([((7, 9), 0)], &config);

        let art = ArtRegistry::from_ini(&IniFile::from_str(
            "[TWLT070]\nUseNormalLight=yes\n[SMOKEY2]\nRate=600\n",
        ));
        let flagged = art.anim_runtime_config("TWLT070").expect("TWLT070 art");
        let plain = art.anim_runtime_config("SMOKEY2").expect("SMOKEY2 art");
        assert!(flagged.use_normal_light);
        assert!(!plain.use_normal_light);

        let lit = grid.anim_tint_at((7, 9), Some(plain));
        assert_eq!(lit, [0.992, 0.864, 0.864]);
        assert!(lit[1] < lit[0] && lit[2] < lit[0]);

        assert_eq!(grid.anim_tint_at((7, 9), Some(flagged)), DEFAULT_TINT);
        assert_ne!(grid.anim_tint_at((7, 9), Some(flagged)), lit);

        assert_eq!(grid.anim_tint_at((7, 9), None), lit);
    }

    #[test]
    fn terrain_object_instances_choose_branch_specific_cell_light() {
        let mut grid = CellLightGrid::new();
        let profile_id = grid
            .profiles
            .profile_id_for_key([LIGHT_UNIT, LIGHT_UNIT, LIGHT_UNIT]);
        grid.insert_light(
            (4, 5),
            CellLight::new(
                profile_id,
                [LIGHT_UNIT, LIGHT_UNIT, LIGHT_UNIT],
                [LIGHT_UNIT, LIGHT_UNIT, LIGHT_UNIT],
                LIGHT_SCALE16_IDENTITY,
                0,
                0,
                1200,
                900,
                1200,
                900,
                900,
            ),
        );

        assert_eq!(
            grid.terrain_object_tint_for_type((4, 5), false),
            [0.9, 0.9, 0.9]
        );
        assert_eq!(
            grid.terrain_object_tint_for_type((4, 5), true),
            [1.2, 1.2, 1.2]
        );
    }

    fn test_grid(size: u16, base_tint: [f32; 3]) -> CellLightGrid {
        let mut grid = CellLightGrid::with_capacity(usize::from(size) * usize::from(size));
        let base_scalar = light_float_to_units(base_tint[0]);
        for y in 0..size {
            for x in 0..size {
                let light = build_cell_light_from_raw(
                    &mut grid.profiles,
                    [LIGHT_UNIT, LIGHT_UNIT, LIGHT_UNIT],
                    0,
                    base_scalar,
                    base_scalar,
                    2,
                );
                grid.insert_light((x, y), light);
            }
        }
        grid
    }

    fn test_point_light(
        rx: u16,
        ry: u16,
        radius_leptons: i32,
        intensity: i32,
        tint: [i32; 3],
    ) -> PointLight {
        PointLight {
            center_x: i32::from(rx) * LEPTONS_PER_CELL + HALF_CELL_LEPTONS,
            center_y: i32::from(ry) * LEPTONS_PER_CELL + HALF_CELL_LEPTONS,
            radius_leptons,
            intensity,
            tint,
            active: true,
            detail: true,
        }
    }

    #[test]
    fn test_point_light_linear_falloff() {
        let mut grid = test_grid(20, [0.5, 0.5, 0.5]);

        let light = test_point_light(10, 10, 5 * LEPTONS_PER_CELL, 1000, [0; 3]);
        accumulate_point_lights(&mut grid, &[light]);

        let center = grid.tint_or_default((10, 10));
        assert!((center[0] - 1.5).abs() < 0.01, "center={:.3}", center[0]);

        let d2 = grid.tint_or_default((12, 10));
        let expected_d2 = 0.5 + (5.0 - 2.0) / 5.0;
        assert!(
            (d2[0] - expected_d2).abs() < 0.01,
            "d2={:.3} expected={:.3}",
            d2[0],
            expected_d2
        );

        let far = grid.tint_or_default((15, 10));
        assert!((far[0] - 0.5).abs() < 0.01, "far={:.3}", far[0]);
    }

    #[test]
    fn test_point_light_boundary_is_inclusive_with_zero_edge_contribution() {
        let mut grid = test_grid(8, [0.5, 0.5, 0.5]);
        let light = test_point_light(2, 2, 2 * LEPTONS_PER_CELL, 1000, [0; 3]);
        accumulate_point_lights(&mut grid, &[light]);

        let edge = grid.tint_or_default((4, 2));
        assert_eq!(edge, [0.5, 0.5, 0.5]);
        let inside = grid.tint_or_default((3, 2));
        assert!((inside[0] - 1.0).abs() < 0.001);
    }

    #[test]
    fn test_negative_point_light_darkens_cell() {
        let mut grid = test_grid(5, [0.8, 0.8, 0.8]);

        let light = test_point_light(2, 2, 2 * LEPTONS_PER_CELL, -199, [0; 3]);
        accumulate_point_lights(&mut grid, &[light]);

        let center = grid.tint_or_default((2, 2));
        assert!((center[0] - 0.6).abs() < 0.001);
        assert!((center[1] - 0.6).abs() < 0.001);
        assert!((center[2] - 0.6).abs() < 0.001);
    }

    #[test]
    fn test_point_lights_sum_before_clamp() {
        let mut grid = test_grid(5, [1.9, 1.9, 1.9]);
        let brighten = test_point_light(2, 2, 2 * LEPTONS_PER_CELL, 300, [0; 3]);
        let darken = test_point_light(2, 2, 2 * LEPTONS_PER_CELL, -300, [0; 3]);
        accumulate_point_lights(&mut grid, &[brighten, darken]);

        let center = grid.tint_or_default((2, 2));
        assert!((center[0] - 1.9).abs() < 0.001);
    }

    #[test]
    fn test_point_light_division_truncates_toward_zero() {
        let mut grid = test_grid(1, [0.0, 0.0, 0.0]);
        let mut light = test_point_light(0, 0, 3, 1000, [0; 3]);
        light.center_x -= 1;
        accumulate_point_lights(&mut grid, &[light]);

        let center = grid.tint_or_default((0, 0));
        assert!((center[0] - 0.666).abs() < 0.001);
    }

    #[test]
    fn test_point_light_colored_tint() {
        let mut grid = test_grid(10, [0.3, 0.3, 0.3]);
        let light = test_point_light(5, 5, 3 * LEPTONS_PER_CELL, 600, [1000, 0, 500]);
        accumulate_point_lights(&mut grid, &[light]);

        let light = grid.cell_light_at((5, 5)).expect("light");
        assert_eq!(light.raw_additive_intensity, 600);
        assert_eq!(light.raw_rgb, [2000, 1000, 1500]);

        assert_eq!(light.top_scalar, 900);
        assert_eq!(light.common_scalar, 1800);
        assert_eq!(light.rgb_key, [992, 480, 736]);
    }

    #[test]
    fn test_accumulation_clamps_at_cap() {
        let mut grid = test_grid(5, [1.8, 1.8, 1.8]);
        let light = test_point_light(2, 2, 3 * LEPTONS_PER_CELL, 1000, [0; 3]);
        accumulate_point_lights(&mut grid, &[light]);

        let center = grid.tint_or_default((2, 2));

        assert!((center[0] - LIGHT_CLAMP_MAX as f32 / LIGHT_UNIT as f32).abs() < 0.001);
    }

    #[test]
    fn lightconvert_normalization_preserves_scale16_and_rgb_key() {
        let mut profiles = LightProfileCache::new();
        let light =
            build_cell_light_from_raw(&mut profiles, [1050, 1050, 1010], 200, 1150, 1182, 2);

        assert_eq!(light.raw_rgb, [1050, 1050, 1010]);
        assert_eq!(light.raw_additive_intensity, 200);
        assert_eq!(light.scale16, 68812);
        assert_eq!(light.additive_intensity, 200);
        assert_eq!(light.rgb_key, [992, 992, 960]);
        assert_eq!(light.common_scalar, 1207);
        assert_eq!(light.bottom_scalar, 1241);
    }

    #[test]
    fn light_normalize_max_one_resets_to_neutral() {
        let normalized = normalize_light([1, 1, 1], 123);

        assert_eq!(normalized.scale16, LIGHT_SCALE16_IDENTITY);
        assert_eq!(normalized.common_scalar, 0);
        assert_eq!(normalized.rgb_key, [LIGHT_UNIT, LIGHT_UNIT, LIGHT_UNIT]);
    }

    #[test]
    fn light_intensity_zero_allocates_no_static_source() {
        assert!(point_light_from_object(cell_center(1, 2), 4096, 0, [1000; 3]).is_none());
    }

    fn cell_center(rx: i32, ry: i32) -> [i32; 2] {
        [
            rx * LEPTONS_PER_CELL + HALF_CELL_LEPTONS,
            ry * LEPTONS_PER_CELL + HALF_CELL_LEPTONS,
        ]
    }

    #[test]
    fn deferred_refresh_commits_only_after_reverse_gather() {
        let config = LightingConfig::default();
        let heights = [((4, 4), 0), ((5, 4), 2), ((6, 4), 4)];
        let light =
            point_light_from_object(cell_center(5, 4), 512, 200, [100, 0, 0]).expect("light");
        let immediate = {
            let mut grid = build_cell_light_grid_from_heights(heights, &config);
            accumulate_point_lights(&mut grid, std::slice::from_ref(&light));
            grid
        };

        let mut pending = DeferredCellLightRefresh::new(heights, &config, vec![light]);
        assert!(!pending.gather(1));
        assert!(
            pending.commit().is_none(),
            "partial gathers never become visible"
        );

        let mut pending = DeferredCellLightRefresh::new(heights, &config, vec![]);
        pending.gather_all();
        let no_lamp = pending.commit().expect("complete gather commits");
        assert_ne!(
            immediate
                .cell_light_at((5, 4))
                .map(|light| light.raw_additive_intensity),
            no_lamp
                .cell_light_at((5, 4))
                .map(|light| light.raw_additive_intensity),
        );

        let light =
            point_light_from_object(cell_center(5, 4), 512, 200, [100, 0, 0]).expect("light");
        let mut pending = DeferredCellLightRefresh::new(heights, &config, vec![light]);
        assert!(pending.gather(heights.len()));
        let deferred = pending.commit().expect("complete gather commits");
        for cell in [(4, 4), (5, 4), (6, 4)] {
            let mut deferred_light = deferred
                .cell_light_at(cell)
                .cloned()
                .expect("deferred cell");
            let mut immediate_light = immediate
                .cell_light_at(cell)
                .cloned()
                .expect("immediate cell");

            deferred_light.profile_id = LightProfileId(0);
            immediate_light.profile_id = LightProfileId(0);
            assert_eq!(deferred_light, immediate_light);
        }
    }

    #[test]
    fn point_light_area_walk_is_outer_y_inner_x_and_radius_gated() {
        let light =
            point_light_from_object(cell_center(2, 2), 256, 200, [100, 0, 0]).expect("light");
        let cells = point_light_area_cells(&light, 5, 5, |_, _| Some(0));

        assert_eq!(
            cells,
            vec![
                ((2, 1), 0),
                ((1, 2), 0),
                ((2, 2), 0),
                ((3, 2), 0),
                ((2, 3), 0),
            ]
        );
    }

    #[test]
    fn deferred_source_area_commit_preserves_unaffected_cells() {
        let config = LightingConfig::default();
        let mut grid = build_cell_light_grid_from_heights([((1, 1), 0), ((9, 9), 4)], &config);
        let unaffected = grid.cell_light_at((9, 9)).cloned();
        let light =
            point_light_from_object(cell_center(1, 1), 256, 200, [100, 0, 0]).expect("light");
        let mut pending = DeferredCellLightRefresh::new([((1, 1), 0)], &config, vec![light]);

        pending.gather_all();
        assert!(pending.commit_into(&mut grid));
        assert_eq!(grid.cell_light_at((9, 9)), unaffected.as_ref());
        assert_ne!(grid.cell_light_at((1, 1)), unaffected.as_ref());
    }

}
