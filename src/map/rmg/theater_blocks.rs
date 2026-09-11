use std::collections::HashMap;

use crate::assets::tmp_file::TmpFile;
use crate::map::theater::TilesetLookup;

use super::phases::cliff_variants::CLIFF_SET_TILES;
use super::phases::shore::{SubTile, TileBlock, TileBlocks};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error(
    "the theater's cliff tile {tile} ({filename}) is missing or unreadable; \
     reinstall the game or remove the mod that replaces it"
)]
pub struct MissingCliffTile {
    pub tile: i32,
    pub filename: String,
}

pub struct TheaterTileBlocks {
    blocks: HashMap<i32, TileBlock>,
}

impl TheaterTileBlocks {

    pub fn multiplayer_digest(&self) -> String {
        let mut bytes = b"JIMAO RMG tile blocks v1\0".to_vec();
        let mut blocks = self.blocks.iter().collect::<Vec<_>>();
        blocks.sort_unstable_by_key(|(tile, _)| **tile);
        for (tile, block) in blocks {
            bytes.extend_from_slice(&tile.to_le_bytes());
            bytes.extend_from_slice(&block.width.to_le_bytes());
            bytes.extend_from_slice(&block.height.to_le_bytes());
            bytes.extend_from_slice(&(block.subtiles.len() as u64).to_le_bytes());
            for cell in &block.subtiles {
                bytes.push(u8::from(cell.is_some()));
                if let Some(cell) = cell {
                    bytes.extend_from_slice(&[cell.height, cell.terrain, cell.slope]);
                }
            }
        }
        crate::util::sha256::sha256_hex(&bytes)
    }

    pub fn build<'a>(
        lookup: &TilesetLookup,
        mut load: impl FnMut(&str) -> Option<&'a [u8]>,
    ) -> Self {
        let mut blocks = HashMap::new();
        for tile_id in 0..lookup.len() {
            let Some(filename) = lookup.filename(tile_id as i32) else {
                continue;
            };
            let Some(bytes) = load(filename) else {
                continue;
            };
            let Ok(tmp) = TmpFile::from_bytes(bytes) else {
                continue;
            };
            blocks.insert(tile_id as i32, tile_block_from_tmp(&tmp));
        }
        Self { blocks }
    }

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub fn build_shared<T: std::ops::Deref<Target = [u8]>>(
        lookup: &TilesetLookup,
        mut load: impl FnMut(&str) -> Option<T>,
    ) -> Self {
        let mut blocks = HashMap::new();
        for tile_id in 0..lookup.len() {
            let Some(filename) = lookup.filename(tile_id as i32) else {
                continue;
            };
            let Some(bytes) = load(filename) else {
                continue;
            };
            let Ok(tmp) = TmpFile::from_bytes(&bytes) else {
                continue;
            };
            blocks.insert(tile_id as i32, tile_block_from_tmp(&tmp));
        }
        Self { blocks }
    }

    pub fn missing_cliff_tile(
        &self,
        lookup: &TilesetLookup,
        cliff_set: Option<u16>,
    ) -> Option<MissingCliffTile> {
        let first = i32::from(cliff_set?);
        (first..first + CLIFF_SET_TILES).find_map(|tile| {
            let filename = lookup.filename(tile)?;
            (!self.blocks.contains_key(&tile)).then(|| MissingCliffTile {
                tile,
                filename: filename.to_string(),
            })
        })
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.blocks.len()
    }

    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }
}

impl TileBlocks for TheaterTileBlocks {
    fn block(&self, tile: i32) -> Option<&TileBlock> {
        self.blocks.get(&tile)
    }
}

fn tile_block_from_tmp(tmp: &TmpFile) -> TileBlock {
    TileBlock {
        width: tmp.template_width as i32,
        height: tmp.template_height as i32,
        subtiles: tmp
            .tiles
            .iter()
            .map(|cell| {
                cell.as_ref().map(|tile| SubTile {
                    height: tile.height,
                    terrain: tile.terrain_type,
                    slope: tile.ramp_type,
                })
            })
            .collect(),
    }
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::map::theater::parse_tileset_ini;

    const DIAMOND_PIXELS: usize = 16;

    fn push_cell(data: &mut Vec<u8>, height: u8, terrain: u8, ramp: u8) {
        data.extend_from_slice(&[0u8; 20]);
        data.extend_from_slice(&0i32.to_le_bytes());
        data.extend_from_slice(&0i32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        data.push(height);
        data.push(terrain);
        data.push(ramp);
        data.extend_from_slice(&[0u8; 3]);
        data.extend_from_slice(&[0u8; 3]);
        data.extend_from_slice(&[0u8; 3]);
        for i in 0..DIAMOND_PIXELS {
            data.push(i as u8 + 1);
        }
        data.extend_from_slice(&[0u8; DIAMOND_PIXELS]);
    }

    fn tmp_row(cells: &[(u8, u8, u8)]) -> Vec<u8> {
        let n = cells.len() as u32;
        let cell_size = 52 + DIAMOND_PIXELS + DIAMOND_PIXELS;
        let table_bytes = cells.len() * 4;
        let first = 16 + table_bytes;
        let mut data = Vec::with_capacity(table_bytes);
        data.extend_from_slice(&n.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&8u32.to_le_bytes());
        data.extend_from_slice(&4u32.to_le_bytes());
        for i in 0..cells.len() {
            let offset = (first + i * cell_size) as u32;
            data.extend_from_slice(&offset.to_le_bytes());
        }
        for &(height, terrain, ramp) in cells {
            push_cell(&mut data, height, terrain, ramp);
        }
        data
    }

    #[test]
    fn multiplayer_digest_follows_geometry_and_ignores_tmp_pixels() {
        let lookup = parse_tileset_ini(
            b"[General]\n[TileSet0000]\nFileName=clear\nTilesInSet=2\n",
            "tem",
        )
        .unwrap();
        let bytes = tmp_row(&[(1, 2, 3)]);
        let first = TheaterTileBlocks::build(&lookup, |_| Some(&bytes)).multiplayer_digest();
        let mut pixels_changed = bytes.clone();
        *pixels_changed.last_mut().unwrap() ^= 1;
        let same =
            TheaterTileBlocks::build(&lookup, |_| Some(&pixels_changed)).multiplayer_digest();
        assert_eq!(first, same, "presentation pixels do not change generation");
        assert_eq!(
            first,
            TheaterTileBlocks::build(&lookup, |_| Some(&bytes)).multiplayer_digest()
        );
        let other = tmp_row(&[(1, 2, 4)]);
        assert_ne!(
            first,
            TheaterTileBlocks::build(&lookup, |_| Some(&other)).multiplayer_digest()
        );
    }

    #[test]
    fn the_ramp_byte_reaches_the_sub_tile_slope() {

        let bytes = tmp_row(&[(3, 5, 1), (7, 9, 4)]);
        let tmp = TmpFile::from_bytes(&bytes).expect("valid fixture TMP");
        let block = tile_block_from_tmp(&tmp);
        let a = block.subtiles[0].expect("cell 0 present");
        let b = block.subtiles[1].expect("cell 1 present");
        assert_eq!(a.slope, 1);
        assert_eq!(b.slope, 4);

        assert_eq!((a.height, a.terrain), (3, 5));
        assert_eq!((b.height, b.terrain), (7, 9));
    }

    #[test]
    fn build_resolves_every_defined_tile() {

        let ini = "\
[General]
[TileSet0000]
SetName=Clear
FileName=clear
TilesInSet=2
";
        let lookup = parse_tileset_ini(ini.as_bytes(), "tem").expect("lookup");
        let fixture = tmp_row(&[(0, 0, 0), (1, 8, 2)]);
        let blocks = TheaterTileBlocks::build(&lookup, |_name| Some(&fixture));
        assert_eq!(blocks.len(), 2, "both tile ids resolved to a block");
        let block = blocks.block(0).expect("tile 0 has a block");
        assert_eq!((block.width, block.height), (2, 1));
        assert_eq!(block.subtiles[1].unwrap().terrain, 8);
    }

    #[test]
    fn missing_or_unparseable_tiles_are_absent() {
        let ini = "\
[General]
[TileSet0000]
SetName=Clear
FileName=clear
TilesInSet=2
";
        let lookup = parse_tileset_ini(ini.as_bytes(), "tem").expect("lookup");

        let blocks = TheaterTileBlocks::build(&lookup, |_name| None);
        assert!(blocks.is_empty());
        assert!(blocks.block(0).is_none());

        let blocks = TheaterTileBlocks::build(&lookup, |_name| Some(&[0u8; 4]));
        assert!(blocks.block(0).is_none());
    }

    #[test]
    fn a_cliff_set_piece_without_its_template_is_reported() {
        let lookup = parse_tileset_ini(
            b"[General]\n[TileSet0000]\nFileName=clear\nTilesInSet=1\n\
              [TileSet0001]\nFileName=cliff\nTilesInSet=3\n",
            "tem",
        )
        .expect("lookup");
        let fixture = tmp_row(&[(0, 0, 0)]);
        let cliff_two = lookup.filename(2).expect("tile 2 is named").to_string();
        let blocks = TheaterTileBlocks::build(&lookup, |name| {
            (name != cliff_two).then_some(fixture.as_slice())
        });
        assert_eq!(
            blocks.missing_cliff_tile(&lookup, Some(1)),
            Some(MissingCliffTile {
                tile: 2,
                filename: cliff_two,
            })
        );

        assert_eq!(blocks.missing_cliff_tile(&lookup, Some(3)), None);
        assert_eq!(blocks.missing_cliff_tile(&lookup, None), None);
    }
}
