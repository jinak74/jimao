pub mod zone_class {
    pub const GROUND: u8 = 0;
    pub const CRUSHABLE: u8 = 1;
    pub const WALL: u8 = 2;
    pub const BEACH: u8 = 3;
    pub const WATER: u8 = 4;
    pub const BUILDING: u8 = 5;
    pub const IMPASSABLE: u8 = 6;
    pub const OUTSIDE: u8 = 7;
}

use crate::assets::tmp_file::{TmpFile, TmpTile};
use crate::map::authored_overlay::{FinalizedOverlayCell, NO_OVERLAY_IDENTITY};
use crate::map::bridge_facts::{
    BRIDGE_FLAG_ANCHOR_SELF, BRIDGE_FLAG_DESTROYED_OR_RAMP, BRIDGE_FLAG_STRUCTURAL,
    BridgeAnchorRelation, BridgeCellFacts, BridgeFlagStamp, BridgeStampFamily, BridgeStampSlot,
    MODELED_CELLCLASS_BRIDGE_FLAG_MASK, RETAINED_CELLCLASS_BRIDGE_FLAG_MASK,
};
use crate::map::cell_index::NativeCellIdentity;
use crate::map::lat;
use crate::map::map_file::{MapCell, MapFile};
use crate::map::overlay::OverlayEntry;
use crate::map::playfield::PlayfieldBounds;
use crate::map::theater::{self, TheaterData, TileKey, TilesetLookup};
use crate::map::tile_variant_selector::TileVariantSelectionContext;
use crate::map::tube_facts::{NativeTubeCellIndex, TubeFact, TubeId};
use crate::map::tubes::NativeMapTubeReceipt;
use crate::rules::overlay_types::{
    OverlayTypeFlags, OverlayTypeRegistry, clears_tiberium_on_slope, retained_overlay_land,
    uses_early_recalc_land_branch,
};
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_object_type::TerrainObjectType;
use crate::rules::terrain_rules::{LandType, LandTypeSemantics, SpeedCostProfile, TerrainRules};
use crate::util::lookup_hash::LookupMap;
use crate::util::pixel_conversion::PixelConversionBounds;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{
    Arc,
    atomic::{AtomicI16, AtomicI32, AtomicU8, AtomicU32, AtomicU64, Ordering},
};

mod allocated_order;
mod bridge_flags;
mod build;
mod cell_recalc;
mod cliffs;
mod deformation;
mod ice;
mod mutation;
mod native_cell;
mod pavement;
mod recalc_catalog;
mod saved_terrain;
mod terrain_cells;
mod tubes;

#[cfg(all(test, tests_map))]
mod damaged_radar_tests;
#[cfg(all(test, tests_map))]
mod pavement_catalog_tests;
#[cfg(any(test, feature = "test-support"))]
mod tests;

pub(crate) use allocated_order::{AllocatedCellOrder, ROW_NEIGHBORS};
pub(crate) use bridge_flags::RealCellBridgeFlags0x1180;
pub use build::OverlayLoadSource;
pub(crate) use build::cliff_back_normal_reclass_applies;
pub use build::map_tiles_exist;
pub(crate) use build::may_bind_authored_tile_animation;
pub use build::{AuthoredTerrainFill, RadarColorMetadata, current_tile_permissions};
use build::{presentation_tile_parts, wheel_speed_at_or_below_one_percent};
pub(crate) use cell_recalc::{
    AutomaticTubeAllocation, AutomaticTubeRequest, LoadCellRecalcEffects, LoadCellRecalcError,
    LoadCellRecalcOutcome, LoadCellRecalcState, is_behind_cliff,
};
use cliffs::DestroyableCliffCatalog;
pub(crate) use ice::IceTiles;
pub(crate) use native_cell::DetachedRun;
pub(crate) use native_cell::SavedSharedCellDummy;
pub(crate) use native_cell::{
    CellClassProjectionView, NativeAllocatedCellCursor, NativeLocalCellCursor,
};
pub use native_cell::{NativeCellQuery, SharedCellDummy, SharedCellDummySnapshot};
use recalc_catalog::BridgeRecalcCatalog;
pub(crate) use recalc_catalog::BridgeRecalcCatalogError;
pub use saved_terrain::{SavedCellLandValues, SavedTerrainError, SavedTerrainTemplate};
#[cfg(any(test, feature = "test-support"))]
pub use tests::{
    bridge_constructor_terrain, install_bridge_batch_test_catalog,
    install_bridge_query_test_catalog, install_clear_test_catalog,
    install_no_registered_tiles_test_catalog, install_ordinary_repair_test_catalog,
    install_tunnel_repair_test_catalog, install_water_repair_test_catalog,
};
pub(crate) use tubes::NativeTubeRegistryBindError;

pub(crate) fn overlay_reduced_zone_type(flags: Option<&OverlayTypeFlags>) -> Option<u8> {
    let flags = flags?;
    if flags.crushable {
        Some(zone_class::CRUSHABLE)
    } else if flags.wall {
        Some(zone_class::WALL)
    } else if flags.land_wheel_speed_zero || flags.is_a_rock {
        Some(zone_class::IMPASSABLE)
    } else if flags.is_rubble {
        Some(zone_class::GROUND)
    } else {
        None
    }
}

pub(crate) fn recalc_zone_type(
    outside: bool,
    overlay_zone_type: Option<u8>,
    land_type: u8,
    wheel_speed: Option<crate::util::native_x87::NativeF32Bits>,
    terrain_object_occupation: Option<i32>,
) -> u8 {
    recalc_zone_type_for_wheel_block(
        outside,
        overlay_zone_type,
        land_type,
        wheel_speed_at_or_below_one_percent(wheel_speed),
        terrain_object_occupation,
    )
}

pub(crate) fn recalc_zone_type_with_buildings(
    outside: bool,
    overlay_zone_type: Option<u8>,
    land_type: u8,
    wheel_speed: Option<crate::util::native_x87::NativeF32Bits>,
    terrain_object_occupation: Option<i32>,
    building_impassable: bool,
) -> u8 {
    let wheel_blocked = wheel_speed_at_or_below_one_percent(wheel_speed);
    let reaches_objects = !outside
        && overlay_zone_type.is_none()
        && land_type != LandType::Water.as_index()
        && land_type != LandType::Beach.as_index()
        && !wheel_blocked;
    if building_impassable && reaches_objects {
        return zone_class::IMPASSABLE;
    }
    recalc_zone_type_for_wheel_block(
        outside,
        overlay_zone_type,
        land_type,
        wheel_blocked,
        terrain_object_occupation,
    )
}

pub(crate) fn recalc_zone_type_for_wheel_block(
    outside: bool,
    overlay_zone_type: Option<u8>,
    land_type: u8,
    wheel_blocked: bool,
    terrain_object_occupation: Option<i32>,
) -> u8 {
    if outside {
        zone_class::OUTSIDE
    } else if let Some(zone_type) = overlay_zone_type {
        zone_type
    } else if land_type == LandType::Water.as_index() {
        zone_class::WATER
    } else if land_type == LandType::Beach.as_index() {
        zone_class::BEACH
    } else if wheel_blocked {
        zone_class::IMPASSABLE
    } else if terrain_object_occupation == Some(7) {
        zone_class::WALL
    } else if terrain_object_occupation.is_some() {
        zone_class::BUILDING
    } else {
        zone_class::GROUND
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]

pub enum RampDirection {
    West,
    North,
    East,
    South,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum BridgeDirection {

    EastWest,

    NorthSouth,

    Low,
}

impl BridgeDirection {

    pub fn from_overlay_id(overlay_id: u8) -> Self {
        match overlay_id {
            24 | 237 => Self::EastWest,
            25 | 238 => Self::NorthSouth,
            _ => Self::Low,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct BridgeLayer {

    pub deck_level: u8,

    pub direction: BridgeDirection,
}

impl BridgeLayer {

    pub fn for_overlay(overlay_id: u8, level: u8) -> Self {
        let direction = BridgeDirection::from_overlay_id(overlay_id);
        let deck_level = match direction {
            BridgeDirection::Low => level,
            BridgeDirection::EastWest | BridgeDirection::NorthSouth => level.wrapping_add(4),
        };
        Self {
            deck_level,
            direction,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ResolvedTerrainCell {
    pub rx: u16,
    pub ry: u16,
    pub source_tile_index: i32,
    pub source_sub_tile: u8,
    pub final_tile_index: i32,
    pub final_sub_tile: u8,

    pub is_wood_bridge_repair_tile: bool,
    pub level: u8,

    pub legacy_ice_byte: u8,
    pub filled_clear: bool,
    pub tileset_index: Option<u16>,

    pub land_type: u8,
    pub slope_type: u8,

    pub template_height: u8,

    pub height_in_pixels: i8,

    pub render_offset_x: i32,
    pub render_offset_y: i32,
    pub speed_costs: SpeedCostProfile,

    pub accepts_smudge: bool,

    pub allows_tiberium: bool,

    pub variant: u8,
    pub has_ramp: bool,
    pub canonical_ramp: Option<RampDirection>,
    pub ground_walk_blocked: bool,
    pub terrain_object_blocks: bool,

    pub terrain_object_occupation: Option<i32>,
    pub overlay_blocks: bool,

    pub overlay_zone_type: Option<u8>,

    pub outside_playfield: bool,

    pub zone_type: u8,

    pub base_ground_walk_blocked: bool,
    pub base_build_blocked: bool,

    pub base_land_type: u8,

    pub base_speed_costs: SpeedCostProfile,
    pub has_bridge_deck: bool,
    pub bridge_walkable: bool,
    pub bridge_transition: bool,
    pub bridge_deck_level: u8,
    pub bridge_layer: Option<BridgeLayer>,
    pub bridge_facts: BridgeCellFacts,

    pub tube_index: Option<TubeId>,

    pub radar_left: [u8; 3],

    pub radar_right: [u8; 3],

    pub has_damaged_data: bool,
}

impl ResolvedTerrainCell {

    fn refresh_current_height_projection(&mut self) {
        if let Some(layer) = self.bridge_layer.as_mut() {
            layer.deck_level = match layer.direction {
                BridgeDirection::Low => self.level,
                _ => self.level.wrapping_add(4),
            };
        }
        self.bridge_deck_level = if self.bridge_facts.has_structural_bridge()
            || self
                .bridge_layer
                .as_ref()
                .is_some_and(|layer| layer.direction != BridgeDirection::Low)
        {
            self.level.wrapping_add(4)
        } else {
            self.level
        };
    }

    pub(crate) fn retained_high_bridge_base_level(&self) -> Option<u8> {
        let lift = crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS as i16;
        let base = self.bridge_facts.fixed_deck_level?.checked_sub(lift)?;
        i8::try_from(base).ok().map(|base| base as u8)
    }

    pub fn high_bridge_art_base_level(&self) -> u8 {
        self.retained_high_bridge_base_level().unwrap_or(self.level)
    }

    pub fn bridge_deck_level_if_any(&self) -> Option<u8> {
        self.has_bridge_deck.then_some(self.bridge_deck_level)
    }

    pub fn high_bridge_deck_level(&self) -> Option<u8> {
        self.bridge_deck_level_if_any().filter(|_| {
            !self
                .bridge_layer
                .as_ref()
                .is_some_and(|layer| layer.direction == BridgeDirection::Low)
        })
    }

    pub fn bridge_flags(&self) -> u32 {
        self.bridge_facts.raw_flags
    }

    pub fn is_low_bridge_tube_cell(&self) -> bool {
        self.tube_index.is_some() && self.land_type == LandType::Tunnel.as_index()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TerrainTileAnimation {
    pub rx: u16,
    pub ry: u16,

    pub anim_name: String,

    pub world_x: i32,
    pub world_y: i32,

    pub world_z: i32,

    pub z_adjust: i32,
}

pub fn scheduler_anim_roots(
    rules: &RuleSet,
    tile_animations: &[TerrainTileAnimation],
) -> Vec<String> {
    let overlay_registry = rules.overlay_registry();
    let mut roots = BTreeSet::new();
    roots.extend(
        rules
            .general
            .damage_fire_types
            .iter()
            .map(|anim| anim.name.trim().to_ascii_uppercase())
            .filter(|name| !name.is_empty()),
    );
    roots.extend(
        tile_animations
            .iter()
            .map(|anim| anim.anim_name.trim().to_ascii_uppercase())
            .filter(|name| !name.is_empty()),
    );

    {
        let wake = rules.general.wake.name.trim().to_ascii_uppercase();
        if !wake.is_empty() {
            roots.insert(wake);
        }
    }
    roots.extend(
        [
            rules.crate_rules.wood_crate_img.as_deref(),
            rules.crate_rules.crate_img.as_deref(),
            rules.crate_rules.water_crate_img.as_deref(),
        ]
        .into_iter()
        .flatten()
        .filter_map(|name| overlay_registry.id_for_name(name))
        .filter_map(|overlay_id| overlay_registry.flags(overlay_id))
        .filter_map(|flags| flags.cell_anim.as_deref())
        .map(|name| name.trim().to_ascii_uppercase())
        .filter(|name| !name.is_empty()),
    );

    roots.extend(
        (0..overlay_registry.len())
            .filter_map(|index| u8::try_from(index).ok())
            .filter_map(|id| overlay_registry.flags(id))
            .filter(|flags| flags.tiberium)
            .filter_map(|flags| flags.cell_anim.as_deref())
            .map(str::to_ascii_uppercase),
    );
    roots.into_iter().collect()
}

const LEPTONS_PER_CELL: i32 = crate::util::lepton::LEPTONS_PER_CELL_I32;

const CELL_CENTRE_LEPTONS: i32 = LEPTONS_PER_CELL / 2;

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DynamicTerrainCellState {
    pub final_tile_index: i32,
    pub final_sub_tile: u8,
    pub is_wood_bridge_repair_tile: bool,
    pub level: u8,
    pub filled_clear: bool,
    pub tileset_index: Option<u16>,
    pub land_type: u8,
    pub slope_type: u8,
    pub template_height: u8,
    pub height_in_pixels: i8,
    pub render_offset_x: i32,
    pub render_offset_y: i32,
    pub speed_costs: SpeedCostProfile,
    pub accepts_smudge: bool,
    pub allows_tiberium: bool,
    pub variant: u8,
    pub has_ramp: bool,
    pub canonical_ramp: Option<RampDirection>,
    pub ground_walk_blocked: bool,
    pub overlay_blocks: bool,
    pub overlay_zone_type: Option<u8>,
    pub zone_type: u8,
    pub base_ground_walk_blocked: bool,
    pub base_build_blocked: bool,
    pub base_land_type: u8,
    pub base_speed_costs: SpeedCostProfile,
    pub has_bridge_deck: bool,
    pub bridge_walkable: bool,
    pub bridge_transition: bool,
    pub bridge_deck_level: u8,
    pub bridge_layer: Option<BridgeLayer>,
    pub bridge_facts: BridgeCellFacts,
    pub radar_left: [u8; 3],
    pub radar_right: [u8; 3],
    pub has_damaged_data: bool,
}

impl DynamicTerrainCellState {
    pub fn capture(cell: &ResolvedTerrainCell) -> Self {
        Self {
            final_tile_index: cell.final_tile_index,
            final_sub_tile: cell.final_sub_tile,
            is_wood_bridge_repair_tile: cell.is_wood_bridge_repair_tile,
            level: cell.level,
            filled_clear: cell.filled_clear,
            tileset_index: cell.tileset_index,
            land_type: cell.land_type,
            slope_type: cell.slope_type,
            template_height: cell.template_height,
            height_in_pixels: cell.height_in_pixels,
            render_offset_x: cell.render_offset_x,
            render_offset_y: cell.render_offset_y,
            speed_costs: cell.speed_costs,
            accepts_smudge: cell.accepts_smudge,
            allows_tiberium: cell.allows_tiberium,
            variant: cell.variant,
            has_ramp: cell.has_ramp,
            canonical_ramp: cell.canonical_ramp,
            ground_walk_blocked: cell.ground_walk_blocked,
            overlay_blocks: cell.overlay_blocks,
            overlay_zone_type: cell.overlay_zone_type,
            zone_type: cell.zone_type,
            base_ground_walk_blocked: cell.base_ground_walk_blocked,
            base_build_blocked: cell.base_build_blocked,
            base_land_type: cell.base_land_type,
            base_speed_costs: cell.base_speed_costs,
            has_bridge_deck: cell.has_bridge_deck,
            bridge_walkable: cell.bridge_walkable,
            bridge_transition: cell.bridge_transition,
            bridge_deck_level: cell.bridge_deck_level,
            bridge_layer: cell.bridge_layer.clone(),
            bridge_facts: cell.bridge_facts,
            radar_left: cell.radar_left,
            radar_right: cell.radar_right,
            has_damaged_data: cell.has_damaged_data,
        }
    }

    fn apply(&self, cell: &mut ResolvedTerrainCell) {
        cell.final_tile_index = self.final_tile_index;
        cell.final_sub_tile = self.final_sub_tile;
        cell.is_wood_bridge_repair_tile = self.is_wood_bridge_repair_tile;
        cell.filled_clear = self.filled_clear;
        cell.tileset_index = self.tileset_index;
        cell.land_type = self.land_type;
        cell.slope_type = self.slope_type;
        cell.template_height = self.template_height;
        cell.height_in_pixels = self.height_in_pixels;
        cell.render_offset_x = self.render_offset_x;
        cell.render_offset_y = self.render_offset_y;
        cell.speed_costs = self.speed_costs;
        cell.accepts_smudge = self.accepts_smudge;
        cell.allows_tiberium = self.allows_tiberium;
        cell.variant = self.variant;
        cell.has_ramp = self.has_ramp;
        cell.canonical_ramp = self.canonical_ramp;
        cell.ground_walk_blocked = self.ground_walk_blocked;
        cell.overlay_blocks = self.overlay_blocks;
        cell.overlay_zone_type = self.overlay_zone_type;
        cell.zone_type = self.zone_type;
        cell.base_ground_walk_blocked = self.base_ground_walk_blocked;
        cell.base_build_blocked = self.base_build_blocked;
        cell.base_land_type = self.base_land_type;
        cell.base_speed_costs = self.base_speed_costs;
        cell.has_bridge_deck = self.has_bridge_deck;
        cell.bridge_walkable = self.bridge_walkable;
        cell.bridge_transition = self.bridge_transition;
        cell.bridge_deck_level = self.bridge_deck_level;
        cell.bridge_layer = self.bridge_layer.clone();
        cell.bridge_facts = self.bridge_facts;
        cell.radar_left = self.radar_left;
        cell.radar_right = self.radar_right;
        cell.has_damaged_data = self.has_damaged_data;
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct DynamicTerrainCells(BTreeMap<(u16, u16), DynamicTerrainCellState>);

impl DynamicTerrainCells {

    pub fn record(&mut self, cell: &ResolvedTerrainCell) {
        self.0
            .insert((cell.rx, cell.ry), DynamicTerrainCellState::capture(cell));
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    pub(crate) fn apply_to(&self, grid: &mut ResolvedTerrainGrid) -> Result<(), (u16, u16)> {
        for (&(rx, ry), state) in &self.0 {
            if !grid.apply_dynamic_cell_state(rx, ry, state) {
                return Err((rx, ry));
            }
        }
        Ok(())
    }

    pub fn get(&self, cell: &(u16, u16)) -> Option<&DynamicTerrainCellState> {
        self.0.get(cell)
    }

    pub(crate) fn hash_simulation(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.0.len().hash(hasher);
        for (cell, state) in &self.0 {
            cell.hash(hasher);
            DynamicTerrainCellState {
                variant: 0,
                render_offset_x: 0,
                render_offset_y: 0,
                radar_left: [0; 3],
                radar_right: [0; 3],
                ..state.clone()
            }
            .hash(hasher);
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = (&(u16, u16), &DynamicTerrainCellState)> {
        self.0.iter()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Debug, Clone)]
struct PristineTmpHeader {
    subtiles: Vec<(i32, bool)>,
    total_file_count: usize,
}

impl PristineTmpHeader {
    fn damaged_data(&self, sub: u8) -> bool {
        self.subtiles[usize::from(sub) % self.subtiles.len()].1
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LevelSpan {
    pub min: i8,
    pub max: i8,
}

impl LevelSpan {

    pub const FULL: Self = Self {
        min: i8::MIN,
        max: i8::MAX,
    };

    fn of(levels: impl IntoIterator<Item = u8>) -> Self {
        let mut span = Self::default();
        for level in levels {
            span.widen(level);
        }
        span
    }

    fn of_terrain(
        cells: impl IntoIterator<Item = impl std::borrow::Borrow<ResolvedTerrainCell>>,
    ) -> Self {
        let mut span = Self::default();
        for cell in cells {
            let cell = cell.borrow();
            span.widen(cell.level);
            if let Some(base) = cell.retained_high_bridge_base_level() {
                span.widen(base);
            }
        }
        span
    }

    fn widen(&mut self, level: u8) {
        self.min = self.min.min(level as i8);
        self.max = self.max.max(level as i8);
    }

    pub fn contains(&self, level: u8) -> bool {
        (self.min..=self.max).contains(&(level as i8))
    }
}

#[derive(Debug, Clone)]
pub struct ResolvedTerrainGrid {
    width: u16,
    height: u16,

    land_speed_costs: [SpeedCostProfile; LandType::ALL.len()],

    overlay_passability: crate::util::synced::Synced<Vec<OverlayPassability>>,

    native_tmp_draw_heights: crate::util::synced::Synced<LookupMap<u16, PristineTmpHeader>>,

    cells: terrain_cells::TerrainCells,

    level_span: LevelSpan,

    shared_cell_dummy: SharedCellDummy,

    mutation_epoch: u64,

    native_allocated: Option<crate::util::synced::Synced<Vec<bool>>>,

    radar_color_valid: crate::util::synced::Synced<Vec<bool>>,

    damaged_radar_metadata: crate::util::synced::Synced<
        Vec<Option<Result<RadarColorMetadata, BridgeRecalcCatalogError>>>,
    >,
    tube_facts: Vec<TubeFact>,

    native_tube_indices: Vec<NativeTubeCellIndex>,

    tube_native_ids: Vec<Option<i32>>,

    clear_tile_id: u16,

    water_tiles: crate::map::rmg::tiles::TileIds,

    tile_registry_len: Option<usize>,

    tile_burrowing_permissions: Option<Vec<bool>>,

    dummy_accepts_smudge: bool,

    bridge_set_start: Option<u16>,

    high_bridge_rim_tiles: Option<super::bridge_rim_tiles::HighBridgeRimTiles>,
    wood_bridge_rim_tiles: super::bridge_rim_tiles::WoodBridgeRimTiles,

    wood_bridge_set_start: Option<u16>,

    tile_animations: Vec<TerrainTileAnimation>,

    destroyable_cliff_catalog: Option<DestroyableCliffCatalog>,

    deformation_catalog: Option<deformation::DeformationCatalog>,

    ice_catalog: Option<ice::IceCatalog>,

    deformation_enabled: bool,

    bridge_recalc_catalog: Option<Arc<BridgeRecalcCatalog>>,

    allocation_caches: allocated_order::AllocationCaches,
}

#[cfg(any(test, feature = "test-support"))]
pub fn test_flat_ground_grid(size: u16) -> ResolvedTerrainGrid {
    let costs = SpeedCostProfile {
        foot: Some(crate::util::native_x87::NativeF32Bits::ONE),
        track: Some(crate::util::native_x87::NativeF32Bits::ONE),
        wheel: Some(crate::util::native_x87::NativeF32Bits::ONE),
        winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
        ..Default::default()
    };
    test_grid(size, size, |rx, ry| ResolvedTerrainCell {
        speed_costs: costs,
        base_speed_costs: costs,
        ..test_flat_cell(rx, ry)
    })
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) const TEST_RETAIL_CLEAR_INI: &str = "[Clear]\nFoot=100%\nTrack=100%\nWheel=100%\nFloat=0%\n\
    Hover=50%\nAmphibious=80%\nFloatBeach=0%\n";

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn test_retail_clear_speed_costs() -> SpeedCostProfile {
    static ROW: std::sync::OnceLock<SpeedCostProfile> = std::sync::OnceLock::new();
    *ROW.get_or_init(|| {
        TerrainRules::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            TEST_RETAIL_CLEAR_INI,
        ))
        .row(LandType::Clear)
        .speed_costs
    })
}

#[cfg(any(test, feature = "test-support"))]
pub fn test_retail_clear_rules() -> TerrainRules {
    TerrainRules::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        TEST_RETAIL_CLEAR_INI,
    ))
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn test_retail_clear_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    ResolvedTerrainCell {
        speed_costs: test_retail_clear_speed_costs(),
        base_speed_costs: test_retail_clear_speed_costs(),
        ..test_clear_cell(rx, ry)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn test_retail_clear_grid(width: u16, height: u16) -> ResolvedTerrainGrid {
    let mut grid = test_grid(width, height, test_retail_clear_cell);
    grid.set_land_speed_rules_for_test(&test_retail_clear_rules());
    grid
}

#[cfg(any(test, feature = "test-support"))]
pub fn test_grid(
    width: u16,
    height: u16,
    mut cell: impl FnMut(u16, u16) -> ResolvedTerrainCell,
) -> ResolvedTerrainGrid {
    let mut cells = Vec::with_capacity(usize::from(width) * usize::from(height));
    for ry in 0..height {
        for rx in 0..width {
            cells.push(cell(rx, ry));
        }
    }
    ResolvedTerrainGrid::from_cells(width, height, cells)
}

#[cfg(any(test, feature = "test-support"))]
pub const TEST_OPEN_SPEED_COSTS: SpeedCostProfile = SpeedCostProfile {
    foot: Some(crate::util::native_x87::NativeF32Bits::ONE),
    track: Some(crate::util::native_x87::NativeF32Bits::ONE),
    wheel: Some(crate::util::native_x87::NativeF32Bits::ONE),
    float: Some(crate::util::native_x87::NativeF32Bits::ONE),
    amphibious: Some(crate::util::native_x87::NativeF32Bits::ONE),
    float_beach: Some(crate::util::native_x87::NativeF32Bits::ONE),
    hover: Some(crate::util::native_x87::NativeF32Bits::ONE),
    winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
};

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn test_clear_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    test_flat_cell(rx, ry)
}

#[cfg(any(test, feature = "test-support"))]
pub fn test_smudge_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    ResolvedTerrainCell {
        accepts_smudge: true,
        ..test_clear_cell(rx, ry)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn test_tiberium_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    ResolvedTerrainCell {
        allows_tiberium: true,
        ..test_smudge_cell(rx, ry)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn test_filled_smudge_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    ResolvedTerrainCell {
        filled_clear: true,
        accepts_smudge: true,
        ..test_flat_cell(rx, ry)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn test_loader_clear_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    ResolvedTerrainCell {
        filled_clear: true,
        tileset_index: None,
        ..test_smudge_cell(rx, ry)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn test_flat_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    ResolvedTerrainCell {
        legacy_ice_byte: 0,
        rx,
        ry,
        source_tile_index: 0,
        source_sub_tile: 0,
        final_tile_index: 0,
        final_sub_tile: 0,
        is_wood_bridge_repair_tile: false,
        level: 0,
        filled_clear: false,
        tileset_index: Some(0),
        land_type: 0,
        slope_type: 0,
        template_height: 0,
        render_offset_x: 0,
        render_offset_y: 0,
        speed_costs: SpeedCostProfile::default(),
        height_in_pixels: 0,
        variant: 0,
        accepts_smudge: false,
        allows_tiberium: false,
        has_ramp: false,
        canonical_ramp: None,
        ground_walk_blocked: false,
        terrain_object_blocks: false,
        terrain_object_occupation: None,
        overlay_blocks: false,
        overlay_zone_type: None,
        outside_playfield: false,
        zone_type: 0,
        base_ground_walk_blocked: false,
        base_build_blocked: false,
        base_land_type: 0,
        base_speed_costs: Default::default(),
        has_bridge_deck: false,
        bridge_walkable: false,
        bridge_transition: false,
        bridge_deck_level: 0,
        bridge_layer: None,
        bridge_facts: crate::map::bridge_facts::BridgeCellFacts::default(),
        tube_index: None,
        radar_left: [0, 0, 0],
        radar_right: [0, 0, 0],
        has_damaged_data: false,
    }
}

fn land_row(rules: Option<&TerrainRules>, land: LandType) -> LandTypeSemantics {
    rules.map_or(
        LandTypeSemantics {
            buildable: true,
            ground_blocked: false,
            speed_costs: SpeedCostProfile::default(),
        },
        |rules| *rules.row(land),
    )
}

fn land_speed_cost_profiles(
    rules: Option<&TerrainRules>,
) -> [SpeedCostProfile; LandType::ALL.len()] {
    LandType::ALL.map(|land| land_row(rules, land).speed_costs)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OverlayPassability {
    pub wall: bool,
    pub crushable: bool,
}

fn overlay_passability_flags(registry: Option<&OverlayTypeRegistry>) -> Vec<OverlayPassability> {
    let Some(registry) = registry else {
        return Vec::new();
    };

    (0..=u8::MAX)
        .map_while(|id| registry.flags(id))
        .map(|flags| OverlayPassability {
            wall: flags.wall,
            crushable: flags.crushable,
        })
        .collect()
}

#[derive(Default)]
struct SyncedTerrain {
    cells: terrain_cells::TerrainCells,
    overlay_passability: crate::util::synced::Synced<Vec<OverlayPassability>>,
    native_tmp_draw_heights: crate::util::synced::Synced<LookupMap<u16, PristineTmpHeader>>,
    native_allocated: Option<crate::util::synced::Synced<Vec<bool>>>,
    radar_color_valid: crate::util::synced::Synced<Vec<bool>>,
    damaged_radar_metadata: crate::util::synced::Synced<
        Vec<Option<Result<RadarColorMetadata, BridgeRecalcCatalogError>>>,
    >,
}

impl ResolvedTerrainGrid {
    fn take_synced(&mut self) -> SyncedTerrain {
        SyncedTerrain {
            cells: std::mem::take(&mut self.cells),
            overlay_passability: std::mem::take(&mut self.overlay_passability),
            native_tmp_draw_heights: std::mem::take(&mut self.native_tmp_draw_heights),
            native_allocated: self.native_allocated.take(),
            radar_color_valid: std::mem::take(&mut self.radar_color_valid),
            damaged_radar_metadata: std::mem::take(&mut self.damaged_radar_metadata),
        }
    }

    fn put_synced(&mut self, parts: SyncedTerrain) {
        self.cells = parts.cells;
        self.overlay_passability = parts.overlay_passability;
        self.native_tmp_draw_heights = parts.native_tmp_draw_heights;
        self.native_allocated = parts.native_allocated;
        self.radar_color_valid = parts.radar_color_valid;
        self.damaged_radar_metadata = parts.damaged_radar_metadata;
    }

    pub(crate) fn sync_into(&mut self, mirror: &mut Self) {
        let mut theirs = mirror.take_synced();
        let mut mine = self.take_synced();

        let caches = std::mem::take(&mut mirror.allocation_caches);
        let catalog = mirror.bridge_recalc_catalog.take();
        *mirror = self.clone();
        mirror.allocation_caches = caches;

        mirror.bridge_recalc_catalog = match (catalog, self.bridge_recalc_catalog.as_ref()) {
            (Some(own), Some(_)) => Some(own),
            (_, live) => live.map(|live| Arc::new((**live).clone())),
        };
        mine.cells.sync_into(&mut theirs.cells);
        mine.overlay_passability
            .sync_into(&mut theirs.overlay_passability);
        mine.native_tmp_draw_heights
            .sync_into(&mut theirs.native_tmp_draw_heights);
        theirs.native_allocated = match (mine.native_allocated.as_mut(), theirs.native_allocated) {
            (Some(own), Some(mut copy)) => {
                own.sync_into(&mut copy);
                Some(copy)
            }
            (Some(own), None) => {
                let mut copy = crate::util::synced::Synced::default();
                own.sync_into(&mut copy);
                Some(copy)
            }
            (None, _) => None,
        };
        mine.radar_color_valid
            .sync_into(&mut theirs.radar_color_valid);
        mine.damaged_radar_metadata
            .sync_into(&mut theirs.damaged_radar_metadata);
        self.put_synced(mine);
        mirror.put_synced(theirs);
        mirror.fork_cell_dummy();
    }
}

impl ResolvedTerrainGrid {
    pub fn from_cells(width: u16, height: u16, cells: Vec<ResolvedTerrainCell>) -> Self {
        Self::from_cells_with_tubes(width, height, cells, Vec::new())
    }

    pub fn from_cells_with_tubes(
        width: u16,
        height: u16,
        cells: Vec<ResolvedTerrainCell>,
        tube_facts: Vec<TubeFact>,
    ) -> Self {
        let tube_native_ids = vec![None; tube_facts.len()];
        let native_tube_indices = cells
            .iter()
            .map(|cell| {
                cell.tube_index
                    .map_or(NativeTubeCellIndex::NONE, |tube_id| {
                        NativeTubeCellIndex::from_registry_ordinal(tube_id.as_usize())
                    })
            })
            .collect();
        let radar_color_valid: Vec<bool> = cells
            .iter()
            .map(|cell| cell.radar_left != [0, 0, 0] || cell.radar_right != [0, 0, 0])
            .collect();
        let damaged_radar_metadata = vec![None; cells.len()];
        Self {
            width,
            height,
            level_span: LevelSpan::of_terrain(&cells),
            cells: terrain_cells::TerrainCells::new(cells),
            land_speed_costs: land_speed_cost_profiles(None),
            overlay_passability: Default::default(),
            native_tmp_draw_heights: Default::default(),
            shared_cell_dummy: SharedCellDummy::fresh(),
            mutation_epoch: 0,
            native_allocated: None,
            radar_color_valid: radar_color_valid.into(),
            damaged_radar_metadata: damaged_radar_metadata.into(),
            tube_facts,
            native_tube_indices,
            tube_native_ids,
            clear_tile_id: 0,
            water_tiles: crate::map::rmg::tiles::TileIds::from_keys(&Default::default()),
            tile_registry_len: None,
            tile_burrowing_permissions: None,
            dummy_accepts_smudge: false,
            bridge_set_start: None,
            high_bridge_rim_tiles: None,
            wood_bridge_rim_tiles: Default::default(),
            wood_bridge_set_start: None,
            tile_animations: Vec::new(),
            destroyable_cliff_catalog: None,
            deformation_catalog: None,
            ice_catalog: None,
            deformation_enabled: false,
            bridge_recalc_catalog: None,
            allocation_caches: Default::default(),
        }
    }

    pub fn tile_allows_burrowing(&self, tile: i32) -> bool {
        usize::try_from(tile)
            .ok()
            .and_then(|index| self.tile_burrowing_permissions.as_ref()?.get(index))
            .copied()
            .unwrap_or(true)
    }

    pub(crate) fn hash_burrowing_permissions(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        if let Some(permissions) = &self.tile_burrowing_permissions {
            b"tile-burrowing-permissions-v1".hash(hasher);
            permissions.hash(hasher);
        }
    }

    pub(crate) fn land_speed_costs(&self, land: i32) -> SpeedCostProfile {
        usize::try_from(land)
            .ok()
            .and_then(|index| self.land_speed_costs.get(index))
            .copied()
            .unwrap_or_default()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_land_speed_rules_for_test(&mut self, rules: &TerrainRules) {
        self.land_speed_costs = land_speed_cost_profiles(Some(rules));
    }

    pub(crate) fn overlay_passability(&self, overlay: i32) -> Option<OverlayPassability> {
        usize::try_from(overlay)
            .ok()
            .and_then(|index| self.overlay_passability.get(index))
            .copied()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_overlay_types_for_test(&mut self, registry: &OverlayTypeRegistry) {
        self.overlay_passability = overlay_passability_flags(Some(registry)).into();
    }

    pub fn tile_animations(&self) -> &[TerrainTileAnimation] {
        &self.tile_animations
    }

    pub fn width(&self) -> u16 {
        self.width
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn projectile_water_set_base(&self) -> i32 {
        self.water_tiles.water_base
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_projectile_water_set_base(&mut self, base: i32) {
        self.water_tiles.water_base = base;
    }

    pub(crate) fn native_cell_is_water_tile(&self, cell: NativeCellIdentity) -> bool {
        self.water_tiles
            .is_water_shore_or_waterfall(self.native_cell_tile_index(cell))
    }

    pub(crate) fn native_cell_is_water_set_tile(&self, cell: NativeCellIdentity) -> bool {
        self.tile_is_water_set(self.native_cell_tile_index(cell))
    }

    pub(crate) fn tile_is_water_set(&self, tile: i32) -> bool {
        let base = self.water_tiles.water_base;
        tile >= base && tile < base.wrapping_add(14)
    }

    pub fn current_tile_radar_metadata(&self, rx: u16, ry: u16) -> Option<RadarColorMetadata> {
        let index = self.index(rx, ry)?;
        let cell = self.cells.get(index)?;
        if cell.bridge_facts.raw_flags & super::bridge_pavement::DAMAGED_PAVEMENT != 0
            && let Some(metadata) = self
                .damaged_radar_metadata
                .get(index)
                .and_then(Option::as_ref)
        {

            return metadata.as_ref().ok().copied();
        }
        Some(RadarColorMetadata {
            left: cell.radar_left,
            right: cell.radar_right,
            valid: self.radar_color_valid.get(index).copied().unwrap_or(false),
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_set_damaged_radar_metadata(
        &mut self,
        rx: u16,
        ry: u16,
        metadata: RadarColorMetadata,
    ) {
        let index = self.index(rx, ry).expect("test damaged-radar cell exists");
        self.damaged_radar_metadata[index] = Some(Ok(metadata));
    }

    pub fn height(&self) -> u16 {
        self.height
    }

    pub fn native_tmp_draw_height(&self, tile: i32, sub_tile: u8) -> i32 {
        let key = if matches!(tile, -1 | 0xFF | 0xFFFF) {
            (self.clear_tile_id, 0)
        } else if let Ok(tile) = u16::try_from(tile) {
            (tile, sub_tile)
        } else {
            return 30;
        };
        if let Some(heights) = self.native_tmp_draw_heights.get(&key.0) {

            return heights.subtiles[usize::from(key.1) % heights.subtiles.len()].0;
        }

        30
    }

    pub(crate) fn native_tmp_has_damaged_data(&self, tile: i32, sub: u8) -> Option<bool> {
        let tile = u16::try_from(tile).ok()?;
        self.native_tmp_draw_heights
            .get(&tile)
            .map(|head| head.damaged_data(sub))
    }

    pub fn native_tmp_file_count(&self, tile: i32) -> Option<usize> {
        let tile = u16::try_from(tile).ok()?;
        self.native_tmp_draw_heights
            .get(&tile)
            .map(|head| head.total_file_count)
    }

    pub fn concrete_bridge_set_base(&self) -> i32 {
        self.bridge_set_start.map_or(-1, i32::from)
    }

    pub(crate) fn native_cell_is_concrete_bridge(&self, cell: NativeCellIdentity) -> bool {
        let base = self.concrete_bridge_set_base();
        let tile = self.native_cell_tile_index(cell);
        base != -1 && tile >= base && tile < base.wrapping_add(16)
    }

    pub(crate) fn wood_bridge_set_base(&self) -> i32 {
        self.wood_bridge_set_start.map_or(-1, i32::from)
    }

    pub(crate) fn high_bridge_rim_tiles(
        &self,
    ) -> Option<super::bridge_rim_tiles::HighBridgeRimTiles> {
        self.high_bridge_rim_tiles
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_set_high_bridge_rim_tiles(
        &mut self,
        tiles: super::bridge_rim_tiles::HighBridgeRimTiles,
    ) {
        self.high_bridge_rim_tiles = Some(tiles);
    }

    pub fn presentation_tile(&self, cell: &ResolvedTerrainCell) -> (u16, u8) {
        let positive_out_of_range = self.tile_registry_len.is_some_and(|len| {
            cell.final_tile_index >= 0
                && cell.final_tile_index != 0xFFFF
                && cell.final_tile_index as usize >= len
        });
        if cell.filled_clear || positive_out_of_range {
            return (self.clear_tile_id, 0);
        }
        presentation_tile_parts(
            cell.final_tile_index,
            cell.final_sub_tile,
            self.clear_tile_id,
        )
    }

    pub fn index(&self, rx: u16, ry: u16) -> Option<usize> {
        if rx < self.width && ry < self.height {
            let index = ry as usize * self.width as usize + rx as usize;
            self.is_allocated(index).then_some(index)
        } else {
            None
        }
    }

    pub fn cell(&self, rx: u16, ry: u16) -> Option<&ResolvedTerrainCell> {
        self.index(rx, ry).and_then(|i| self.cells.get(i))
    }

    pub fn radar_color_valid(&self, rx: u16, ry: u16) -> bool {
        self.index(rx, ry)
            .and_then(|index| self.radar_color_valid.get(index))
            .copied()
            .unwrap_or(false)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_set_radar_color_valid(&mut self, rx: u16, ry: u16, valid: bool) {
        if let Some(index) = self.index(rx, ry)
            && let Some(slot) = self.radar_color_valid.get_mut(index)
        {
            *slot = valid;
        }
    }

    pub fn cells(&self) -> &crate::util::synced::ChunkedVec<ResolvedTerrainCell> {
        self.cells.all()
    }

    fn cell_mut(&mut self, rx: u16, ry: u16) -> Option<&mut ResolvedTerrainCell> {
        let idx = self.index(rx, ry)?;
        self.mutation_epoch = self.mutation_epoch.wrapping_add(1);
        self.cells.get_mut(idx)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn cell_mut_for_test(&mut self, rx: u16, ry: u16) -> Option<&mut ResolvedTerrainCell> {
        self.level_span = LevelSpan::FULL;
        self.cell_mut(rx, ry)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn cells_mut_for_test(
        &mut self,
    ) -> &mut crate::util::synced::ChunkedVec<ResolvedTerrainCell> {
        self.level_span = LevelSpan::FULL;
        self.cells.all_mut()
    }

    fn set_cell_level(&mut self, index: usize, level: u8) {
        self.cells[index].level = level;
        self.level_span.widen(level);
    }

    pub fn level_span(&self) -> LevelSpan {
        debug_assert!(
            self.cells
                .iter()
                .all(|cell| self.level_span.contains(cell.level)),
            "a cell level was written past set_cell_level"
        );
        self.level_span
    }

    pub fn deformation_atlas_tiles(&self) -> Vec<u16> {
        self.deformation_catalog
            .as_ref()
            .map_or_else(Vec::new, deformation::DeformationCatalog::tile_ids)
    }

    pub fn mutation_epoch(&self) -> u64 {
        self.mutation_epoch
    }

    pub(crate) fn apply_dynamic_cell_state(
        &mut self,
        rx: u16,
        ry: u16,
        state: &DynamicTerrainCellState,
    ) -> bool {
        let Some(index) = self.index(rx, ry) else {
            return false;
        };

        let same_entry = self.cells[index].final_tile_index == state.final_tile_index
            && self.cells[index].final_sub_tile == state.final_sub_tile
            && self.cells[index].variant == state.variant;
        let before = (!same_entry && self.bridge_recalc_catalog.is_some())
            .then(|| self.cells[index].clone());
        state.apply(&mut self.cells[index]);
        self.set_cell_level(index, state.level);
        if let Some(base) = self.cells[index].retained_high_bridge_base_level() {
            self.level_span.widen(base);
        }
        if !same_entry {
            if let Some(before) = before {
                if let Err(error) = self.refresh_saved_cell_presentation(index) {

                    self.cells[index] = before;
                    log::error!("terrain snapshot presentation unavailable at {rx},{ry}: {error}");
                    return false;
                }
            } else {
                self.radar_color_valid[index] = true;
                self.damaged_radar_metadata[index] = None;
            }
        }
        true
    }

    pub fn iter(&self) -> impl Iterator<Item = &ResolvedTerrainCell> {
        self.cells
            .iter()
            .enumerate()
            .filter_map(|(index, cell)| self.is_allocated(index).then_some(cell))
    }

    pub(crate) fn is_allocated(&self, index: usize) -> bool {
        self.native_allocated
            .as_ref()
            .is_none_or(|mask| mask.get(index).copied().unwrap_or(false))
    }

    pub(crate) fn high_bridge_tile_offset(&self, cell: &ResolvedTerrainCell) -> Option<usize> {
        let tile_id = u16::try_from(cell.final_tile_index).ok()?;
        [self.bridge_set_start, self.wood_bridge_set_start]
            .into_iter()
            .flatten()
            .find_map(|start| {
                let offset = u32::from(tile_id).checked_sub(u32::from(start))?;
                (offset < 16).then_some(offset as usize)
            })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_set_high_bridge_set_starts(
        &mut self,
        bridge_set_start: Option<u16>,
        wood_bridge_set_start: Option<u16>,
    ) {
        self.bridge_set_start = bridge_set_start;
        self.wood_bridge_set_start = wood_bridge_set_start;
    }
}

impl crate::map::terrain::TacticalCellLookup for ResolvedTerrainGrid {
    fn max_cell_level(&self) -> i8 {
        self.level_span().max
    }

    fn min_cell_level(&self) -> i8 {
        self.level_span().min
    }

    fn cell_level(&self, rx: u16, ry: u16) -> Option<u8> {

        self.cell(rx, ry).map(|cell| cell.level)
    }

    fn corrected_bridge_base_level(&self, rx: u16, ry: u16) -> Option<u8> {
        self.corrected_high_bridge_base_level((rx, ry))
    }

    fn bridge_cell(&self, rx: u16, ry: u16) -> Option<crate::map::terrain::TacticalBridgeCell> {
        let facts = &self.cell(rx, ry)?.bridge_facts;

        Some(crate::map::terrain::TacticalBridgeCell {
            structural: facts.has_structural_bridge(),
            direction_zero: facts.has_flag(crate::map::bridge_facts::BRIDGE_FLAG_DIRECTION_ZERO),
        })
    }
}

#[cfg(any(test, feature = "test-support"))]
impl ResolvedTerrainCell {

    pub fn clear_for_test(rx: u16, ry: u16) -> Self {
        let speed_costs = SpeedCostProfile {
            wheel: Some(crate::util::native_x87::NativeF32Bits::ONE),
            winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
            ..Default::default()
        };
        Self {
            tileset_index: None,
            speed_costs,
            base_speed_costs: speed_costs,
            ..test_clear_cell(rx, ry)
        }
    }
}

#[cfg(all(test, tests_map))]
mod mutation_epoch_tests {
    use super::*;

    #[test]
    fn terrain_object_occupation_writer_moves_the_mutation_epoch() {
        let mut grid =
            ResolvedTerrainGrid::from_cells(1, 1, vec![ResolvedTerrainCell::clear_for_test(0, 0)]);
        let before = grid.mutation_epoch();
        grid.set_terrain_object_occupation((0, 0), Some(1));
        assert!(
            grid.mutation_epoch() > before,
            "occupation write must bump the epoch"
        );
        assert!(grid.cell(0, 0).unwrap().terrain_object_blocks);
        let marked = grid.mutation_epoch();
        grid.set_terrain_object_occupation((0, 0), None);
        assert!(
            grid.mutation_epoch() > marked,
            "occupation clear must bump the epoch"
        );

        let stable = grid.mutation_epoch();
        grid.set_terrain_object_occupation((5, 5), Some(1));
        assert_eq!(grid.mutation_epoch(), stable);
    }
}

#[cfg(all(test, tests_map))]
mod level_span_tests {
    use super::*;

    #[test]
    fn native_level_write_beyond_the_built_levels_widens_the_span() {
        let mut grid = test_grid(2, 1, |rx, ry| ResolvedTerrainCell {
            level: 2,
            ..test_flat_cell(rx, ry)
        });
        assert_eq!(grid.level_span(), LevelSpan { min: 0, max: 2 });
        let cell = grid.native_cell_identity((1, 0));
        grid.write_native_cell_level(cell, 9);
        assert_eq!(grid.level_span(), LevelSpan { min: 0, max: 9 });
        grid.write_native_cell_level(cell, 0xF8);
        assert_eq!(grid.level_span(), LevelSpan { min: -8, max: 9 });
    }
}
