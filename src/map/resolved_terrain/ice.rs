use super::build::load_tile_metadata;
use super::cliffs::{
    DynamicTilePrototype, recalc_dynamic_tile_attributes, stamp_dynamic_tile_identity,
};
use super::*;

pub(crate) const ICE_SET_TILES: i32 = 0x40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct IceTiles {

    pub(crate) ice: [i32; 3],

    pub(crate) water: i32,

    pub(crate) shore: i32,
}

impl IceTiles {

    pub(crate) const DUMMY_TILE: i32 = 0xFFFF;

    fn any_window(self, tile: i32, from: i32, to: i32) -> bool {
        self.ice
            .iter()
            .any(|&base| base.wrapping_add(from) <= tile && tile < base.wrapping_add(to))
    }

    pub(crate) fn is_base(self, tile: i32) -> bool {
        self.ice.contains(&tile)
    }

    pub(crate) fn is_cracked(self, tile: i32) -> bool {
        self.ice.iter().any(|&base| tile == base.wrapping_add(0x10))
    }

    pub(crate) fn is_crackable(self, tile: i32) -> bool {
        self.any_window(tile, 0, 0x10)
    }

    pub(crate) fn is_smoothed_family(self, tile: i32) -> bool {
        self.any_window(tile, 0, 0x11)
    }

    pub(crate) fn is_edge_piece(self, tile: i32) -> bool {
        self.any_window(tile, 0x11, ICE_SET_TILES)
    }

    pub(crate) fn is_water(self, tile: i32) -> bool {
        self.water <= tile && tile < self.water.wrapping_add(14)
    }

    pub(crate) fn is_shore(self, tile: i32) -> bool {
        self.shore <= tile && tile < self.shore.wrapping_add(0x2a)
    }

    pub(crate) fn smooth_eligible(self, tile: i32) -> bool {
        let [i1, i2, i3] = self.ice;
        i1 <= tile
            && tile != i1.wrapping_add(0x10)
            && (tile <= i1.wrapping_add(0x10) || i2 <= tile)
            && tile != i2.wrapping_add(0x10)
            && (tile <= i2.wrapping_add(0x10) || i3 <= tile)
            && tile != i3.wrapping_add(0x10)
            && tile <= i3.wrapping_add(0x10)
    }

    pub(crate) fn smooth_open(self, tile: i32) -> bool {
        let [i1, i2, i3] = self.ice;
        tile < i1
            || (i1.wrapping_add(0x10) <= tile && tile < i2)
            || (i2.wrapping_add(0x10) <= tile && tile < i3)
            || i3.wrapping_add(0x10) <= tile
    }

    pub(crate) fn smooth_settled(self, tile: i32, mask: i32) -> bool {
        self.ice.iter().any(|&base| {
            if mask != 0 {
                base.wrapping_add(1).wrapping_add(mask) == tile
            } else {
                tile == base || tile == base.wrapping_add(1)
            }
        })
    }

    pub(crate) fn edge_eligible(self, tile: i32) -> bool {
        self.is_water(tile) || self.is_edge_piece(tile)
    }

    pub(crate) fn edge_solid(self, tile: i32) -> bool {
        !self.is_water(tile) && !self.is_edge_piece(tile) && !self.is_shore(tile)
    }

    pub(crate) fn breakable(self, tile: i32) -> bool {
        self.is_water(tile)
            || (self.ice[0] <= tile && tile < self.ice[2].wrapping_add(ICE_SET_TILES))
    }

    pub(crate) fn grow_candidate(self, tile: i32) -> bool {
        let [i1, i2, _] = self.ice;
        tile != i1.wrapping_add(0x10)
            && tile != i2.wrapping_add(0x10)
            && ((i1.wrapping_add(1) <= tile && tile < i1.wrapping_add(0x3f))
                || (i2.wrapping_add(1) <= tile && tile < i2.wrapping_add(0x3f)))
    }

    pub(crate) fn grow_refreezes(self, tile: i32) -> bool {
        let [i1, i2, _] = self.ice;
        (i1.wrapping_add(0x10) < tile && tile < i2.wrapping_add(1)) || i2.wrapping_add(0x10) < tile
    }

    pub(crate) fn solidifies(self, tile: i32) -> bool {
        self.any_window(tile, 1, 0x11)
    }
}

#[derive(Debug, Clone)]
pub(super) struct IceCatalog {
    bundled: bool,
    tiles: IceTiles,
    prototypes: Vec<DynamicTilePrototype>,
}

impl IceCatalog {
    fn prototype(&self, tile: i32) -> Option<&DynamicTilePrototype> {
        let (set, base) = self
            .tiles
            .ice
            .iter()
            .enumerate()
            .find(|&(_, &base)| base <= tile && tile < base.wrapping_add(ICE_SET_TILES))?;
        let offset = usize::try_from(tile - base).ok()?;
        self.prototypes.get(set * ICE_SET_TILES as usize + offset)
    }
}

pub(super) fn ice_tile_is_water(ice_sets: Option<[u16; 3]>, tile_id: u16) -> bool {
    ice_sets.is_some_and(|sets| {
        sets.iter()
            .any(|&base| (0x11..ICE_SET_TILES).contains(&(i32::from(tile_id) - i32::from(base))))
    })
}

pub(super) fn build_ice_catalog(
    theater_data: Option<&TheaterData>,
    asset_manager: Option<&crate::assets::asset_manager::AssetManager>,
    terrain_rules: Option<&TerrainRules>,
) -> Option<IceCatalog> {
    let td = theater_data?;
    let assets = asset_manager?;
    let sets = td.ice_sets?;
    let base = |key: Option<u16>| key.map_or(-1, i32::from);
    let tiles = IceTiles {
        ice: sets.map(i32::from),
        water: base(td.rmg_tiles.water_set),
        shore: base(td.rmg_tiles.shore_pieces),
    };
    let prototypes = sets
        .iter()
        .flat_map(|&set| (0..ICE_SET_TILES as u16).map(move |offset| set + offset))
        .map(|tile_id| {
            td.lookup.filename(i32::from(tile_id))?;
            Some(DynamicTilePrototype {
                metadata: load_tile_metadata(
                    Some(td),
                    Some(assets),
                    terrain_rules,
                    TileKey {
                        tile_id,
                        sub_tile: 0,
                        variant: 0,
                    },
                ),
                accepts_smudge: td.lookup.is_morphable(tile_id),
                allows_tiberium: td.lookup.allows_tiberium(tile_id),
            })
        })
        .collect::<Option<Vec<_>>>()?;
    Some(IceCatalog {
        bundled: td.uses_bundled_ice(),
        tiles,
        prototypes,
    })
}

impl ResolvedTerrainGrid {

    pub(crate) fn uses_bundled_ice(&self) -> bool {
        self.ice_catalog
            .as_ref()
            .is_some_and(|catalog| catalog.bundled)
    }

    pub(crate) fn ice_tiles(&self) -> Option<IceTiles> {
        self.ice_catalog.as_ref().map(|catalog| catalog.tiles)
    }

    pub fn ice_atlas_tiles(&self) -> Vec<u16> {
        self.ice_catalog.as_ref().map_or_else(Vec::new, |catalog| {
            catalog
                .tiles
                .ice
                .iter()
                .flat_map(|&base| (0..ICE_SET_TILES).map(move |offset| base + offset))
                .filter_map(|tile| u16::try_from(tile).ok())
                .collect()
        })
    }

    pub(crate) fn ice_cell_index(&self, (x, y): (i16, i16)) -> Option<usize> {
        self.native_fixed_cell_index(x, y)
    }

    pub(crate) fn ice_tile_at(&self, coord: (i16, i16)) -> i32 {
        self.ice_cell_index(coord)
            .map_or(IceTiles::DUMMY_TILE, |index| {
                self.cells[index].final_tile_index
            })
    }

    pub(crate) fn set_ice_tile(
        &mut self,
        coord: (i16, i16),
        tile: i32,
        reset_sub_tile: bool,
    ) -> Option<(u16, u16)> {
        let index = self.ice_cell_index(coord)?;
        let cell = &mut self.cells[index];
        cell.final_tile_index = tile;
        if reset_sub_tile {
            cell.final_sub_tile = 0;
        }
        Some((cell.rx, cell.ry))
    }

    pub(crate) fn recalc_ice_cell(&mut self, coord: (i16, i16)) -> Option<(u16, u16)> {
        let index = self.ice_cell_index(coord)?;
        let catalog = self.ice_catalog.as_ref()?;
        let cell = &self.cells[index];
        let prototype = catalog.prototype(cell.final_tile_index)?.clone();
        let tile = u16::try_from(cell.final_tile_index).ok()?;
        let cell = &mut self.cells[index];
        let sub_tile = cell.final_sub_tile;
        let bridge = (
            cell.has_bridge_deck,
            cell.bridge_walkable,
            cell.bridge_transition,
            cell.bridge_deck_level,
            cell.bridge_layer.take(),
            cell.bridge_facts,
        );
        stamp_dynamic_tile_identity(cell, tile, sub_tile, &prototype);
        recalc_dynamic_tile_attributes(cell, &prototype);
        (
            cell.has_bridge_deck,
            cell.bridge_walkable,
            cell.bridge_transition,
            cell.bridge_deck_level,
            cell.bridge_layer,
            cell.bridge_facts,
        ) = bridge;
        let coord = (cell.rx, cell.ry);
        self.radar_color_valid[index] = true;
        self.damaged_radar_metadata[index] = None;
        Some(coord)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn test_install_ice_catalog(&mut self, tiles: IceTiles) {
        let prototype = |offset: i32| {
            let land = if offset > 0x10 {
                LandType::Water
            } else {
                LandType::Ice
            };
            DynamicTilePrototype {
                metadata: super::build::TileMetadata {
                    tileset_index: Some(1),
                    land_type: land.as_index(),
                    ..super::build::TileMetadata::default()
                },
                accepts_smudge: false,
                allows_tiberium: false,
            }
        };
        self.ice_catalog = Some(IceCatalog {
            bundled: false,
            tiles,
            prototypes: (0..3)
                .flat_map(|_| (0..ICE_SET_TILES).map(prototype))
                .collect(),
        });
    }
}
