use crate::rules::ini_parser::IniFile;
use crate::rules::terrain_rules::{LandType, SpeedCostProfile, TerrainRules};
use crate::rules::tiberium_type::{TiberiumType, TiberiumTypeId, TiberiumTypeRegistry};
use std::hash::{Hash, Hasher};

use crate::rules::object_image::ObjectImageState;

#[cfg(any(test, feature = "test-support"))]
const STOCK_FLAT_RIPARIUS_VARIANT_COUNT: usize = 12;

const OVERLAY_TYPE_Y_DRAW_BIAS_PX: f32 = -12.0;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TiberiumImageError {
    #[error("Tiberium slot {0:?} does not exist")]
    MissingType(TiberiumTypeId),
    #[error("Tiberium slot {0:?} has no bound Image overlay")]
    UnboundImage(TiberiumTypeId),
    #[error("Tiberium image refers to absent Overlay slot {0}")]
    MissingOverlay(i32),
    #[error("Tiberium slot {tiberium:?} has invalid {field} divisor {value}")]
    InvalidDivisor {
        tiberium: TiberiumTypeId,
        field: &'static str,
        value: i32,
    },
    #[error("Tiberium slot {tiberium:?} cannot draw slope {slope}")]
    InvalidSlope { tiberium: TiberiumTypeId, slope: u8 },
}

const SWAPPED_CHANNEL_BANDS: [(u8, u8); 2] = [(0x7F, 0x8A), (0x93, 0x9E)];

pub const fn overlay_radar_channel_order(overlay_id: u8, rgb: [u8; 3]) -> [u8; 3] {
    let mut band = 0;
    while band < SWAPPED_CHANNEL_BANDS.len() {
        let (low, high) = SWAPPED_CHANNEL_BANDS[band];
        if overlay_id >= low && overlay_id <= high {
            return [rgb[0], rgb[2], rgb[1]];
        }
        band += 1;
    }
    rgb
}

pub fn is_bridge_overlay_index(id: u8) -> bool {
    matches!(
        id,
        24 | 25
        | 237 | 238
        | 74..=101
        | 122..=125
        | 205..=232
        | 233..=236
    )
}

pub fn is_high_bridge_index(id: u8) -> bool {
    matches!(id, 24 | 25 | 237 | 238)
}

#[derive(Debug, Clone)]
pub struct OverlayTypeFlags {

    pub tiberium: bool,

    pub chain_reaction: bool,

    pub explodes: bool,

    pub wall: bool,

    pub crush_sound: Option<String>,

    pub draw_flat: bool,

    pub armor_is_wood: bool,

    pub legal_target: bool,

    pub is_veins: bool,

    pub is_veinhole_monster: bool,

    pub is_gate: bool,

    pub crushable: bool,

    pub crate_type: bool,

    pub crate_trigger: bool,

    pub overrides: bool,

    pub cell_anim: Option<String>,

    pub is_rubble: bool,

    pub is_a_rock: bool,

    pub land_wheel_speed_zero: bool,

    pub bridge_deck: bool,

    pub radar_color: Option<[u8; 3]>,

    pub land: LandType,

    pub no_use_tile_land_type: bool,

    pub land_speed_costs: Option<SpeedCostProfile>,

    pub land_ground_blocked: bool,

    pub strength: i32,

    pub damage_levels: i32,
}

impl Default for OverlayTypeFlags {
    fn default() -> Self {
        Self {
            tiberium: false,
            chain_reaction: false,
            explodes: false,
            wall: false,
            crush_sound: None,
            draw_flat: true,
            armor_is_wood: false,
            legal_target: true,
            is_veins: false,
            is_veinhole_monster: false,
            is_gate: false,
            crushable: false,
            crate_type: false,
            crate_trigger: false,
            overrides: false,
            cell_anim: None,
            is_rubble: false,
            is_a_rock: false,
            land_wheel_speed_zero: false,
            bridge_deck: false,
            land: LandType::Clear,
            no_use_tile_land_type: true,
            land_speed_costs: None,
            land_ground_blocked: false,
            radar_color: None,
            strength: 1,
            damage_levels: 1,
        }
    }
}

impl OverlayTypeFlags {

    pub fn y_draw_offset(&self) -> f32 {
        let bias = if self.tiberium || self.wall || self.crate_type {
            OVERLAY_TYPE_Y_DRAW_BIAS_PX
        } else {
            0.0
        };
        if self.land == LandType::Railroad {
            bias - 1.0
        } else {
            bias
        }
    }
}

pub fn native_mark_overlay_data(flags: &OverlayTypeFlags) -> u8 {
    if flags.crate_type {
        u8::MAX
    } else if flags.land == LandType::Tiberium {
        1
    } else {
        0
    }
}

#[derive(Debug, Clone)]
pub struct OverlayTypeRegistry {

    names: Vec<String>,

    flags: Vec<OverlayTypeFlags>,

    alpha_images: Vec<String>,

    images: Vec<ObjectImageState>,

    cliff_back_impassability: u8,

    cliff_back_rock: Option<crate::rules::terrain_rules::LandTypeSemantics>,
}

impl OverlayTypeRegistry {

    pub fn from_ini(ini: &IniFile, art_ini: Option<&IniFile>) -> Self {
        let empty_art = IniFile::empty();
        let processed = match crate::rules::native_processing::RulesLayerStack::new(ini.clone())
            .process_with_fixed_art_and_registry_state_recovering(
                art_ini.unwrap_or(&empty_art),
                crate::rules::native_processing::NativeRulesRegistryState::default(),
                crate::rules::native_processing::RulesProcessContext::ScenarioReset {
                    theater: crate::rules::object_image::ImageTheater::from_map(ini),
                    skip_root_color_add_and_mode: false,
                },
                &crate::rules::sound_ini::EvaRegistry::default(),
                &crate::rules::sound_ini::SoundRegistry::default(),
            ) {
            Ok(processed) => processed,
            Err(failure) => {

                log::error!(
                    "Overlay types: the rules did not process: {}",
                    failure.into_parts().0
                );
                return Self::from_ini(&IniFile::empty(), None);
            }
        };
        Self::from_processed_rules(&processed)
    }

    pub fn from_processed_rules(
        processed: &crate::rules::native_processing::ProcessedRulesLayers,
    ) -> Self {
        let states = processed.overlay_type_states().collect::<Vec<_>>();
        // Names grow to states.len(); reserve avoids geometric realloc while projecting.
        let mut names = Vec::with_capacity(states.len());
        names.extend(states.iter().map(|state| state.0.to_owned()));
        let mut registry =
            Self::from_projected_ini(processed.ini(), processed.terrain_rules(), names);
        for (flags, (_, damage_levels, explodes, cell_anim, image, crush_sound)) in
            registry.flags.iter_mut().zip(states)
        {
            flags.damage_levels = damage_levels;
            flags.explodes = explodes;
            flags.cell_anim = cell_anim.map(str::to_ascii_uppercase);
            flags.crush_sound = crush_sound.map(str::to_owned);
            registry.images.push(image.clone());
        }
        registry
    }

    fn from_projected_ini(ini: &IniFile, terrain_rules: &TerrainRules, names: Vec<String>) -> Self {
        let cliff_back_impassability =
            crate::rules::ruleset::read_cliff_back_impassability(ini.section("General"));
        if names.is_empty() {
            log::warn!("[OverlayTypes] lists no overlay types");
            return OverlayTypeRegistry {
                cliff_back_impassability,
                ..Self::empty()
            };
        }

        let clear_semantics = terrain_rules.semantics_for_land_type(LandType::Clear.as_index());
        let clear_speed_costs = clear_semantics.map(|semantics| semantics.speed_costs);
        let clear_ground_blocked =
            clear_semantics.is_some_and(|semantics| semantics.ground_blocked);
        let mut flags: Vec<OverlayTypeFlags> = Vec::with_capacity(names.len());
        let mut alpha_images: Vec<String> = Vec::with_capacity(names.len());
        for (idx, name) in names.iter().enumerate() {

            let bridge_deck = is_bridge_overlay_index(idx as u8);
            if let Some(type_section) = ini.section(name) {
                alpha_images.push(type_section.read_object_alpha_image(""));
                let tiberium = type_section.read_bool("Tiberium", false);

                let mut land = type_section
                    .read_name("Land", 0x80)
                    .and_then(parse_land_type)
                    .unwrap_or(LandType::Clear);
                if tiberium && land == LandType::Clear {
                    land = LandType::Tiberium;
                }
                let land_semantics = terrain_rules.semantics_for_land_type(land.as_index());
                let land_speed_costs = land_semantics.map(|semantics| semantics.speed_costs);
                let land_ground_blocked =
                    land_semantics.is_some_and(|semantics| semantics.ground_blocked);
                let land_wheel_speed_zero = land_speed_costs.is_some_and(|speed_costs| {
                    speed_costs.wheel.is_some_and(|speed| speed.is_zero())
                });

                let strength = type_section.read_int("Strength", 1);

                let radar_color = type_section
                    .is_present("RadarColor")
                    .then(|| type_section.read_color_rgb("RadarColor", [0; 3], None));
                flags.push(OverlayTypeFlags {
                    tiberium,
                    chain_reaction: type_section.read_bool("ChainReaction", false),

                    explodes: false,
                    wall: type_section.read_bool("Wall", false),

                    crush_sound: None,
                    draw_flat: type_section.read_bool("DrawFlat", true),
                    armor_is_wood: type_section
                        .read_name("Armor", 0x80)
                        .is_some_and(|armor| armor.eq_ignore_ascii_case("wood")),
                    legal_target: type_section.read_bool("LegalTarget", true),
                    is_veins: type_section.read_bool("IsVeins", false),
                    is_veinhole_monster: type_section.read_bool("IsVeinholeMonster", false),
                    is_gate: type_section.read_bool("Gate", false),
                    crushable: type_section.read_bool("Crushable", false),
                    crate_type: type_section.read_bool("Crate", false),
                    crate_trigger: type_section.read_bool("CrateTrigger", false),
                    overrides: type_section.read_bool("Overrides", false),

                    cell_anim: None,
                    is_rubble: type_section.read_bool("IsRubble", false),
                    is_a_rock: type_section.read_bool("IsARock", false),
                    land_wheel_speed_zero,
                    bridge_deck,
                    land,
                    no_use_tile_land_type: type_section.read_bool("NoUseTileLandType", true),
                    land_speed_costs,
                    land_ground_blocked,
                    radar_color,
                    strength,
                    damage_levels: 1,
                });
            } else {
                alpha_images.push(String::new());
                flags.push(OverlayTypeFlags {
                    bridge_deck,
                    land_speed_costs: clear_speed_costs,
                    land_ground_blocked: clear_ground_blocked,
                    land_wheel_speed_zero: clear_speed_costs.is_some_and(|speed_costs| {
                        speed_costs.wheel.is_some_and(|speed| speed.is_zero())
                    }),
                    ..OverlayTypeFlags::default()
                });
            }
        }
        let max_index: usize = names.len().saturating_sub(1);

        log::info!(
            "OverlayTypeRegistry: {} types loaded (max_id={})",
            names.len(),
            max_index,
        );
        OverlayTypeRegistry {
            names,
            flags,
            alpha_images,
            images: Vec::new(),
            cliff_back_impassability,
            cliff_back_rock: (cliff_back_impassability == 2)
                .then(|| *terrain_rules.row(LandType::Rock)),
        }
    }

    pub fn shp_candidates(&self, name: &str, theater_ext: &str, theater_name: &str) -> Vec<String> {
        self.names
            .iter()
            .position(|id| id.eq_ignore_ascii_case(name))
            .and_then(|index| self.images.get(index))
            .into_iter()
            .flat_map(|image| image.shp_loads())
            .flat_map(|load| load.shp_names(theater_ext, theater_name))
            .collect()
    }

    pub(crate) fn hash_configuration<H: Hasher>(&self, state: &mut H) {
        b"overlay-image-history-v1".hash(state);
        self.names.hash(state);
        self.images.hash(state);
        for flags in &self.flags {
            flags.damage_levels.hash(state);
            flags.crush_sound.hash(state);
        }
        if self.flags.iter().any(|flags| flags.explodes) {
            b"overlay-explodes-v1".hash(state);
            for flags in &self.flags {
                flags.explodes.hash(state);
            }
        }
        if self.flags.iter().any(|flags| flags.cell_anim.is_some()) {
            b"overlay-cellanim-reference-v1".hash(state);
            for flags in &self.flags {
                flags.cell_anim.hash(state);
            }
        }
    }

    pub fn empty() -> Self {
        OverlayTypeRegistry {
            names: Vec::new(),
            flags: Vec::new(),
            alpha_images: Vec::new(),
            images: Vec::new(),
            cliff_back_impassability: 0,
            cliff_back_rock: None,
        }
    }

    pub(crate) fn cliff_back_impassability(&self) -> u8 {
        self.cliff_back_impassability
    }

    pub(crate) fn cliff_back_rock(
        &self,
    ) -> Option<&crate::rules::terrain_rules::LandTypeSemantics> {
        self.cliff_back_rock.as_ref()
    }

    pub(crate) fn alpha_images(&self) -> impl Iterator<Item = &str> {
        self.alpha_images.iter().map(String::as_str)
    }

    pub fn name(&self, overlay_id: u8) -> Option<&str> {
        self.names
            .get(overlay_id as usize)
            .filter(|s| !s.is_empty())
            .map(|s| s.as_str())
    }

    pub fn flags(&self, overlay_id: u8) -> Option<&OverlayTypeFlags> {
        self.flags.get(overlay_id as usize)
    }

    pub fn flags_by_name(&self, name: &str) -> Option<&OverlayTypeFlags> {
        self.names
            .iter()
            .position(|n| n == name)
            .and_then(|i| self.flags.get(i))
    }

    pub fn declared_picture<'a>(
        &self,
        name: &str,
        art: &'a crate::rules::art_data::ArtRegistry,
    ) -> Option<(&'a str, &'a crate::rules::art_data::PictureDecl)> {
        let index = self
            .names
            .iter()
            .position(|id| id.eq_ignore_ascii_case(name))?;
        let image = self.images.get(index).map_or("", |image| image.image());
        art.resolve_declared_picture(&self.names[index], image)
    }

    pub fn id_for_name(&self, name: &str) -> Option<u8> {
        self.names
            .iter()
            .position(|n| n.eq_ignore_ascii_case(name))
            .and_then(|i| u8::try_from(i).ok())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn stock_flat_riparius_variant_ids(&self) -> Option<[u8; 12]> {
        let mut ids: Vec<u8> = Vec::with_capacity(STOCK_FLAT_RIPARIUS_VARIANT_COUNT);
        let mut found = [false; STOCK_FLAT_RIPARIUS_VARIANT_COUNT];

        for (idx, name) in self.names.iter().enumerate() {
            let Some(variant) = stock_flat_riparius_variant_index(name) else {
                continue;
            };
            if found[variant] || !self.flags.get(idx).is_some_and(|flags| flags.tiberium) {
                return None;
            }
            found[variant] = true;
            ids.push(u8::try_from(idx).ok()?);
        }

        if !found.iter().all(|present| *present) {
            return None;
        }

        ids.try_into().ok()
    }

    fn tiberium_image_base(&self, ty: &TiberiumType) -> Result<i32, TiberiumImageError> {
        let base = ty
            .image()
            .base_overlay()
            .ok_or(TiberiumImageError::UnboundImage(ty.id))? as i32;
        self.tiberium_image_slot(base)?;
        Ok(base)
    }

    fn tiberium_image_slot(&self, ordinal: i32) -> Result<u8, TiberiumImageError> {
        let id = u8::try_from(ordinal).map_err(|_| TiberiumImageError::MissingOverlay(ordinal))?;
        self.name(id)
            .ok_or(TiberiumImageError::MissingOverlay(ordinal))?;
        Ok(id)
    }

    pub fn tiberium_placement_overlay_id(
        &self,
        ty: &TiberiumType,
        variant: u32,
    ) -> Result<u8, TiberiumImageError> {
        let base = self.tiberium_image_base(ty)?;
        self.tiberium_image_slot(base.wrapping_add(variant as i32))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn flat_tiberium_variant_ids(
        &self,
        ty: &TiberiumType,
    ) -> Result<[u8; 12], TiberiumImageError> {
        let mut slots = [0; 12];
        for (variant, slot) in slots.iter_mut().enumerate() {
            *slot = self.tiberium_placement_overlay_id(ty, variant as u32)?;
        }
        Ok(slots)
    }

    pub fn tiberium_type_for_overlay(
        &self,
        tiberium_types: &TiberiumTypeRegistry,
        overlay_id: u8,
    ) -> Result<Option<TiberiumTypeId>, TiberiumImageError> {
        let flags = self
            .flags(overlay_id)
            .ok_or(TiberiumImageError::MissingOverlay(i32::from(overlay_id)))?;
        if !flags.tiberium {
            return Ok(None);
        }
        let ordinal = i32::from(overlay_id);
        for ty in tiberium_types.types() {
            if ty.is_inert() {
                continue;
            }
            let base = self.tiberium_image_base(ty)?;
            let primary_end = base.wrapping_add(ty.image().primary_count());
            let extra_end = primary_end.wrapping_add(ty.image().slope_count());
            if (base..primary_end).contains(&ordinal) || (primary_end..extra_end).contains(&ordinal)
            {
                return Ok(Some(ty.id));
            }
        }
        Ok(tiberium_types.live(TiberiumTypeId(0)).map(|ty| ty.id))
    }

    pub fn tiberium_display_variant_ids(&self, ty: &TiberiumType) -> std::ops::Range<usize> {
        let Some(base) = ty.image().base_overlay().map(|base| base as usize) else {
            return 0..0;
        };
        let limit = self.names.len().min(256);
        let count = ty
            .image()
            .primary_count()
            .saturating_add(ty.image().slope_count())
            .max(0) as usize;
        base.min(limit)..base.saturating_add(count).min(limit)
    }

    pub fn tiberium_display_overlay_id(
        &self,
        tiberium_types: &TiberiumTypeRegistry,
        overlay_id: u8,
        rx: u16,
        ry: u16,
        slope: u8,
    ) -> Result<Option<u8>, TiberiumImageError> {
        let Some(type_id) = self.tiberium_type_for_overlay(tiberium_types, overlay_id)? else {
            return Ok(None);
        };
        let ty = tiberium_types
            .get(type_id)
            .ok_or(TiberiumImageError::MissingType(type_id))?;
        let product = i32::from(rx as i16).wrapping_mul(i32::from(ry as i16));
        let offset = if slope == 0 {
            let divisor = ty.image().primary_count();
            if divisor <= 0 {
                return Err(TiberiumImageError::InvalidDivisor {
                    tiberium: ty.id,
                    field: "primary image",
                    value: divisor,
                });
            }
            product % divisor
        } else {

            if slope > 4 {
                return Err(TiberiumImageError::InvalidSlope {
                    tiberium: ty.id,
                    slope,
                });
            }
            let divisor = ty.image().slope_count() / 4;
            if divisor <= 0 {
                return Err(TiberiumImageError::InvalidDivisor {
                    tiberium: ty.id,
                    field: "slope image",
                    value: divisor,
                });
            }
            ty.image()
                .primary_count()
                .wrapping_add((i32::from(slope) - 1).wrapping_mul(divisor))
                .wrapping_add(product % divisor)
        };
        let base = self.tiberium_image_base(ty)?;
        self.tiberium_image_slot(base.wrapping_add(offset))
            .map(Some)
    }

    pub fn len(&self) -> usize {
        self.names.len()
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
}

#[cfg(any(test, feature = "test-support"))]
fn stock_flat_riparius_variant_index(name: &str) -> Option<usize> {
    let prefix = name.get(..3)?;
    if !prefix.eq_ignore_ascii_case("TIB") {
        return None;
    }
    let suffix = name.get(3..)?;
    if suffix.len() != 2 {
        return None;
    }
    let variant = suffix.parse::<usize>().ok()?;
    (1..=STOCK_FLAT_RIPARIUS_VARIANT_COUNT)
        .contains(&variant)
        .then_some(variant - 1)
}

fn parse_land_type(value: &str) -> Option<LandType> {
    LandType::ALL
        .into_iter()
        .find(|land_type| value.eq_ignore_ascii_case(land_type.section_name()))
}

pub(crate) fn uses_early_recalc_land_branch(flags: &OverlayTypeFlags) -> bool {
    flags.land == LandType::Wall || flags.land == LandType::Railroad || flags.no_use_tile_land_type
}

pub(crate) fn clears_tiberium_on_slope(flags: &OverlayTypeFlags, slope_type: u8) -> bool {
    flags.tiberium && slope_type != 0 && (uses_early_recalc_land_branch(flags) || slope_type >= 5)
}

pub(crate) fn retained_overlay_land(flags: &OverlayTypeFlags, slope_type: u8) -> Option<LandType> {
    let uses_early_branch = uses_early_recalc_land_branch(flags);
    if clears_tiberium_on_slope(flags, slope_type) && !uses_early_branch {
        return None;
    }
    (uses_early_branch || flags.tiberium).then_some(flags.land)
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;

    #[test]
    fn a_repeated_overlay_name_projects_the_processed_registry() {

        let registry = OverlayTypeRegistry::from_ini(
            &IniFile::from_str(
                "[OverlayTypes]\n0=GASAND\n1=OverlayTypes\n2=OverlayTypes\n3=GASAND\n4=GAWALL\n",
            ),
            None,
        );
        assert_eq!(registry.len(), 3);
        assert_eq!(registry.id_for_name("GAWALL"), Some(2));
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn retail_map_overlay_list_naming_itself_adds_one_type() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(
            &IniFile::from_str("[OverlayTypes]\n4=OverlayTypes\n6=OverlayTypes\n"),
        ) else {
            return;
        };
        let registry = retail.rules.overlay_registry();
        let added = registry.id_for_name("OverlayTypes").unwrap();
        assert_eq!(usize::from(added) + 1, registry.len());
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn retail_wall_image_override_retains_damage_stages_through_a_hit() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(
            &IniFile::from_str("[Map]\nTheater=SNOW\n[GAWALL]\nImage=TIB01\n"),
        ) else {
            return;
        };
        let registry = retail.rules.overlay_registry();
        let wall = registry.id_for_name("GAWALL").unwrap();

        assert_eq!(registry.flags(wall).unwrap().damage_levels, 3);
        let mut grid = crate::sim::overlay_grid::OverlayGrid::from_overlay_entries(
            &[crate::map::overlay::OverlayEntry {
                rx: 2,
                ry: 2,
                overlay_id: wall,
                frame: 0,
            }],
            5,
            5,
        );
        let mut rng = crate::sim::rng::SimRng::new(123);
        let before = rng.native_state_hex();
        let result =
            crate::sim::overlay_grid::damage_wall_overlay(&mut grid, registry, 2, 2, 300, &mut rng);

        assert!(result.destroyed_cells.is_empty());
        assert_eq!(grid.cell(2, 2).overlay_id, Some(wall));
        assert_eq!(grid.cell(2, 2).overlay_data, 0x10);
        assert_eq!(rng.native_state_hex(), before);
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn retail_wide_wall_strength_keeps_the_damage_rng_gate() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(
            &IniFile::from_str("[GAWALL]\nStrength=65536\n"),
        ) else {
            return;
        };
        let registry = retail.rules.overlay_registry();
        let wall = registry.id_for_name("GAWALL").unwrap();

        assert_eq!(i64::from(registry.flags(wall).unwrap().strength), 65536);
        let mut grid = crate::sim::overlay_grid::OverlayGrid::new(5, 5);
        grid.place_overlay(2, 2, wall, 0);
        let mut rng = crate::sim::rng::SimRng::new(1);
        let before = rng.native_state_hex();
        let result =
            crate::sim::overlay_grid::damage_wall_overlay(&mut grid, registry, 2, 2, 65, &mut rng);

        assert!(result.destroyed_cells.is_empty());
        assert_eq!(grid.cell(2, 2).overlay_id, Some(wall));
        assert_eq!(grid.cell(2, 2).overlay_data, 0);
        assert_ne!(rng.native_state_hex(), before);
    }

    #[test]
    fn negative_wall_strength_uses_signed_damage_admission() {
        let registry = OverlayTypeRegistry::from_ini(
            &IniFile::from_str("[OverlayTypes]\n0=WALL\n[WALL]\nWall=yes\nStrength=-2147483648\n"),
            Some(&IniFile::from_str("[WALL]\nDamageLevels=3\n")),
        );
        assert_eq!(
            i64::from(registry.flags(0).unwrap().strength),
            i64::from(i32::MIN)
        );
        let mut grid = crate::sim::overlay_grid::OverlayGrid::new(5, 5);
        grid.place_overlay(2, 2, 0, 0);
        let mut rng = crate::sim::rng::SimRng::new(1);
        let before = rng.native_state_hex();

        crate::sim::overlay_grid::damage_wall_overlay(&mut grid, &registry, 2, 2, 0, &mut rng);
        assert_eq!(grid.cell(2, 2).overlay_data, 0x10);
        assert_eq!(rng.native_state_hex(), before);
    }

    #[test]
    fn signed_damage_stages_keep_native_width_and_removal_order() {
        let rules =
            IniFile::from_str("[OverlayTypes]\n0=MIN\n1=WIDE\n[MIN]\nWall=yes\n[WIDE]\nWall=yes\n");
        let art =
            IniFile::from_str("[MIN]\nDamageLevels=-2147483648\n[WIDE]\nDamageLevels=65537\n");
        let registry = OverlayTypeRegistry::from_ini(&rules, Some(&art));
        assert_eq!(registry.flags(0).unwrap().damage_levels, i32::MIN);
        assert_eq!(registry.flags(1).unwrap().damage_levels, 65537);
        let mut grid = crate::sim::overlay_grid::OverlayGrid::new(5, 5);
        grid.place_overlay(1, 2, 0, 0);
        grid.place_overlay(3, 2, 1, 0);
        let mut rng = crate::sim::rng::SimRng::new(123);
        let before = rng.native_state_hex();

        crate::sim::overlay_grid::damage_wall_overlay(&mut grid, &registry, 1, 2, 1, &mut rng);
        crate::sim::overlay_grid::damage_wall_overlay(&mut grid, &registry, 3, 2, 1, &mut rng);
        assert_eq!(grid.cell(1, 2).overlay_id, None);
        assert_eq!(
            (grid.cell(3, 2).overlay_id, grid.cell(3, 2).overlay_data),
            (Some(1), 0x10)
        );
        assert_eq!(rng.native_state_hex(), before);
    }

    #[test]
    fn mark_data_tests_land_five_not_road() {

        let reg = OverlayTypeRegistry::from_ini(
            &IniFile::from_str(
                "[OverlayTypes]\n0=ROADBOX\n1=TIBBOX\n2=TIBCRATE\n\
                 [ROADBOX]\nLand=Road\n[TIBBOX]\nLand=Tiberium\n\
                 [TIBCRATE]\nLand=Tiberium\nCrate=yes\n",
            ),
            None,
        );
        let data = |id| native_mark_overlay_data(reg.flags(id).unwrap());
        assert_eq!(data(0), 0, "Land=Road keeps the ordinary zero");
        assert_eq!(data(1), 1, "Land=Tiberium stores one");
        assert_eq!(data(2), u8::MAX, "Crate=yes overwrites last");
    }

    #[test]
    fn test_sparse_overlay_types() {
        let text: &str = "\
[OverlayTypes]
0=GASAND
1=GEM01
5=BRIDGE
10=BIGFENCE
";
        let ini: IniFile = IniFile::from_str(text);
        let reg: OverlayTypeRegistry = OverlayTypeRegistry::from_ini(&ini, None);

        assert_eq!(reg.len(), 4);
        assert_eq!(reg.name(0), Some("GASAND"));
        assert_eq!(reg.name(1), Some("GEM01"));
        assert_eq!(reg.name(2), Some("BRIDGE"));
        assert_eq!(reg.name(3), Some("BIGFENCE"));
        assert_eq!(reg.name(4), None);
    }

    #[test]
    fn test_parse_reduced_zone_overlay_flags() {
        let text: &str = "\
[OverlayTypes]
0=SANDBAG
1=ROCKOVL
2=RUBBLE
[Clear]
Wheel=100%
[Rock]
Wheel=0%
[SANDBAG]
Crushable=yes
Wall=yes
Land=Clear
[ROCKOVL]
Land=Rock
IsARock=yes
[RUBBLE]
IsRubble=yes
";
        let ini: IniFile = IniFile::from_str(text);
        let reg: OverlayTypeRegistry = OverlayTypeRegistry::from_ini(&ini, None);

        let sandbag = reg.flags(0).expect("sandbag flags");
        assert!(sandbag.crushable);
        assert!(sandbag.wall);
        assert!(!sandbag.land_wheel_speed_zero);

        let rock = reg.flags(1).expect("rock flags");
        assert!(rock.is_a_rock);
        assert!(rock.land_wheel_speed_zero);

        let rubble = reg.flags(2).expect("rubble flags");
        assert!(rubble.is_rubble);
    }

    #[test]
    fn gsi_04_04_overlay_land_defaults_and_exact_names() {
        let mut text = String::from("[OverlayTypes]\n0=MISSING_SECTION\n");
        for (index, _land) in LandType::ALL.into_iter().enumerate() {
            text.push_str(&format!("{}=LAND_{index}\n", index + 1));
        }
        text.push_str("13=LOWERCASE\n");
        for (index, land) in LandType::ALL.into_iter().enumerate() {
            text.push_str(&format!(
                "[LAND_{index}]\nLand={}\nNoUseTileLandType=no\n",
                land.section_name()
            ));
        }
        text.push_str("[LOWERCASE]\nLand=road\n");

        let ini = IniFile::from_str(&text);
        let reg = OverlayTypeRegistry::from_ini(&ini, None);

        let missing = reg.flags(0).expect("missing-section defaults");
        assert_eq!(missing.land, LandType::Clear);
        assert!(missing.no_use_tile_land_type);
        for (index, expected) in LandType::ALL.into_iter().enumerate() {
            let flags = reg.flags((index + 1) as u8).expect("canonical land flags");
            assert_eq!(flags.land, expected, "{}", expected.section_name());
            assert!(!flags.no_use_tile_land_type);
        }
        let lowercase = reg.flags(13).expect("lowercase land flags");
        assert_eq!(lowercase.land, LandType::Road);
        assert!(lowercase.no_use_tile_land_type);
    }

    #[test]
    fn gsi_04_04_tiberium_forces_land_before_final_wheel_lookup() {
        let ini = IniFile::from_str(
            "\
[OverlayTypes]
0=ORE
[Clear]
Wheel=100%
[Tiberium]
Wheel=0%
[ORE]
Tiberium=yes
Land=Clear
NoUseTileLandType=no
",
        );
        let reg = OverlayTypeRegistry::from_ini(&ini, None);
        let flags = reg.flags(0).expect("ore flags");

        assert!(flags.tiberium);
        assert_eq!(flags.land, LandType::Tiberium);
        assert!(!flags.no_use_tile_land_type);
        assert!(flags.land_wheel_speed_zero);
        assert_eq!(
            flags.land_speed_costs.expect("Tiberium speed row").wheel,
            Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO)
        );
    }

    #[test]
    fn gsi_04_04_overlay_land_retention_matches_recalc_attributes() {
        let mut ordinary = OverlayTypeFlags {
            land: LandType::Road,
            no_use_tile_land_type: false,
            ..OverlayTypeFlags::default()
        };
        assert_eq!(retained_overlay_land(&ordinary, 0), None);

        ordinary.no_use_tile_land_type = true;
        assert!(uses_early_recalc_land_branch(&ordinary));
        assert_eq!(retained_overlay_land(&ordinary, 0), Some(LandType::Road));

        for land in [LandType::Wall, LandType::Railroad] {
            let flags = OverlayTypeFlags {
                land,
                no_use_tile_land_type: false,
                ..OverlayTypeFlags::default()
            };
            assert!(uses_early_recalc_land_branch(&flags));
            assert_eq!(retained_overlay_land(&flags, 0), Some(land));
        }

        let resource = OverlayTypeFlags {
            tiberium: true,
            land: LandType::Tiberium,
            no_use_tile_land_type: false,
            ..OverlayTypeFlags::default()
        };
        assert_eq!(
            retained_overlay_land(&resource, 4),
            Some(LandType::Tiberium)
        );
        assert_eq!(
            retained_overlay_land(&resource, 1),
            Some(LandType::Tiberium)
        );
        assert_eq!(retained_overlay_land(&resource, 5), None);

        let stock_default = OverlayTypeFlags {
            tiberium: true,
            land: LandType::Tiberium,
            ..OverlayTypeFlags::default()
        };
        assert_eq!(
            [0, 1, 4, 5].map(|slope| retained_overlay_land(&stock_default, slope)),
            [Some(LandType::Tiberium); 4]
        );

        for land in [LandType::Wall, LandType::Railroad] {
            let authoritative = OverlayTypeFlags {
                tiberium: true,
                land,
                no_use_tile_land_type: false,
                ..OverlayTypeFlags::default()
            };
            assert_eq!(retained_overlay_land(&authoritative, 0), Some(land));
            assert_eq!(retained_overlay_land(&authoritative, 1), Some(land));
        }
    }

    #[test]
    fn stock_flat_riparius_variant_ids_use_registry_order() {
        let text = "\
[OverlayTypes]
1=GASAND
2=TIB01
3=TIB02
4=TIB03
5=TIB04
6=TIB05
7=TIB06
8=TIB07
9=TIB08
10=TIB09
11=TIB10
12=TIB11
13=TIB12
";
        let mut sections = String::from(text);
        for i in 1..=12 {
            sections.push_str(&format!("[TIB{:02}]\nTiberium=yes\n", i));
        }
        let ini = IniFile::from_str(&sections);
        let reg = OverlayTypeRegistry::from_ini(&ini, None);

        assert_eq!(
            reg.stock_flat_riparius_variant_ids(),
            Some([1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12])
        );
    }

    #[test]
    fn stock_flat_riparius_variant_ids_require_tiberium_flag() {
        let mut text = String::from("[OverlayTypes]\n");
        for i in 1..=12 {
            text.push_str(&format!("{}=TIB{:02}\n", i, i));
        }
        for i in 1..=11 {
            text.push_str(&format!("[TIB{:02}]\nTiberium=yes\n", i));
        }
        text.push_str("[TIB12]\nTiberium=no\n");

        let ini = IniFile::from_str(&text);
        let reg = OverlayTypeRegistry::from_ini(&ini, None);

        assert_eq!(reg.stock_flat_riparius_variant_ids(), None);
    }

    fn stock_shaped_tiberium_ini(false_flag_name: Option<&str>) -> IniFile {
        let mut text = String::from(
            "\
[Tiberiums]
0=Riparius
1=Cruentus
2=Vinifera
3=Aboreus

[Riparius]
Image=1
[Cruentus]
Image=2
[Vinifera]
Image=3
[Aboreus]
Image=4

[OverlayTypes]
",
        );

        let mut names = Vec::new();
        for raw_key in (1..=170).filter(|key| *key != 40 && *key != 41) {
            let name = match raw_key {
                28..=39 => format!("GEM{:02}", raw_key - 27),
                105..=124 => format!("TIB{:02}", raw_key - 104),
                130..=149 => format!("TIB2_{:02}", raw_key - 129),
                150..=169 => format!("TIB3_{:02}", raw_key - 149),
                170 => "STRAY".to_owned(),
                _ => format!("FILL{raw_key:03}"),
            };
            text.push_str(&format!("{raw_key}={name}\n"));
            names.push(name);
        }
        for name in names {
            let enabled = false_flag_name != Some(name.as_str());
            text.push_str(&format!(
                "[{name}]\nTiberium={}\n",
                if enabled { "yes" } else { "no" }
            ));
        }

        IniFile::from_str(&text)
    }

    fn stock_shaped_tiberium_registries(
        false_flag_name: Option<&str>,
    ) -> (OverlayTypeRegistry, TiberiumTypeRegistry) {
        let ini = stock_shaped_tiberium_ini(false_flag_name);
        (
            OverlayTypeRegistry::from_ini(&ini, None),
            TiberiumTypeRegistry::from_ini(&ini),
        )
    }

    #[test]
    fn overlay_to_tiberium_index_covers_stock_primary_and_extra_boundaries() {
        let (overlays, tiberiums) = stock_shaped_tiberium_registries(None);
        let cases = [
            ("GEM01", 27, 1),
            ("GEM12", 38, 1),
            ("TIB01", 102, 0),
            ("TIB12", 113, 0),
            ("TIB13", 114, 0),
            ("TIB20", 121, 0),
            ("TIB2_01", 127, 2),
            ("TIB2_12", 138, 2),
            ("TIB2_13", 139, 2),
            ("TIB2_20", 146, 2),
            ("TIB3_01", 147, 3),
            ("TIB3_12", 158, 3),
            ("TIB3_13", 159, 3),
            ("TIB3_20", 166, 3),
        ];

        for (name, expected_overlay_id, expected_type_id) in cases {
            let overlay_id = overlays
                .id_for_name(name)
                .unwrap_or_else(|| panic!("{name} id"));
            assert_eq!(overlay_id, expected_overlay_id, "{name} compact id");
            assert_eq!(
                overlays.tiberium_type_for_overlay(&tiberiums, overlay_id),
                Ok(Some(TiberiumTypeId(expected_type_id))),
                "{name} type"
            );
        }

        let after_gem = overlays.id_for_name("FILL042").expect("flagged slot 39");
        assert_eq!(after_gem, 39);
        assert_eq!(
            overlays.tiberium_type_for_overlay(&tiberiums, after_gem),
            Ok(Some(TiberiumTypeId(0))),
            "Cruentus has no extra range; a flagged miss falls back to type zero"
        );
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn retail_overlay_types_fill_the_native_tiberium_ranges() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini") else {
            return;
        };
        let overlays = OverlayTypeRegistry::from_ini(&rules, None);
        let tiberiums = TiberiumTypeRegistry::from_ini(&rules);
        for (slot, first, last) in [
            (0, "TIB01", "TIB20"),
            (1, "GEM01", "GEM12"),
            (2, "TIB2_01", "TIB2_20"),
            (3, "TIB3_01", "TIB3_20"),
        ] {
            let ty = tiberiums.get(TiberiumTypeId(slot)).unwrap();
            let first_id = ty.image().base_overlay().unwrap();
            let last_id =
                first_id + (ty.image().primary_count() + ty.image().slope_count()) as u32 - 1;
            for (overlay_id, name) in [(first_id, first), (last_id, last)] {
                let overlay_id = u8::try_from(overlay_id).unwrap();
                assert_eq!(overlays.name(overlay_id), Some(name), "slot {slot}");
                assert_eq!(
                    overlays
                        .tiberium_type_for_overlay(&tiberiums, overlay_id)
                        .unwrap(),
                    Some(ty.id)
                );
            }
        }
        assert_eq!(overlays.name(168), Some("SROCK01"));
        assert_eq!(
            overlays.tiberium_type_for_overlay(&tiberiums, 168),
            Ok(None)
        );
    }

    #[test]
    fn overlay_to_tiberium_index_rejects_false_flag_before_range_lookup() {
        let (overlays, tiberiums) = stock_shaped_tiberium_registries(Some("TIB2_01"));
        let overlay_id = overlays.id_for_name("TIB2_01").expect("TIB2_01 id");
        assert_eq!(
            overlays.tiberium_type_for_overlay(&tiberiums, overlay_id),
            Ok(None)
        );
    }

    #[test]
    fn overlay_to_tiberium_index_flagged_range_miss_falls_back_to_type_zero() {
        let (overlays, tiberiums) = stock_shaped_tiberium_registries(None);
        let stray_id = overlays.id_for_name("STRAY").expect("STRAY id");
        assert_eq!(stray_id, 167);
        assert_eq!(
            overlays.tiberium_type_for_overlay(&tiberiums, stray_id),
            Ok(Some(TiberiumTypeId(0)))
        );

        let (unflagged, tiberiums) = stock_shaped_tiberium_registries(Some("STRAY"));
        let stray_id = unflagged.id_for_name("STRAY").expect("STRAY id");
        assert_eq!(
            unflagged.tiberium_type_for_overlay(&tiberiums, stray_id),
            Ok(None)
        );
    }

    #[test]
    fn overlay_to_tiberium_index_overlapping_ranges_keep_first_tiberium_order() {
        let mut text = String::from(
            "\
[Tiberiums]
0=Nonmatching
1=FirstDefault
2=SecondDefault

[Nonmatching]
Image=2
[FirstDefault]
Image=1
[SecondDefault]
Image=5

[OverlayTypes]
",
        );
        for key in 0..=102 {
            let name = if key == 102 {
                "TARGET".to_owned()
            } else {
                format!("FILL{key:03}")
            };
            text.push_str(&format!("{key}={name}\n"));
        }
        text.push_str("[TARGET]\nTiberium=yes\n");
        let ini = IniFile::from_str(&text);
        let overlays = OverlayTypeRegistry::from_ini(&ini, None);
        let tiberiums = TiberiumTypeRegistry::from_ini(&ini);
        let target = overlays.id_for_name("TARGET").expect("TARGET id");

        assert_eq!(target, 102);
        assert_eq!(
            overlays.tiberium_type_for_overlay(&tiberiums, target),
            Ok(Some(TiberiumTypeId(1)))
        );

        let cold_first =
            IniFile::from_str(&text.replace("[Nonmatching]\nImage=2", "[Nonmatching]"));
        let cold_first = TiberiumTypeRegistry::from_ini(&cold_first);
        assert_eq!(
            overlays.tiberium_type_for_overlay(&cold_first, target),
            Ok(Some(TiberiumTypeId(1))),
            "an entry without Image= is inert, so the walk reaches the later match"
        );
        let cold_later =
            IniFile::from_str(&text.replace("[FirstDefault]\nImage=1", "[FirstDefault]"));
        let cold_later = TiberiumTypeRegistry::from_ini(&cold_later);
        let earlier_match = OverlayTypeRegistry::from_ini(
            &IniFile::from_str(&(text + "\n[FILL027]\nTiberium=yes\n")),
            None,
        );
        assert_eq!(
            earlier_match.tiberium_type_for_overlay(&cold_later, 27),
            Ok(Some(TiberiumTypeId(0))),
            "an earlier match never visits the later null"
        );
    }

    #[test]
    fn overlay_to_tiberium_index_handles_unknown_and_empty_registries() {
        let (overlays, tiberiums) = stock_shaped_tiberium_registries(None);
        assert_eq!(
            overlays.tiberium_type_for_overlay(&tiberiums, u8::MAX),
            Err(TiberiumImageError::MissingOverlay(255))
        );

        let empty_types = TiberiumTypeRegistry::from_ini(&IniFile::from_str(""));
        let stray_id = overlays.id_for_name("STRAY").expect("STRAY id");
        assert_eq!(
            overlays.tiberium_type_for_overlay(&empty_types, stray_id),
            Ok(None)
        );
    }

    #[test]
    fn tiberium_entry_without_image_is_inert_in_place() {
        let mut ini = stock_shaped_tiberium_ini(None);
        ini.merge(&IniFile::from_str(
            "[Tiberiums]\n4=NoImage\n[NoImage]\nValue=5\n",
        ));
        let overlays = OverlayTypeRegistry::from_ini(&ini, None);
        let tiberiums = TiberiumTypeRegistry::from_ini(&ini);
        assert_eq!(tiberiums.len(), 5);
        let inert: Vec<bool> = tiberiums.types().iter().map(|ty| ty.is_inert()).collect();
        assert_eq!(inert, [false, false, false, false, true]);
        assert!(tiberiums.live(TiberiumTypeId(4)).is_none());
        for (slot, overlay) in [(0, "TIB01"), (1, "GEM01"), (2, "TIB2_01"), (3, "TIB3_01")] {
            assert_eq!(
                overlays
                    .tiberium_type_for_overlay(&tiberiums, overlays.id_for_name(overlay).unwrap()),
                Ok(Some(TiberiumTypeId(slot)))
            );
        }

        let stray = overlays.id_for_name("STRAY").unwrap();
        assert_eq!(
            overlays.tiberium_type_for_overlay(&tiberiums, stray),
            Ok(Some(TiberiumTypeId(0)))
        );
    }

    #[test]
    fn flat_tiberium_variants_remain_twelve_primary_images() {
        let (overlays, tiberiums) = stock_shaped_tiberium_registries(None);
        let expected = [
            ("TIB01", "TIB12", "TIB13"),
            ("GEM01", "GEM12", "FILL042"),
            ("TIB2_01", "TIB2_12", "TIB2_13"),
            ("TIB3_01", "TIB3_12", "TIB3_13"),
        ];

        for (ty, (first, last, first_extra)) in tiberiums.types().iter().zip(expected) {
            let variants: Vec<_> = (0..12)
                .map(|variant| overlays.tiberium_placement_overlay_id(ty, variant).unwrap())
                .collect();
            assert_eq!(variants.len(), 12);
            assert_eq!(
                variants[0],
                overlays.id_for_name(first).expect("first primary")
            );
            assert_eq!(
                variants[11],
                overlays.id_for_name(last).expect("last primary")
            );
            assert!(
                !variants.contains(
                    &overlays
                        .id_for_name(first_extra)
                        .expect("first extra or post-family slot")
                )
            );
        }
    }

    #[test]
    fn gsi_13_05_flat_tiberium_display_uses_signed_cell_product_and_parsed_family() {
        let (overlays, tiberiums) = stock_shaped_tiberium_registries(None);
        let tib12 = overlays.id_for_name("TIB12").expect("TIB12");
        let tib01 = overlays.id_for_name("TIB01").expect("TIB01");
        let tib05 = overlays.id_for_name("TIB05").expect("TIB05");
        let gem12 = overlays.id_for_name("GEM12").expect("GEM12");
        let gem01 = overlays.id_for_name("GEM01").expect("GEM01");

        assert_eq!(
            overlays.tiberium_display_overlay_id(&tiberiums, tib12, 4, 7, 0),
            Ok(Some(tib05)),
            "4 * 7 % 12 selects the fifth Riparius flat image"
        );
        assert_eq!(
            overlays.tiberium_display_overlay_id(&tiberiums, gem12, 0, 7, 0),
            Ok(Some(gem01)),
            "the stored Cruentus identity selects the GEM flat-image family"
        );
        assert_eq!(
            overlays.tiberium_display_overlay_id(&tiberiums, tib12, u16::MAX, 1, 0),
            Ok(tib01.checked_sub(1)),
            "(short)0xffff is -1, so the signed family-base addition selects base - 1"
        );
    }

    #[test]
    fn overlay_y_draw_bias_matches_the_native_predicate() {

        for flags in [
            OverlayTypeFlags {
                tiberium: true,
                ..OverlayTypeFlags::default()
            },
            OverlayTypeFlags {
                wall: true,
                ..OverlayTypeFlags::default()
            },
            OverlayTypeFlags {
                crate_type: true,
                ..OverlayTypeFlags::default()
            },
        ] {
            assert_eq!(flags.y_draw_offset(), -12.0);
        }

        assert_eq!(OverlayTypeFlags::default().y_draw_offset(), 0.0);
        assert_eq!(
            OverlayTypeFlags {
                land: LandType::Railroad,
                ..OverlayTypeFlags::default()
            }
            .y_draw_offset(),
            -1.0
        );
        assert_eq!(
            OverlayTypeFlags {
                bridge_deck: true,
                ..OverlayTypeFlags::default()
            }
            .y_draw_offset(),
            0.0
        );

        assert_eq!(
            OverlayTypeFlags {
                is_veins: true,
                ..OverlayTypeFlags::default()
            }
            .y_draw_offset(),
            0.0
        );
    }

    #[test]
    fn radar_color_reads_through_read_color_rgb() {
        let ini = IniFile::from_str(
            "[OverlayTypes]\n0=A\n1=B\n2=C\n\
             [A]\nRadarColor=220,200,0\n[B]\nRadarColor=220 ,200,0\n[C]\nWall=yes\n",
        );
        let reg = OverlayTypeRegistry::from_ini(&ini, None);
        assert_eq!(reg.flags(0).unwrap().radar_color, Some([220, 200, 0]));

        assert_eq!(reg.flags(1).unwrap().radar_color, Some([0, 0, 0]));
        assert_eq!(reg.flags(2).unwrap().radar_color, None);
    }
    #[test]
    fn only_the_two_bands_get_their_channels_reordered() {
        let rgb = [10, 20, 30];

        assert_eq!(overlay_radar_channel_order(0x00, rgb), rgb);
        assert_eq!(overlay_radar_channel_order(0x7E, rgb), rgb);
        assert_eq!(overlay_radar_channel_order(0x8B, rgb), rgb);
        assert_eq!(overlay_radar_channel_order(0x92, rgb), rgb);
        assert_eq!(overlay_radar_channel_order(0x9F, rgb), rgb);

        for id in [0x7F, 0x8A, 0x93, 0x9E] {
            assert_eq!(
                overlay_radar_channel_order(id, rgb),
                [10, 30, 20],
                "id {id:#04x} sits in a swapped band"
            );
        }
    }
}
