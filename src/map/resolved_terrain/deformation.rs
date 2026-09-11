use super::build::load_tile_metadata;
use super::cliffs::{
    DynamicTilePrototype, recalc_dynamic_tile_attributes, stamp_dynamic_tile_identity,
};
use super::*;
use crate::map::corner_heights::{FinalCell, FinalTiles};
use crate::map::rmg::tiles::TileIds;

const RAMP_TILES: i32 = 18;

#[derive(Debug, Clone)]
pub(super) struct DeformationCatalog {
    ids: TileIds,
    clear: DynamicTilePrototype,
    ramps: Vec<DynamicTilePrototype>,
    lat_config: lat::LatConfig,
    slope_config: lat::SlopeFixupConfig,
}

impl DeformationCatalog {
    fn prototype(&self, slope: u8) -> Option<&DynamicTilePrototype> {
        match slope {
            0 => Some(&self.clear),
            slope => self.ramps.get(usize::from(slope) - 1),
        }
    }

    pub(super) fn tile_ids(&self) -> Vec<u16> {
        let mut tiles: Vec<u16> = std::iter::once(self.ids.clear)
            .chain((0..RAMP_TILES).map(|offset| self.ids.ramp_base + offset))
            .chain(lat::fixup_tiles(&self.lat_config, self.slope_config))
            .filter_map(|tile| u16::try_from(tile).ok())
            .collect();
        tiles.sort_unstable();
        tiles.dedup();
        tiles
    }
}

pub(super) fn build_deformation_catalog(
    theater_data: Option<&TheaterData>,
    asset_manager: Option<&crate::assets::asset_manager::AssetManager>,
    terrain_rules: Option<&TerrainRules>,
) -> Option<DeformationCatalog> {
    let td = theater_data?;
    let assets = asset_manager?;
    let ids = TileIds::from_keys(&td.rmg_tiles);
    let prototype = |tile: i32| -> Option<DynamicTilePrototype> {
        let tile_id = u16::try_from(tile).ok()?;
        td.lookup.filename(tile)?;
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
    };
    let clear = prototype(ids.clear)?;
    let ramps = (0..RAMP_TILES)
        .map(|offset| prototype(ids.ramp_base + offset))
        .collect::<Option<Vec<_>>>()?;
    Some(DeformationCatalog {
        lat_config: lat::LatConfig::from_tile_ids(&ids),
        slope_config: lat::SlopeFixupConfig::from_tile_ids(&ids),
        ids,
        clear,
        ramps,
    })
}

impl ResolvedTerrainGrid {

    pub fn set_terrain_deformation(&mut self, enabled: bool) {
        self.deformation_enabled = enabled;
    }

    pub(crate) fn terrain_deformation(&self) -> bool {
        self.deformation_enabled && self.deformation_catalog.is_some()
    }

    pub(crate) fn deformation_tiles(&self) -> Option<FinalTiles> {
        let catalog = self
            .deformation_catalog
            .as_ref()
            .filter(|_| self.deformation_enabled)?;
        Some(FinalTiles {
            clear: catalog.ids.clear,
            ramp_base: catalog.ids.ramp_base,
        })
    }

    pub(crate) fn deformation_tile_diggable(
        &self,
        cell: &ResolvedTerrainCell,
        flat_land: bool,
    ) -> bool {
        let tile = cell.final_tile_index;
        let morphable = tile < 0
            || tile == 0xFFFF
            || self
                .tile_registry_len
                .is_some_and(|len| tile as usize >= len)
            || cell.accepts_smudge;
        let land = |types: &[LandType], land_type: u8| {
            types.iter().any(|land| land.as_index() == land_type)
        };
        let fringe = [
            LandType::Water,
            LandType::Beach,
            LandType::Rock,
            LandType::Ice,
            LandType::Tunnel,
            LandType::Railroad,
        ];
        let (x, y) = (i32::from(cell.rx), i32::from(cell.ry));
        morphable
            || flat_land
                && cell.slope_type == 0
                && cell.template_height == 0
                && !cell.is_wood_bridge_repair_tile
                && land(
                    &[LandType::Clear, LandType::Road, LandType::Rough],
                    cell.land_type,
                )
                && (y - 1..=y + 1)
                    .flat_map(|ny| (x - 1..=x + 1).map(move |nx| (nx, ny)))
                    .filter_map(|(nx, ny)| {
                        self.cell(u16::try_from(nx).ok()?, u16::try_from(ny).ok()?)
                    })
                    .all(|neighbour| !land(&fringe, neighbour.land_type))
    }

    pub(crate) fn stamp_deformation(&mut self, finals: &[FinalCell]) -> Vec<(u16, u16)> {

        let Some(catalog) = self.deformation_catalog.take() else {
            return Vec::new();
        };
        let mut stamped = Vec::with_capacity(finals.len());
        for f in finals {
            let (Ok(x), Ok(y)) = (u16::try_from(f.x), u16::try_from(f.y)) else {
                continue;
            };
            let Some(index) = self.index(x, y) else {
                continue;
            };
            let Some((slope, tile)) = f.slope_tile else {
                continue;
            };
            let (Some(prototype), Ok(tile)) = (catalog.prototype(slope), u16::try_from(tile))
            else {
                continue;
            };
            stamp_dynamic_tile_identity(&mut self.cells[index], tile, 0, prototype);

            self.cells[index].slope_type = slope;
            self.set_cell_level(index, f.level as i8 as u8);
            stamped.push((x, y, index, slope));
        }
        let mut changed: Vec<(u16, u16)> = stamped.iter().map(|&(x, y, ..)| (x, y)).collect();
        for &(x, y, ..) in &stamped {
            for (dx, dy) in [(0i16, 0i16), (0, -1), (1, 0), (0, 1), (-1, 0)] {
                self.apply_runtime_lat_slope(
                    (x as i16).wrapping_add(dx),
                    (y as i16).wrapping_add(dy),
                    &catalog.lat_config,
                    catalog.slope_config,
                    &mut changed,
                );
            }
        }
        for &(_, _, index, slope) in &stamped {
            let prototype = catalog.prototype(slope).expect("stamped slope has a tile");
            recalc_dynamic_tile_attributes(&mut self.cells[index], prototype);
            self.radar_color_valid[index] = true;
            self.damaged_radar_metadata[index] = None;
        }
        self.deformation_catalog = Some(catalog);
        changed
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn test_install_deformation_catalog(&mut self, clear: u16, ramp_base: u16) {
        let prototype = |slope: u8| DynamicTilePrototype {
            metadata: super::build::TileMetadata {
                tileset_index: Some(1),
                land_type: LandType::Clear.as_index(),
                slope_type: slope,
                ..super::build::TileMetadata::default()
            },
            accepts_smudge: true,
            allows_tiberium: true,
        };
        let mut ids = TileIds::from_keys(&Default::default());
        ids.clear = i32::from(clear);
        ids.ramp_base = i32::from(ramp_base);
        ids.ramp_smooth = i32::from(ramp_base) + 20;
        self.deformation_catalog = Some(DeformationCatalog {
            lat_config: lat::LatConfig::from_tile_ids(&ids),
            slope_config: lat::SlopeFixupConfig::from_tile_ids(&ids),
            ids,
            clear: prototype(0),
            ramps: (1..=RAMP_TILES as u8).map(prototype).collect(),
        });
        self.deformation_enabled = true;
    }
}
