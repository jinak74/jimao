use std::collections::{HashMap, HashSet};

use anyhow::Context;

use crate::assets::asset_manager::{AssetManager, PinnedNames};
use crate::assets::mix_hash::mix_hash;
use crate::assets::pal_file::Palette;
use crate::assets::tmp_file::TmpFile;
use crate::map::bridge_rim_tiles::HighBridgeRimTiles;
use crate::map::map_file::{MapError, MapFile};
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::object_image::ImageTheater;
use crate::rules::retail_sources::{RetailArchive, registered_retail, retail_archive};

pub use crate::rules::theater::{
    JIM_THEATER_KEYS, theater_extension, theater_ini_names, theater_names_and_extensions,
    theater_radar_brightness,
};
use crate::rules::theater::{THEATER_DEFS, TheaterDef, theater_def, theater_ini_name};

mod simulation_content;

pub const NO_TILE: i32 = -1;

#[derive(Debug, Clone, Copy, Hash, Eq, PartialEq)]
pub struct TileKey {
    pub tile_id: u16,
    pub sub_tile: u8,

    pub variant: u8,
}

pub struct TileImage {
    pub rgba: Vec<u8>,

    pub depth: Vec<u8>,
    pub width: u32,
    pub height: u32,

    pub offset_x: i32,

    pub offset_y: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TilesetBounds {
    pub start: u16,

    pub count: u16,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TheaterCliffRanges {
    pub cliff_set: Option<u16>,
    pub cliff_ramps: Option<u16>,
    pub water_cliffs: Option<u16>,
    pub destroyable_cliffs: Option<u16>,
    pub bridge_set: Option<u16>,
    pub wood_bridge_set: Option<u16>,
    pub water_caves: Option<u16>,
    pub waterfall_east: Option<u16>,
    pub waterfall_west: Option<u16>,
    pub waterfall_north: Option<u16>,
    pub waterfall_south: Option<u16>,
}

impl TheaterCliffRanges {
    pub fn is_special_terrain_tile(&self, tile_id: i32, sub_tile: u8) -> bool {
        if in_fixed_range(self.cliff_set, tile_id, 0x28) {
            return true;
        }

        if let Some(special) = self.classify_waterfall(tile_id, i32::from(sub_tile), true) {
            return special;
        }
        in_fixed_range(self.cliff_ramps, tile_id, 0x14)
            || in_fixed_range(self.water_caves, tile_id, 4)
            || in_fixed_range(self.bridge_set, tile_id, 0x10)
            || in_fixed_range(self.wood_bridge_set, tile_id, 0x10)
            || in_fixed_range(self.destroyable_cliffs, tile_id, 2)
            || in_fixed_range(self.water_cliffs, tile_id, 0x1c)
    }

    pub fn is_on_bridge_ramp_tile(&self, tile_id: i32, sub_tile: i32) -> bool {
        let cliff_base = self.cliff_set.map_or(-1, i32::from);
        if in_signed_tile_window(cliff_base, tile_id, 0x28) {
            return true;
        }
        if let Some(special) = self.classify_waterfall(tile_id, sub_tile, false) {
            return special;
        }
        in_signed_tile_window(self.cliff_ramps.map_or(-1, i32::from), tile_id, 0x14)
    }

    pub fn waterfall_bases(&self) -> [i32; 4] {
        [
            self.waterfall_north,
            self.waterfall_east,
            self.waterfall_south,
            self.waterfall_west,
        ]
        .map(|base| base.map_or(-1, i32::from))
    }

    fn classify_waterfall(&self, tile_id: i32, sub_tile: i32, skip_absent: bool) -> Option<bool> {
        for (base, ordinary) in [
            (self.waterfall_east, [0, 4]),
            (self.waterfall_west, [1, 3]),
            (self.waterfall_south, [0, 1]),
            (self.waterfall_north, [2, 3]),
        ] {
            if skip_absent && base.is_none() {
                continue;
            }
            let base = base.map_or(-1, i32::from);
            if in_signed_tile_window(base, tile_id, 4) {
                return Some(
                    (tile_id != base && tile_id != base.wrapping_add(3))
                        || !ordinary.contains(&sub_tile),
                );
            }
        }
        None
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RmgTileKeys {
    pub clear_tile: Option<u16>,
    pub ramp_base: Option<u16>,
    pub ramp_smooth: Option<u16>,

    pub slope_set_pieces: Option<u16>,
    pub rough_tile: Option<u16>,
    pub sand_tile: Option<u16>,
    pub green_tile: Option<u16>,
    pub clear_to_rough_lat: Option<u16>,
    pub clear_to_sand_lat: Option<u16>,
    pub clear_to_green_lat: Option<u16>,
    pub clear_to_pave_lat: Option<u16>,
    pub pave_tile: Option<u16>,
    pub water_set: Option<u16>,
    pub shore_pieces: Option<u16>,
    pub water_bridge: Option<u16>,
    pub misc_pave_tile: Option<u16>,
    pub paved_roads: Option<u16>,
    pub paved_road_ends: Option<u16>,
    pub medians: Option<u16>,
}

fn in_fixed_range(start: Option<u16>, tile_id: i32, len: i32) -> bool {
    let Some(start) = start else {
        return false;
    };
    in_signed_tile_window(i32::from(start), tile_id, len)
}

fn in_signed_tile_window(start: i32, tile_id: i32, len: i32) -> bool {
    tile_id >= start && tile_id < start.wrapping_add(len)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TileAnimAttachment {
    pub anim_name: String,

    pub x_offset: i32,

    pub y_offset: i32,

    pub attaches_to: i32,

    pub z_adjust: i32,
}

pub const TILE_ANIM_NO_SUBTILE: i32 = -1;

const TILE_ANIM_DEFAULT_OFFSET: i32 = 0;
const TILE_ANIM_DEFAULT_Z_ADJUST: i32 = 0;

pub struct TilesetLookup {
    entries: Vec<Option<String>>,

    variant_filenames: Vec<Vec<String>>,

    picture_stems: Vec<Option<String>>,

    tileset_bounds: Vec<TilesetBounds>,

    set_names: Vec<String>,

    morphable_flags: Vec<bool>,

    allow_tiberium_flags: Vec<bool>,

    allow_burrowing_flags: Vec<bool>,

    shadow_caster_flags: Vec<bool>,

    tile_anims: Vec<Option<TileAnimAttachment>>,

    legacy_tile_index_exceptions: Vec<LegacyTileIndexException>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LegacyTileIndexException {
    legacy_boundary: i32,
    delta: i32,
}

const MAX_USABLE_TILE_SLOTS: usize = u16::MAX as usize;
const MAX_TILESET_ORDINAL: u32 = u16::MAX as u32;

impl TilesetLookup {
    pub fn filename(&self, tile_index: i32) -> Option<&str> {
        if tile_index < 0 {
            return None;
        }
        self.entries
            .get(tile_index as usize)
            .and_then(|opt| opt.as_deref())
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn bounds(&self) -> &[TilesetBounds] {
        &self.tileset_bounds
    }

    pub fn tileset_index(&self, tile_id: u16) -> Option<u16> {
        let bounds = &self.tileset_bounds;
        let next = bounds.partition_point(|bound| bound.start <= tile_id);
        let index = next.checked_sub(1)?;
        let bound = bounds[index];
        let end = u32::from(bound.start) + u32::from(bound.count);
        (u32::from(tile_id) < end).then_some(index as u16)
    }

    pub fn set_name(&self, tileset_idx: u16) -> Option<&str> {
        self.set_names.get(tileset_idx as usize).map(|s| s.as_str())
    }

    pub fn variant_count(&self, tile_id: u16) -> u8 {
        self.variant_filenames
            .get(tile_id as usize)
            .map(|v| v.len() as u8)
            .unwrap_or(0)
    }

    pub fn total_file_count(&self, tile_id: u16) -> u8 {
        self.filename(i32::from(tile_id))
            .map(|_| self.variant_count(tile_id).saturating_add(1))
            .unwrap_or(0)
    }

    pub fn variant_filenames(&self, tile_id: u16) -> &[String] {
        self.variant_filenames
            .get(tile_id as usize)
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }

    pub fn picture_filename(&self, tile_id: u16, variant: u8) -> Option<String> {
        let stem = self.picture_stems.get(usize::from(tile_id))?.as_deref()?;
        Some(match variant {
            0 => format!("{stem}.png"),
            v => format!("{stem}{}.png", char::from(b'a' + (v - 1).min(25))),
        })
    }

    pub fn filename_for_variant(&self, tile_id: u16, variant: u8) -> Option<&str> {
        if variant == 0 {
            self.filename(i32::from(tile_id))
        } else {
            self.variant_filenames(tile_id)
                .get(usize::from(variant - 1))
                .map(String::as_str)
        }
    }

    pub fn is_morphable(&self, tile_id: u16) -> bool {
        let idx: u16 = match self.tileset_index(tile_id) {
            Some(i) => i,
            None => return false,
        };
        self.morphable_flags
            .get(idx as usize)
            .copied()
            .unwrap_or(false)
    }

    pub fn tile_anim(&self, tile_id: u16) -> Option<&TileAnimAttachment> {
        self.tile_anims.get(tile_id as usize)?.as_ref()
    }

    pub fn allows_tiberium(&self, tile_id: u16) -> bool {
        let idx: u16 = match self.tileset_index(tile_id) {
            Some(i) => i,
            None => return false,
        };
        self.allow_tiberium_flags
            .get(idx as usize)
            .copied()
            .unwrap_or(false)
    }

    pub fn allows_burrowing(&self, tile_id: u16) -> bool {
        self.tileset_index(tile_id)
            .and_then(|index| self.allow_burrowing_flags.get(usize::from(index)))
            .copied()
            .unwrap_or(true)
    }

    pub fn casts_tile_shadow(&self, tile_id: u16) -> bool {
        self.tileset_index(tile_id)
            .and_then(|idx| self.shadow_caster_flags.get(usize::from(idx)))
            .copied()
            .unwrap_or(false)
    }

    pub fn translate_legacy_map_tile_index(&self, raw: i32) -> i32 {
        if raw == i32::from(u16::MAX) {
            return raw;
        }
        let mut result = raw;
        for entry in &self.legacy_tile_index_exceptions {
            if entry.legacy_boundary > raw {
                break;
            }
            result = result.wrapping_add(entry.delta);
        }
        result
    }
}

fn checked_tileset_ordinal(ordinal: u32) -> Result<u16, MapError> {
    u16::try_from(ordinal).map_err(|_| MapError::TilesetOrdinalOverflow {
        ordinal,
        maximum: MAX_TILESET_ORDINAL,
    })
}

fn tileset_section_key(ordinal: u32, buf: &mut [u8; 24]) -> &str {
    const PREFIX: &[u8] = b"TileSet";
    buf[..PREFIX.len()].copy_from_slice(PREFIX);
    let mut digits = [0u8; 10];
    let mut value = ordinal;
    let mut count = 0usize;
    loop {
        digits[count] = b'0' + (value % 10) as u8;
        count += 1;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    let width = count.max(4);
    let mut len = PREFIX.len();
    for _ in count..width {
        buf[len] = b'0';
        len += 1;
    }
    for index in (0..count).rev() {
        buf[len] = digits[index];
        len += 1;
    }
    match std::str::from_utf8(&buf[..len]) {
        Ok(name) => name,
        Err(_) => "TileSet0000",
    }
}

fn read_tileset_row(ini: &IniFile, ordinal: u32) -> Result<Option<(&IniSection, i32)>, MapError> {
    let mut key = [0u8; 24];
    let key = tileset_section_key(ordinal, &mut key);
    let Some(section) = ini.section(key) else {
        return Ok(None);
    };
    let tiles_in_set = section.read_int("TilesInSet", -1);
    if tiles_in_set == -1 {
        return Ok(None);
    }
    checked_tileset_ordinal(ordinal)?;
    Ok(Some((section, tiles_in_set)))
}

#[cfg(any(test, feature = "test-support"))]
pub fn parse_tileset_ini(ini_data: &[u8], extension: &str) -> Result<TilesetLookup, MapError> {
    let ini = IniFile::from_bytes(ini_data).map_err(MapError::Ini)?;
    parse_tileset_sections(&ini, extension)
}

fn parse_tileset_sections(ini: &IniFile, extension: &str) -> Result<TilesetLookup, MapError> {
    let mut entries: Vec<Option<String>> = Vec::new();
    let mut variant_filenames: Vec<Vec<String>> = Vec::new();
    let mut picture_stems: Vec<Option<String>> = Vec::new();
    let mut tileset_bounds: Vec<TilesetBounds> = Vec::new();
    let mut set_names: Vec<String> = Vec::new();
    let mut morphable_flags: Vec<bool> = Vec::new();
    let mut allow_tiberium_flags: Vec<bool> = Vec::new();
    let mut allow_burrowing_flags: Vec<bool> = Vec::new();
    let mut shadow_caster_flags: Vec<bool> = Vec::new();
    let mut tile_anims: Vec<Option<TileAnimAttachment>> = Vec::new();
    let mut legacy_tile_index_exceptions = Vec::new();
    let mut actual_cursor = 0i32;
    let mut legacy_cursor = 0i32;

    let mut idx = 0u32;
    while let Some((section, tiles_in_set)) = read_tileset_row(ini, idx)? {
        let filename: &str = section.read_name("FileName", 0x40).unwrap_or("");
        let set_name: &str = section.read_name("SetName", 0x40).unwrap_or("No Name");

        let picture_name = section.read_name("PictureFileName", 0x40);
        let last_tiles_in_set = section.read_int("LastTilesInSet", -1);
        if last_tiles_in_set != -1 && last_tiles_in_set != tiles_in_set {
            let boundary = legacy_cursor.wrapping_add(last_tiles_in_set);
            legacy_tile_index_exceptions.push(LegacyTileIndexException {
                legacy_boundary: boundary,
                delta: tiles_in_set.wrapping_sub(last_tiles_in_set),
            });
            legacy_cursor = boundary;
        } else {
            legacy_cursor = legacy_cursor.wrapping_add(tiles_in_set);
        }

        let represented_count = usize::try_from(tiles_in_set).unwrap_or(0);
        let attempted_slots = entries.len().saturating_add(represented_count);
        if attempted_slots > MAX_USABLE_TILE_SLOTS {
            return Err(MapError::TilesetRegistryTooLarge {
                attempted: attempted_slots,
                maximum: MAX_USABLE_TILE_SLOTS,
            });
        }
        let tiles_in_set = u16::try_from(represented_count)
            .expect("registry limit proves each represented count fits u16");

        let start = u16::try_from(actual_cursor)
            .expect("safe registry domain proves the native actual cursor fits u16");
        debug_assert_eq!(usize::from(start), entries.len());
        tileset_bounds.push(TilesetBounds {
            start,
            count: tiles_in_set,
        });
        set_names.push(set_name.to_string());
        let morphable: bool = section.read_bool("Morphable", false);
        morphable_flags.push(morphable);
        let allow_tiberium: bool = section.read_bool("AllowTiberium", false);
        allow_tiberium_flags.push(allow_tiberium);

        allow_burrowing_flags.push(section.read_bool("AllowBurrowing", true));

        shadow_caster_flags.push(
            section.read_bool("ShadowCaster", false) && section.read_int("ShadowTiles", 0) != 0,
        );

        log::debug!(
            "  TileSet{:04} TilesInSet={} start={} file={} name={}",
            idx,
            tiles_in_set,
            start,
            filename,
            set_name
        );

        let anim_section: Option<&IniSection> = if set_name.is_empty() {
            None
        } else {
            ini.section(set_name)
        };

        if filename.is_empty() {
            for _ in 0..usize::from(tiles_in_set) {
                entries.push(None);
                variant_filenames.push(Vec::new());
                picture_stems.push(None);
                tile_anims.push(None);
            }
        } else {
            for i in 1..=u32::from(tiles_in_set) {
                let main_name = format!("{}{:02}.{}", filename, i, extension);
                entries.push(Some(main_name));
                variant_filenames.push(Vec::new());
                picture_stems.push(picture_name.map(|name| format!("{name}{i:02}")));
                tile_anims.push(anim_section.and_then(|section| parse_tile_anim(section, i)));
            }
        }
        actual_cursor = actual_cursor.wrapping_add(i32::from(tiles_in_set));
        idx = idx.checked_add(1).ok_or(MapError::TilesetOrdinalOverflow {
            ordinal: u32::MAX,
            maximum: MAX_TILESET_ORDINAL,
        })?;
    }

    Ok(TilesetLookup {
        entries,
        variant_filenames,
        picture_stems,
        tileset_bounds,
        set_names,
        morphable_flags,
        allow_tiberium_flags,
        allow_burrowing_flags,
        shadow_caster_flags,
        tile_anims,
        legacy_tile_index_exceptions,
    })
}

fn parse_tile_anim(section: &IniSection, tile_ordinal: u32) -> Option<TileAnimAttachment> {
    let anim_name = section
        .read_name(&format!("Tile{:02}Anim", tile_ordinal), 0x80)
        .filter(|name| !crate::rules::ini_parser::is_native_none_type_name(name))?;
    Some(TileAnimAttachment {
        anim_name: anim_name.to_string(),
        x_offset: section.read_int(
            &format!("Tile{:02}XOffset", tile_ordinal),
            TILE_ANIM_DEFAULT_OFFSET,
        ),
        y_offset: section.read_int(
            &format!("Tile{:02}YOffset", tile_ordinal),
            TILE_ANIM_DEFAULT_OFFSET,
        ),
        attaches_to: section.read_int(
            &format!("Tile{:02}AttachesTo", tile_ordinal),
            TILE_ANIM_NO_SUBTILE,
        ),
        z_adjust: section.read_int(
            &format!("Tile{:02}ZAdjust", tile_ordinal),
            TILE_ANIM_DEFAULT_Z_ADJUST,
        ),
    })
}

pub struct TheaterData {
    pub lookup: TilesetLookup,

    pub iso_palette: Palette,

    pub unit_palette: Palette,

    pub tiberium_palette: Palette,

    pub extension: &'static str,

    pub ini_data: Vec<u8>,

    pub bridge_set: Option<u16>,

    pub wood_bridge_set: Option<u16>,

    pub slope_set_pieces: Option<u16>,

    pub high_bridge_rim_tiles: HighBridgeRimTiles,

    #[cfg(any(test, feature = "test-support"))]
    pub tunnels: Option<u16>,

    #[cfg(any(test, feature = "test-support"))]
    pub track_tunnels: Option<u16>,

    #[cfg(any(test, feature = "test-support"))]
    pub dirt_tunnels: Option<u16>,

    #[cfg(any(test, feature = "test-support"))]
    pub dirt_track_tunnels: Option<u16>,

    pub automatic_tube_bases: [i32; 4],

    pub cliff_ranges: TheaterCliffRanges,

    pub rmg_tiles: RmgTileKeys,

    pub ice_sets: Option<[u16; 3]>,
    pub(crate) terrain_files: TerrainFiles,
}

impl TheaterData {
    pub fn uses_bundled_ice(&self) -> bool {
        self.terrain_files == TerrainFiles::BundledIce
    }

    pub fn bridge_middles(&self) -> [Option<u16>; 2] {
        self.high_bridge_rim_tiles
            .middle
            .map(|key| u16::try_from(key).ok())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BridgeMiddleTiles {
    pub tile_ids: Vec<u16>,
}

impl BridgeMiddleTiles {
    pub fn from_theater(td: &TheaterData) -> Option<Self> {
        let [middle_1, middle_2] = td.bridge_middles();
        let keys = [middle_1?, middle_2?];
        let max_tile = td.lookup.len() as u32;
        let mut tile_ids = Vec::with_capacity(max_tile as usize);
        for set in [td.bridge_set, td.wood_bridge_set].into_iter().flatten() {
            let Some(start) = td.lookup.bounds().get(usize::from(set)).map(|b| b.start) else {
                continue;
            };
            for key in keys.into_iter().filter(|&key| key >= 1) {
                for variant in 0..=4 {
                    let tile = u32::from(start) + u32::from(key) - 1 + variant;
                    if tile < max_tile && !tile_ids.contains(&(tile as u16)) {
                        tile_ids.push(tile as u16);
                    }
                }
            }
        }
        (!tile_ids.is_empty()).then_some(Self { tile_ids })
    }
}

pub struct ChangedTiles {
    pub files: Vec<String>,

    pub digest: Option<String>,
}

pub fn changed_tiles(asset_manager: &AssetManager) -> ChangedTiles {
    use crate::rules::retail_sources::{game_folder_file, shipped_source};
    let registered = registered_retail(asset_manager);

    let mut registered_index = HashMap::new();
    for (position, (_, _, archive)) in registered.iter().enumerate() {
        for entry in archive.entries() {
            registered_index.entry(entry.id).or_insert(position);
        }
    }
    let mut files = Vec::new();
    let mut seen_files = HashSet::new();
    let mut digest: Option<crate::util::sha256::Sha256> = None;
    for (_, def) in THEATER_DEFS {
        let Some(lookup) = asset_manager
            .installed_file(&theater_ini_name(asset_manager, def.control_name))
            .and_then(|(_, bytes)| IniFile::from_bytes(bytes).ok())
            .and_then(|ini| parse_tileset_sections(&ini, def.extension).ok())
        else {
            continue;
        };
        let theater = asset_manager.theater_archives_unmounted(def.mix_archives);
        let theater_retail = unmounted_retail(asset_manager, &theater);
        let read = |name: &str| asset_manager.resolve_ref_with_unmounted(name, &theater);
        let read_retail = |name: &str| {
            let id = mix_hash(name);
            let (_, replaces, archive) = match registered_index.get(&id) {
                Some(&position) => &registered[position],
                None => theater_retail
                    .iter()
                    .find(|(_, _, archive)| archive.contains_id(id))?,
            };
            archive.get_by_id(id).map(|bytes| (*replaces, bytes))
        };
        for pristine in lookup.entries.iter().flatten() {
            let used = tile_files(pristine, |name| read(name).is_some());
            let original = tile_files(pristine, |name| read_retail(name).is_some());
            for index in 0..used.len().max(original.len()) {
                let Some(name) = used.get(index).or(original.get(index)) else {
                    continue;
                };
                let found = used.get(index).and_then(|name| read(name));
                let retail_found = original.get(index).and_then(|name| read_retail(name));

                let same = match (found, retail_found) {
                    (Some((_, bytes)), Some((_, retail))) => {
                        std::ptr::eq(bytes, retail) || bytes == retail
                    }
                    (found, retail) => found.is_none() && retail.is_none(),
                };
                if same {
                    continue;
                }

                let file = match found {
                    Some((source, _)) if !shipped_source(source) => Some(game_folder_file(source)),
                    _ => retail_found
                        .and_then(|(replaces, _)| replaces)
                        .map(game_folder_file),
                };
                let file = file.unwrap_or_else(|| name.clone());
                if !seen_files.contains(&file) {
                    seen_files.insert(file.clone());
                    files.push(file);
                }
                let hash = digest.get_or_insert_with(|| {
                    let mut hash = crate::util::sha256::Sha256::new();
                    hash.update(b"JIMAO theater tiles v1\0");
                    hash
                });
                hash.update(name.as_bytes());
                hash.update(&[0]);
                match found {
                    Some((_, bytes)) => {
                        hash.update(&[1]);
                        hash.update(&(bytes.len() as u64).to_le_bytes());
                        hash.update(bytes);
                    }
                    None => hash.update(&[0]),
                }
            }
        }
    }
    ChangedTiles {
        files,
        digest: digest.map(|hash| crate::util::sha256::digest_hex(hash.finalize())),
    }
}

fn unmounted_retail<'a>(
    asset_manager: &'a AssetManager,
    unmounted: &'a [crate::assets::asset_manager::UnmountedArchive<'a>],
) -> Vec<RetailArchive<'a>> {
    unmounted
        .iter()
        .filter_map(|unmounted| {
            let (replaces, retail) = retail_archive(
                asset_manager,
                &unmounted.source,
                unmounted.archive.as_deref(),
            )?;
            Some((unmounted.source.as_str(), replaces, retail))
        })
        .collect()
}

fn tile_files(pristine: &str, mut exists: impl FnMut(&str) -> bool) -> Vec<String> {
    let variants = contiguous_variant_filenames(pristine, &mut exists);
    if variants.is_empty() && !exists(pristine) {
        return Vec::new();
    }
    std::iter::once(pristine.to_owned())
        .chain(variants)
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerrainFiles {
    GameFolder,

    Original,

    BundledIce,
}

impl TerrainFiles {
    fn ini_name(self, assets: &AssetManager, def: &TheaterDef) -> String {
        if self == Self::BundledIce {
            "snowmd.ini".to_owned()
        } else {
            theater_ini_name(assets, def.control_name)
        }
    }
}

pub fn network_terrain_files(asset_manager: &AssetManager, network: bool) -> TerrainFiles {
    if network && !asset_manager.mod_selected() {
        TerrainFiles::Original
    } else {
        TerrainFiles::GameFolder
    }
}

pub fn load_theater_for_play(
    asset_manager: &mut AssetManager,
    theater_name: &str,
    network: bool,
) -> Option<TheaterData> {
    if network_terrain_files(asset_manager, network) == TerrainFiles::Original
        && let Ok(theater) = load_theater_with(asset_manager, theater_name, TerrainFiles::Original)
    {
        return Some(theater);
    }
    load_theater(asset_manager, theater_name)
}

pub fn map_requests_bundled_ice(theater_name: &str, ini: &IniFile) -> bool {
    ImageTheater::from_name(theater_name) == ImageTheater::Snow
        && ini.section_or_empty("Map").read_bool("JimIce", false)
}

pub fn load_scenario_theater(
    asset_manager: &mut AssetManager,
    theater_name: &str,
    map_ini: &IniFile,
    network: bool,
) -> anyhow::Result<Option<TheaterData>> {
    let enabled = map_requests_bundled_ice(theater_name, map_ini);
    load_theater_with_bundled_ice(asset_manager, theater_name, enabled, network)
}

pub fn load_match_theater(
    asset_manager: &mut AssetManager,
    map: &MapFile,
    network: bool,
) -> anyhow::Result<Option<TheaterData>> {
    let theater_name = &map.header.theater;
    let Some(loaded) = load_scenario_theater(asset_manager, theater_name, &map.ini, network)?
    else {
        return Ok(None);
    };
    if loaded.uses_bundled_ice() || !asset_manager.names_pinned() {
        return Ok(Some(loaded));
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let tile_exists = |name: &str| asset_manager.get_ref(name).is_some();
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let tile_exists = |name: &str| asset_manager.get_shared(name).is_some();
    if crate::map::resolved_terrain::map_tiles_exist(map, &loaded.lookup, tile_exists) {
        log::info!("Network match terrain: the original game's files");
        return Ok(Some(loaded));
    }

    log::info!(
        "Network match terrain: the game folder's files; the map names a tile the original game lacks"
    );
    Ok(load_theater(asset_manager, theater_name))
}

pub fn load_theater_with_bundled_ice(
    asset_manager: &mut AssetManager,
    theater_name: &str,
    enabled: bool,
    network: bool,
) -> anyhow::Result<Option<TheaterData>> {
    if enabled && ImageTheater::from_name(theater_name) == ImageTheater::Snow {
        load_theater_with(asset_manager, theater_name, TerrainFiles::BundledIce).map(Some)
    } else {
        Ok(load_theater_for_play(asset_manager, theater_name, network))
    }
}

pub fn load_theater(asset_manager: &mut AssetManager, theater_name: &str) -> Option<TheaterData> {
    load_theater_with(asset_manager, theater_name, TerrainFiles::GameFolder)
        .inspect_err(|error| log::warn!("Theater {theater_name}: {error:#}"))
        .ok()
}

pub fn load_theater_with(
    asset_manager: &mut AssetManager,
    theater_name: &str,
    files: TerrainFiles,
) -> anyhow::Result<TheaterData> {
    asset_manager.pin_names(None);
    let def =
        theater_def(theater_name).with_context(|| format!("Unknown map theater {theater_name}"))?;
    asset_manager
        .activate_theater_archives(theater_name, def.mix_archives)
        .with_context(|| format!("Could not open the {theater_name} terrain archives"))?;
    let ini_name = files.ini_name(asset_manager, def);
    let pinned_table = if files == TerrainFiles::GameFolder {
        None
    } else {
        let (pinned, ini, lookup) = original_terrain_names(asset_manager, def, files, &ini_name)?;
        asset_manager.pin_names(Some(pinned));
        Some((ini, lookup))
    };

    let selected = asset_manager.ini_roots().theater_ini(def.control_name);
    if files != TerrainFiles::BundledIce && ini_name != selected {
        log::warn!("Theater {theater_name}: INI '{selected}' not found; reading '{ini_name}'");
    }
    let (ini_data, ini_source) = asset_manager
        .get_with_source(&ini_name)
        .with_context(|| format!("Could not find {ini_name} for the {theater_name} theater"))?;
    log::info!(
        "Theater {}: INI '{}' from {}",
        theater_name,
        ini_name,
        ini_source
    );

    let (ini, mut lookup) = if let Some(table) = pinned_table {
        table
    } else {
        let ini = IniFile::from_bytes(&ini_data)?;
        let lookup = parse_tileset_sections(&ini, def.extension)?;
        (ini, lookup)
    };

    for (idx, (bounds, name)) in lookup
        .tileset_bounds
        .iter()
        .zip(lookup.set_names.iter())
        .enumerate()
        .take(15)
    {
        let fname = lookup
            .filename(i32::from(bounds.start))
            .unwrap_or("(blank)");
        log::info!(
            "  TileSet{:04}: start={:4}, count={:3}, name={:20} file={}",
            idx,
            bounds.start,
            bounds.count,
            name,
            fname,
        );
    }
    log::info!(
        "  ... {} total tilesets, {} total tile_id slots",
        lookup.tileset_bounds.len(),
        lookup.len()
    );
    resolve_contiguous_variant_chains(&mut lookup, asset_manager);
    log::info!(
        "Theater {}: loaded {} from INI '{}' ({} tile_id slots, {} tilesets)",
        theater_name,
        def.extension,
        ini_name,
        lookup.len(),
        lookup.bounds().len()
    );

    let (unit_palette, iso_palette) =
        load_theater_unit_and_iso_palettes(asset_manager, theater_name)
            .with_context(|| format!("Could not find the {theater_name} theater palettes. Check your game data folder in Options and try again."))?;
    let tiberium_palette = load_exact_palette(
        asset_manager,
        def.theater_palette_name,
        theater_name,
        "theater",
    )
    .unwrap_or_else(native_missing_theater_palette);

    let general = ini.section("General");
    let mut bridge_set = read_general_u16(general, "BridgeSet");
    let mut wood_bridge_set = read_general_u16(general, "WoodBridgeSet");
    let slope_set_pieces = read_general_u16(general, "SlopeSetPieces");
    let tunnels = read_general_u16(general, "Tunnels");
    let track_tunnels = read_general_u16(general, "TrackTunnels");
    let dirt_tunnels = read_general_u16(general, "DirtTunnels");
    let dirt_track_tunnels = read_general_u16(general, "DirtTrackTunnels");
    let automatic_tube_bases =
        [tunnels, track_tunnels, dirt_tunnels, dirt_track_tunnels].map(|ordinal| {
            ordinal
                .and_then(|ordinal| lookup.bounds().get(ordinal as usize))
                .map_or(-1, |bounds| i32::from(bounds.start))
        });
    let mut cliff_ranges = resolve_cliff_ranges(&lookup, general, bridge_set, wood_bridge_set);
    let mut rmg_tiles = resolve_rmg_tile_keys(&lookup, general, slope_set_pieces);
    apply_lunar_global_zeroing(
        theater_name,
        &mut bridge_set,
        &mut wood_bridge_set,
        &mut cliff_ranges,
        &mut rmg_tiles,
    );
    let ice_sets = resolve_ice_sets(theater_name, &lookup, general);

    if files == TerrainFiles::BundledIce && ice_sets != Some([4096, 4160, 4224]) {
        anyhow::bail!(
            "This map needs the original Yuri’s Revenge snow terrain. Check your game data folder in Options and try again."
        );
    }
    let high_bridge_rim_tiles = HighBridgeRimTiles::read(
        bridge_set
            .and_then(|set| lookup.bounds().get(usize::from(set)))
            .map_or(-1, |bounds| i32::from(bounds.start)),
        general,
    );
    let theater = TheaterData {
        lookup,
        iso_palette,
        unit_palette,
        tiberium_palette,
        extension: def.extension,
        ini_data,
        bridge_set,
        wood_bridge_set,
        slope_set_pieces,
        high_bridge_rim_tiles,
        #[cfg(any(test, feature = "test-support"))]
        tunnels,
        #[cfg(any(test, feature = "test-support"))]
        track_tunnels,
        #[cfg(any(test, feature = "test-support"))]
        dirt_tunnels,
        #[cfg(any(test, feature = "test-support"))]
        dirt_track_tunnels,
        automatic_tube_bases,
        cliff_ranges,
        rmg_tiles,
        ice_sets,
        terrain_files: files,
    };
    let [bridge_middle_1, bridge_middle_2] = theater.bridge_middles();
    if bridge_set.is_some() || wood_bridge_set.is_some() {
        log::info!(
            "Theater {}: BridgeSet={:?}, WoodBridgeSet={:?}, BridgeMiddle={:?}/{:?}, Tunnels={:?}/{:?}/{:?}/{:?}",
            theater_name,
            bridge_set,
            wood_bridge_set,
            bridge_middle_1,
            bridge_middle_2,
            tunnels,
            track_tunnels,
            dirt_tunnels,
            dirt_track_tunnels,
        );
    }

    if bridge_set.is_some() && (bridge_middle_1.is_none() || bridge_middle_2.is_none()) {
        log::info!(
            "Theater {}: BridgeSet present but BridgeMiddle{} missing — bridgehead anchor damage visuals disabled",
            theater_name,
            match (bridge_middle_1, bridge_middle_2) {
                (None, None) => "1+2",
                (None, _) => "1",
                _ => "2",
            },
        );
    }

    Ok(theater)
}

fn original_terrain_names(
    asset_manager: &AssetManager,
    def: &TheaterDef,
    files: TerrainFiles,
    ini_name: &str,
) -> anyhow::Result<(PinnedNames, IniFile, TilesetLookup)> {
    let unmounted = asset_manager.theater_archives_unmounted(def.mix_archives);
    let mut archives = registered_retail(asset_manager);
    archives.extend(unmounted_retail(asset_manager, &unmounted));
    let ini_id = mix_hash(ini_name);
    let bytes = archives
        .iter()
        .find(|(_, _, archive)| archive.contains_id(ini_id))
        .and_then(|(_, _, archive)| archive.get_by_id(ini_id))
        .with_context(|| format!("Could not find retail {ini_name}. Check your game data folder in Options and try again."))?;
    let mut ini = IniFile::from_bytes(bytes)?;
    if files == TerrainFiles::BundledIce {
        let (mix, definitions) = crate::assets::ice_pack::load().context(
            "This map needs JIM’s ice tiles. Reinstall JIMAO to restore its Terrain folder.",
        )?;
        let ice = crate::assets::mix_archive::MixArchive::from_bytes(mix)?;
        ini.merge(&IniFile::from_bytes(&definitions)?);
        archives.insert(0, ("jim_ice.mix", None, std::borrow::Cow::Owned(ice)));
    }
    let lookup = parse_tileset_sections(&ini, def.extension)?;
    let mut names = vec![ini_name.to_owned(), def.iso_palette_name.to_owned()];
    for pristine in lookup.entries.iter().flatten() {
        names.push(pristine.clone());
        if let Some((stem, extension)) = pristine.rsplit_once('.') {
            names
                .extend((0..MAX_VARIANT_SUFFIXES).map(|offset| {
                    format!("{stem}{}.{extension}", char::from(b'a' + offset as u8))
                }));
        }
    }
    let pinned = PinnedNames::new(
        names.iter().map(String::as_str),
        archives
            .into_iter()
            .map(|(source, _, archive)| (source.to_owned(), archive)),
    );
    Ok((pinned, ini, lookup))
}

#[cfg(any(test, feature = "test-support"))]
pub fn terrain_test_install(
    label: &str,
) -> crate::assets::asset_manager::test_support::TestDirectory {
    use crate::map::source::test_support::make_new_format_mix_bytes;
    let dir = crate::assets::asset_manager::test_support::audio_test_install(label);
    let local = make_new_format_mix_bytes(&[(
        "snowmd.ini",
        b"[TileSet0000]\nFileName=clear\nTilesInSet=2\n",
    )]);
    let tiles = make_new_format_mix_bytes(&[
        ("clear01.sno", b"tile"),
        ("clear01a.sno", b"next"),
        ("isosno.pal", &[0; 768]),
    ]);
    std::fs::remove_file(dir.path().join("localmd.mix")).unwrap();
    let pack = make_new_format_mix_bytes(&[
        (
            "snowmd.ini",
            b"[TileSet0000]\nFileName=clear\nTilesInSet=2\nMorphable=yes\n",
        ),
        ("clear01.sno", b"changed"),
        ("clear02.sno", b"added"),
    ]);
    let files: [(&str, &[u8]); 4] = [
        (
            "ra2md.mix",
            &make_new_format_mix_bytes(&[("localmd.mix", &local), ("isosnomd.mix", &tiles)]),
        ),
        ("expandmd06.mix", &pack),
        ("clear01b.sno", b"added"),
        ("unitsno.pal", &[0; 768]),
    ];
    for (name, bytes) in files {
        std::fs::write(dir.path().join(name), bytes).unwrap();
    }
    dir
}

const MAX_VARIANT_SUFFIXES: usize = 26;

fn contiguous_variant_filenames(
    pristine: &str,
    mut exists: impl FnMut(&str) -> bool,
) -> Vec<String> {
    if !exists(pristine) {
        return Vec::new();
    }
    let Some((stem, extension)) = pristine.rsplit_once('.') else {
        return Vec::new();
    };
    let mut siblings = Vec::with_capacity(MAX_VARIANT_SUFFIXES);
    for suffix_offset in 0..MAX_VARIANT_SUFFIXES {
        let suffix = char::from(b'a' + suffix_offset as u8);
        let candidate = format!("{stem}{suffix}.{extension}");
        if !exists(&candidate) {
            break;
        }
        siblings.push(candidate);
    }
    siblings
}

fn resolve_contiguous_variant_chains(lookup: &mut TilesetLookup, asset_manager: &AssetManager) {
    let mut sibling_files = 0usize;
    let mut groups = 0usize;
    let mut max_total_files = 1usize;
    for (pristine, siblings) in lookup
        .entries
        .iter()
        .zip(lookup.variant_filenames.iter_mut())
    {
        let Some(pristine) = pristine.as_deref() else {
            continue;
        };
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        {
            *siblings = contiguous_variant_filenames(pristine, |candidate| {
                asset_manager.get_ref(candidate).is_some()
            });
        }

        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        {
            *siblings = contiguous_variant_filenames(pristine, |candidate| {
                asset_manager.get_shared(candidate).is_some()
            });
        }
        if !siblings.is_empty() {
            groups += 1;
            sibling_files += siblings.len();
            max_total_files = max_total_files.max(siblings.len() + 1);
        }
    }
    log::info!(
        "Theater TMP variants: {} contiguous sibling files across {} groups (max total files {})",
        sibling_files,
        groups,
        max_total_files,
    );
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn resolve_contiguous_variant_chains_for_test(
    lookup: &mut TilesetLookup,
    asset_manager: &AssetManager,
) {
    resolve_contiguous_variant_chains(lookup, asset_manager);
}

fn resolve_tileset_start(lookup: &TilesetLookup, ordinal: i32) -> Option<u16> {
    if ordinal < 0 {
        return None;
    }
    lookup
        .bounds()
        .get(ordinal as usize)
        .map(|bounds| bounds.start)
}

pub(crate) fn resolve_rmg_tile_keys(
    lookup: &TilesetLookup,
    general: Option<&IniSection>,
    slope_set_pieces: Option<u16>,
) -> RmgTileKeys {
    let read = |key: &str| general.map_or(-1, |section| section.read_int(key, -1));
    let resolve = |key: &str| resolve_tileset_start(lookup, read(key));
    RmgTileKeys {
        clear_tile: resolve("ClearTile"),
        ramp_base: resolve("RampBase"),
        ramp_smooth: resolve("RampSmooth"),

        slope_set_pieces: resolve_tileset_start(lookup, slope_set_pieces.map_or(-1, i32::from)),
        rough_tile: resolve("RoughTile"),
        sand_tile: resolve("SandTile"),
        green_tile: resolve("GreenTile"),
        clear_to_rough_lat: resolve("ClearToRoughLat"),
        clear_to_sand_lat: resolve("ClearToSandLat"),
        clear_to_green_lat: resolve("ClearToGreenLat"),
        clear_to_pave_lat: resolve("ClearToPaveLat"),
        pave_tile: resolve("PaveTile"),
        water_set: resolve("WaterSet"),
        shore_pieces: resolve("ShorePieces"),
        water_bridge: resolve("WaterBridge"),
        misc_pave_tile: resolve("MiscPaveTile"),
        paved_roads: resolve("PavedRoads"),
        paved_road_ends: resolve("PavedRoadEnds"),
        medians: resolve_tileset_start(lookup, medians_ordinal(read("Medians"))),
    }
}

fn resolve_ice_sets(
    theater_name: &str,
    lookup: &TilesetLookup,
    general: Option<&IniSection>,
) -> Option<[u16; 3]> {
    if ImageTheater::from_name(theater_name) != ImageTheater::Snow {
        return None;
    }
    let bounds = |key: &str| {
        let ordinal = general?.read_int(key, -1);
        lookup.bounds().get(usize::try_from(ordinal).ok()?).copied()
    };
    let ice = |key: &str| {
        bounds(key)
            .filter(|set| set.count >= 0x40)
            .map(|set| set.start)
    };
    bounds("IceShoreSet").filter(|set| set.count > 0)?;
    Some([ice("Ice1Set")?, ice("Ice2Set")?, ice("Ice3Set")?])
}

fn medians_ordinal(read: i32) -> i32 {
    if read == -1 { 71 } else { read }
}

fn resolve_cliff_ranges(
    lookup: &TilesetLookup,
    general: Option<&IniSection>,
    bridge_set: Option<u16>,
    wood_bridge_set: Option<u16>,
) -> TheaterCliffRanges {
    let resolve = |key: &str, default: i32| {
        let ordinal = general.map_or(default, |section| section.read_int(key, default));
        resolve_tileset_start(lookup, ordinal)
    };
    TheaterCliffRanges {
        cliff_set: resolve("CliffSet", -1),
        cliff_ramps: resolve("CliffRamps", -1),
        water_cliffs: resolve("WaterCliffs", -1),

        destroyable_cliffs: resolve("DestroyableCliffs", -2),
        bridge_set: resolve_tileset_start(lookup, bridge_set.map_or(-1, i32::from)),
        wood_bridge_set: resolve_tileset_start(lookup, wood_bridge_set.map_or(-1, i32::from)),
        water_caves: resolve("WaterCaves", -1),
        waterfall_east: resolve("WaterfallEast", -1),
        waterfall_west: resolve("WaterfallWest", -1),
        waterfall_north: resolve("WaterfallNorth", -1),
        waterfall_south: resolve("WaterfallSouth", -1),
    }
}

fn apply_lunar_global_zeroing(
    theater_name: &str,
    bridge_set: &mut Option<u16>,
    wood_bridge_set: &mut Option<u16>,
    cliff_ranges: &mut TheaterCliffRanges,
    rmg_tiles: &mut RmgTileKeys,
) {
    if ImageTheater::from_name(theater_name) != ImageTheater::Lunar {
        return;
    }
    *bridge_set = None;
    *wood_bridge_set = None;

    cliff_ranges.cliff_set = None;
    cliff_ranges.water_cliffs = None;
    cliff_ranges.bridge_set = None;
    cliff_ranges.wood_bridge_set = None;
    rmg_tiles.water_set = None;
    rmg_tiles.shore_pieces = None;
    rmg_tiles.water_bridge = None;
}

fn read_general_u16(general: Option<&IniSection>, key: &str) -> Option<u16> {
    u16::try_from(general?.read_int(key, -1)).ok()
}

pub fn load_theater_unit_and_iso_palettes(
    asset_manager: &AssetManager,
    theater_name: &str,
) -> Option<(Palette, Palette)> {
    let def = theater_def(theater_name)?;
    let iso = load_exact_palette(asset_manager, def.iso_palette_name, theater_name, "iso")?;
    let unit = load_exact_palette(asset_manager, def.unit_palette_name, theater_name, "unit")?;
    Some((unit, iso))
}

fn load_exact_palette(
    asset_manager: &AssetManager,
    name: &str,
    theater_name: &str,
    palette_kind: &str,
) -> Option<Palette> {
    if let Some((data, source)) = asset_manager.get_with_source(name)
        && let Ok(palette) = Palette::from_bytes(&data)
    {
        log::info!(
            "Theater {}: {} palette '{}' from {}",
            theater_name,
            palette_kind,
            name,
            source
        );
        return Some(palette);
    }
    log::warn!(
        "Theater {}: {} palette '{}' unavailable",
        theater_name,
        palette_kind,
        name
    );
    None
}

fn native_missing_theater_palette() -> Palette {
    Palette::from_rgb(|value| [value, 255u8.wrapping_sub(value), value.wrapping_shl(2)])
}

pub fn collect_used_tiles(cells: &[(i32, u8)]) -> HashSet<TileKey> {
    cells
        .iter()
        .filter(|(id, _)| *id >= 0)
        .map(|&(tile_index, sub_tile)| TileKey {
            variant: 0,
            tile_id: tile_index as u16,
            sub_tile,
        })
        .collect()
}

pub(crate) fn wrapped_subtile_index(
    sub_tile: u8,
    template_width: u32,
    template_height: u32,
) -> Option<usize> {
    let cell_count = template_width.checked_mul(template_height)?;
    if cell_count == 0 {
        return None;
    }
    usize::try_from(u32::from(sub_tile) % cell_count).ok()
}

pub fn inject_bridge_middle_tiles(
    needed: &mut HashSet<TileKey>,
    table: &BridgeMiddleTiles,
    lookup: &TilesetLookup,
    asset_manager: &crate::assets::asset_manager::AssetManager,
) {
    for &tile_id in &table.tile_ids {
        if let Err(error) = inject_template_tiles(needed, tile_id, lookup, asset_manager) {
            log::warn!(
                "Bridge anchor variant tile_id {tile_id}: {error}; cell will render as native tile_id on damage"
            );
        }
    }
}

pub fn inject_template_tiles(
    needed: &mut HashSet<TileKey>,
    tile_id: u16,
    lookup: &TilesetLookup,
    asset_manager: &crate::assets::asset_manager::AssetManager,
) -> Result<(), String> {
    let filename = lookup
        .filename(tile_id as i32)
        .ok_or("no entry in TilesetLookup")?;
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let tmp_data = asset_manager
        .get_ref(filename)
        .ok_or_else(|| format!("TMP {filename} missing from MIX archives"))?;

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let tmp_share = asset_manager
        .get_shared(filename)
        .ok_or_else(|| format!("TMP {filename} missing from MIX archives"))?;
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let tmp_data: &[u8] = &tmp_share;
    let tmp = TmpFile::from_bytes(tmp_data)
        .map_err(|error| format!("TMP {filename} failed to parse: {error:#}"))?;

    for (sub_tile, cell) in (0..=u8::MAX).zip(&tmp.tiles) {
        if cell.is_some() {
            needed.insert(TileKey {
                tile_id,
                sub_tile,
                variant: 0,
            });
        }
    }
    Ok(())
}

struct TilePicture {
    frames: crate::assets::picture_file::PictureFrames,
    scale: u32,
}

impl TilePicture {
    fn load(asset_manager: &AssetManager, name: &str, tmp: &TmpFile) -> Option<Self> {
        let max = tmp.tiles.iter().flatten().fold([1u32, 1u32], |max, tile| {
            [max[0].max(tile.pixel_width), max[1].max(tile.pixel_height)]
        });
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let found =
            crate::assets::picture_file::find_picture(name, |name| asset_manager.get_ref(name));

        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let shared =
            crate::assets::picture_file::find_picture(name, |name| asset_manager.get_shared(name));
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let found = shared
            .as_ref()
            .map(|(file, bytes)| (file.clone(), &**bytes));
        let file = found.as_ref().map_or(name, |(file, _)| &**file);
        let loaded = found
            .as_ref()
            .map(|&(_, bytes)| bytes)
            .ok_or_else(|| "the file is not found".to_owned())
            .and_then(|bytes| {
                crate::assets::picture_file::PictureFrames::decode(bytes)
                    .map_err(|error| error.to_string())
            })
            .and_then(|frames| {
                let scale = frames.width / max[0];
                if scale == 0
                    || scale > 8
                    || [frames.width, frames.height] != [max[0] * scale, max[1] * scale]
                    || frames.frames.len() != tmp.tiles.len()
                {
                    return Err(format!(
                        "{}x{} with {} frames is not {} frames of a whole multiple of {}x{}",
                        frames.width,
                        frames.height,
                        frames.frames.len(),
                        tmp.tiles.len(),
                        max[0],
                        max[1]
                    ));
                }
                Ok(Self { frames, scale })
            });
        match loaded {
            Ok(picture) => {
                log::info!(
                    "Tile picture {file}: {} cells at {}x",
                    picture.frames.frames.len(),
                    picture.scale
                );
                Some(picture)
            }
            Err(error) => {
                log::warn!("Tile picture {file} cannot be drawn: {error}");
                crate::rules::art_problems::report(
                    file,
                    "PictureFileName=",
                    &format!("{file} cannot be drawn ({error})"),
                    "the tile's TMP pixels are drawn",
                );
                None
            }
        }
    }
}

fn tile_rgba(
    tmp: &TmpFile,
    index: usize,
    palette: &Palette,
    picture: Option<&TilePicture>,
) -> Result<Vec<u8>, crate::assets::error::AssetError> {
    if let Some(picture) = picture
        && let Some(tile) = tmp.tiles.get(index).and_then(Option::as_ref)
        && let Some(rgba) = picture.frames.shrunk_region(
            index,
            picture.scale,
            [tile.pixel_width, tile.pixel_height],
        )
    {
        return Ok(rgba);
    }
    tmp.tile_to_rgba(index, palette)
}

pub fn load_tile_images(
    asset_manager: &AssetManager,
    lookup: &TilesetLookup,
    palette: &Palette,
    needed: &HashSet<TileKey>,
) -> HashMap<TileKey, TileImage> {
    let mut images: HashMap<TileKey, TileImage> = HashMap::new();
    let mut blank_slot_count: u32 = 0;
    let mut out_of_range_count: u32 = 0;
    let mut missing_file_count: u32 = 0;
    let mut empty_cell_count: u32 = 0;
    let mut parse_error_count: u32 = 0;

    let mut out_of_range_samples: Vec<u16> = Vec::new();
    let mut blank_slot_samples: Vec<u16> = Vec::new();
    let mut missing_file_samples: Vec<(u16, String)> = Vec::new();
    const SAMPLE_CAP: usize = 16;

    let mut by_tile_id: HashMap<u16, Vec<u8>> = HashMap::with_capacity(needed.len());
    for key in needed {
        by_tile_id
            .entry(key.tile_id)
            .or_default()
            .push(key.sub_tile);
    }

    for (tile_id, sub_tiles) in &by_tile_id {
        let tile_id_i32: i32 = *tile_id as i32;

        if tile_id_i32 >= lookup.len() as i32 {
            out_of_range_count += sub_tiles.len() as u32;
            if out_of_range_samples.len() < SAMPLE_CAP {
                out_of_range_samples.push(*tile_id);
            }
            continue;
        }

        let filename: &str = match lookup.filename(tile_id_i32) {
            Some(f) => f,
            None => {
                blank_slot_count += sub_tiles.len() as u32;
                if blank_slot_samples.len() < SAMPLE_CAP {
                    blank_slot_samples.push(*tile_id);
                }
                continue;
            }
        };

        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let tmp_data: &[u8] = match asset_manager.get_ref(filename) {
            Some(d) => d,
            None => {
                missing_file_count += sub_tiles.len() as u32;
                if missing_file_samples.len() < SAMPLE_CAP {
                    missing_file_samples.push((*tile_id, filename.to_string()));
                }
                log::trace!("TMP not found: {} (tile_id {})", filename, tile_id);
                continue;
            }
        };

        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let tmp_share = asset_manager.get_shared(filename);
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let tmp_data: &[u8] = match tmp_share.as_deref() {
            Some(d) => d,
            None => {
                missing_file_count += sub_tiles.len() as u32;
                if missing_file_samples.len() < SAMPLE_CAP {
                    missing_file_samples.push((*tile_id, filename.to_string()));
                }
                log::trace!("TMP not found: {} (tile_id {})", filename, tile_id);
                continue;
            }
        };

        let tmp: TmpFile = match TmpFile::from_bytes(tmp_data) {
            Ok(t) => t,
            Err(e) => {
                parse_error_count += sub_tiles.len() as u32;
                log::warn!("TMP parse error {}: {:#}", filename, e);
                continue;
            }
        };

        let picture = lookup
            .picture_filename(*tile_id, 0)
            .and_then(|file| TilePicture::load(asset_manager, &file, &tmp));

        if images.is_empty() {
            log::info!(
                "First TMP '{}': tile_width={}, tile_height={}, template={}x{}",
                filename,
                tmp.tile_width,
                tmp.tile_height,
                tmp.template_width,
                tmp.template_height,
            );
        }

        for &sub in sub_tiles {
            let Some(source_sub) =
                wrapped_subtile_index(sub, tmp.template_width, tmp.template_height)
            else {
                empty_cell_count += 1;
                continue;
            };

            let Some(tile) = tmp.tiles.get(source_sub).and_then(|tile| tile.as_ref()) else {
                empty_cell_count += 1;
                continue;
            };
            match tile_rgba(&tmp, source_sub, palette, picture.as_ref()) {
                Ok(rgba) => {
                    images.insert(
                        TileKey {
                            tile_id: *tile_id,
                            sub_tile: sub,
                            variant: 0,
                        },
                        TileImage {
                            rgba,
                            depth: tile.depth.clone(),
                            width: tile.pixel_width,
                            height: tile.pixel_height,
                            offset_x: tile.offset_x,
                            offset_y: tile.offset_y,
                        },
                    );
                }
                Err(e) => {
                    log::warn!("RGBA convert error {} sub {}: {:#}", filename, sub, e);
                }
            }
        }
    }

    let mut variant_count: u32 = 0;
    for (tile_id, sub_tiles) in &by_tile_id {
        let var_names = lookup.variant_filenames(*tile_id);
        if var_names.is_empty() {
            continue;
        }
        for (var_idx, var_name) in var_names.iter().enumerate() {
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            let Some(var_data) = asset_manager.get_ref(var_name) else {
                log::warn!("Resolved TMP variant disappeared during atlas load: {var_name}");
                break;
            };

            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            let var_share = asset_manager.get_shared(var_name);
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            let Some(var_data) = var_share.as_deref() else {
                log::warn!("Resolved TMP variant disappeared during atlas load: {var_name}");
                break;
            };
            let Ok(var_tmp) = TmpFile::from_bytes(var_data) else {
                break;
            };
            let picture = lookup
                .picture_filename(*tile_id, (var_idx + 1) as u8)
                .and_then(|file| TilePicture::load(asset_manager, &file, &var_tmp));
            for &sub in sub_tiles {
                let Some(source_sub) =
                    wrapped_subtile_index(sub, var_tmp.template_width, var_tmp.template_height)
                else {
                    continue;
                };
                let Some(tile) = var_tmp.tiles.get(source_sub).and_then(|tile| tile.as_ref())
                else {
                    continue;
                };
                if let Ok(rgba) = tile_rgba(&var_tmp, source_sub, palette, picture.as_ref()) {
                    images.insert(
                        TileKey {
                            tile_id: *tile_id,
                            sub_tile: sub,
                            variant: (var_idx + 1) as u8,
                        },
                        TileImage {
                            rgba,
                            depth: tile.depth.clone(),
                            width: tile.pixel_width,
                            height: tile.pixel_height,
                            offset_x: tile.offset_x,
                            offset_y: tile.offset_y,
                        },
                    );
                    variant_count += 1;
                }
            }
        }
    }

    log::info!(
        "Tile loading: {} loaded ({} variants), {} empty cells (expected), {} blank slots, \
         {} missing files, {} out-of-range, {} parse errors (of {} needed)",
        images.len(),
        variant_count,
        empty_cell_count,
        blank_slot_count,
        missing_file_count,
        out_of_range_count,
        parse_error_count,
        needed.len()
    );
    if !out_of_range_samples.is_empty() {
        log::info!(
            "  out-of-range tile_id samples (max {}): {:?} (lookup.len={})",
            SAMPLE_CAP,
            out_of_range_samples,
            lookup.len()
        );
    }
    if !blank_slot_samples.is_empty() {
        log::info!(
            "  blank-slot tile_id samples (max {}): {:?}",
            SAMPLE_CAP,
            blank_slot_samples
        );
    }
    if !missing_file_samples.is_empty() {
        log::info!(
            "  missing-file samples (max {}): {:?}",
            SAMPLE_CAP,
            missing_file_samples
        );
    }

    images
}

#[cfg(all(test, tests_map))]
#[path = "theater_tests.rs"]
mod theater_tests;
