use crate::map::theater::{TheaterCliffRanges, TheaterData};

pub const TILE_UNASSIGNED: i32 = 0xFFFF;

const LAT_SPAN: i32 = 0x10;

const SHORE_SPAN: i32 = 42;

const WATER_FAMILY_SPAN: i32 = 14;

const WATERFALL_SPAN: i32 = 4;

const PAVED_ROADS_SPAN: i32 = 15;
const PAVED_ROAD_ENDS_SPAN: i32 = 4;
const MISC_PAVE_SPAN: i32 = 14;
const PAVE_SPAN: i32 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TileIds {
    pub clear: i32,
    pub ramp_base: i32,
    pub ramp_smooth: i32,

    pub slope_set_pieces: i32,
    pub rough: i32,
    pub sand: i32,
    pub green: i32,
    pub rough_lat: i32,
    pub sand_lat: i32,
    pub green_lat: i32,
    pub pave_lat: i32,
    pub pave: i32,
    pub water_base: i32,
    pub shore: i32,
    pub water_bridge: i32,
    pub misc_pave: i32,
    pub paved_roads: i32,
    pub paved_road_ends: i32,
    pub medians: i32,

    pub cliffs: TheaterCliffRanges,
}

fn flat(id: Option<u16>) -> i32 {
    id.map_or(-1, i32::from)
}

impl TileIds {
    pub fn resolve(theater: &TheaterData) -> Self {
        let mut ids = Self::from_keys(&theater.rmg_tiles);
        ids.cliffs = theater.cliff_ranges;
        ids.drop_empty_waterfall_sets(theater);
        ids
    }

    fn drop_empty_waterfall_sets(&mut self, theater: &TheaterData) {
        let Ok(ini) = crate::rules::ini_parser::IniFile::from_bytes(&theater.ini_data) else {
            return;
        };
        let general = ini.section_or_empty("General");
        let bounds = theater.lookup.bounds();
        for (key, base) in [
            ("WaterfallNorth", &mut self.cliffs.waterfall_north),
            ("WaterfallEast", &mut self.cliffs.waterfall_east),
            ("WaterfallSouth", &mut self.cliffs.waterfall_south),
            ("WaterfallWest", &mut self.cliffs.waterfall_west),
        ] {
            let empty = usize::try_from(general.read_int(key, -1))
                .ok()
                .and_then(|ordinal| bounds.get(ordinal))
                .is_some_and(|set| set.count == 0);
            if empty {
                *base = None;
            }
        }
    }

    pub fn from_keys(keys: &crate::map::theater::RmgTileKeys) -> Self {
        Self {
            clear: flat(keys.clear_tile),
            ramp_base: flat(keys.ramp_base),
            ramp_smooth: flat(keys.ramp_smooth),
            slope_set_pieces: flat(keys.slope_set_pieces),
            rough: flat(keys.rough_tile),
            sand: flat(keys.sand_tile),
            green: flat(keys.green_tile),
            rough_lat: flat(keys.clear_to_rough_lat),
            sand_lat: flat(keys.clear_to_sand_lat),
            green_lat: flat(keys.clear_to_green_lat),
            pave_lat: flat(keys.clear_to_pave_lat),
            pave: flat(keys.pave_tile),
            water_base: flat(keys.water_set),
            shore: flat(keys.shore_pieces),
            water_bridge: flat(keys.water_bridge),
            misc_pave: flat(keys.misc_pave_tile),
            paved_roads: flat(keys.paved_roads),
            paved_road_ends: flat(keys.paved_road_ends),
            medians: flat(keys.medians),

            cliffs: TheaterCliffRanges::default(),
        }
    }

    pub fn is_clear(&self, tile: i32) -> bool {
        tile == 0 || tile == TILE_UNASSIGNED
    }

    pub fn is_open_ground(&self, tile: i32) -> bool {
        self.is_clear(tile)
            || base_or_lat(tile, self.rough, self.rough_lat)
            || base_or_lat(tile, self.sand, self.sand_lat)
            || base_or_lat(tile, self.green, self.green_lat)
    }

    pub fn is_green_lat(&self, tile: i32) -> bool {
        base_or_lat(tile, self.green, self.green_lat)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn is_sand_lat(&self, tile: i32) -> bool {
        base_or_lat(tile, self.sand, self.sand_lat)
    }

    pub fn is_shore_piece(&self, tile: i32) -> bool {
        tile_in_native_window(tile, self.shore, SHORE_SPAN)
    }

    pub fn is_water_shore_or_waterfall(&self, tile: i32) -> bool {

        self.is_shore_piece(tile)
            || tile_in_native_window(tile, self.water_base, WATER_FAMILY_SPAN)
            || self
                .cliffs
                .waterfall_bases()
                .into_iter()
                .any(|base| tile_in_native_window(tile, base, WATERFALL_SPAN))
    }

    pub fn is_water(&self, tile: i32) -> bool {
        tile_in_native_window(tile, self.water_base, WATER_FAMILY_SPAN)
    }

    pub fn is_paved_road(&self, tile: i32) -> bool {
        in_span(tile, self.paved_roads, PAVED_ROADS_SPAN)
    }

    pub fn is_paved_road_end(&self, tile: i32) -> bool {
        in_span(tile, self.paved_road_ends, PAVED_ROAD_ENDS_SPAN)
    }

    pub fn is_misc_pave(&self, tile: i32) -> bool {
        in_span(tile, self.misc_pave, MISC_PAVE_SPAN)
    }

    pub fn is_pave(&self, tile: i32) -> bool {
        in_span(tile, self.pave, PAVE_SPAN)
    }
}

fn base_or_lat(tile: i32, base: i32, lat_base: i32) -> bool {
    if base != -1 && tile == base {
        return true;
    }
    lat_base != -1 && tile >= lat_base && tile < lat_base + LAT_SPAN
}

fn in_span(tile: i32, base: i32, span: i32) -> bool {
    base != -1 && tile_in_native_window(tile, base, span)
}

fn tile_in_native_window(tile: i32, base: i32, span: i32) -> bool {
    tile >= base && tile < base.wrapping_add(span)
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::map::theater::{RmgTileKeys, parse_tileset_ini};

    #[test]
    fn missing_keys_keep_each_predicates_absent_base_policy() {
        let ids = TileIds {
            clear: -1,
            ramp_base: -1,
            ramp_smooth: -1,
            slope_set_pieces: -1,
            rough: -1,
            sand: -1,
            green: -1,
            rough_lat: -1,
            sand_lat: -1,
            green_lat: -1,
            pave_lat: -1,
            pave: -1,
            water_base: -1,
            shore: -1,
            water_bridge: -1,
            misc_pave: -1,
            paved_roads: -1,
            paved_road_ends: -1,
            medians: -1,
            cliffs: TheaterCliffRanges::default(),
        };

        assert!(!ids.is_green_lat(-1));
        assert!(ids.is_shore_piece(-1));
        assert!(ids.is_shore_piece(40));
        assert!(!ids.is_shore_piece(41));
        assert!(ids.is_water_shore_or_waterfall(0));
        assert!(!ids.is_water_shore_or_waterfall(TILE_UNASSIGNED));
        assert!(!ids.is_paved_road(0));
        assert!(ids.is_clear(TILE_UNASSIGNED));
    }

}
