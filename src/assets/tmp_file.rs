#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

use crate::assets::error::AssetError;
use crate::assets::pal_file::Palette;
use crate::assets::tmp_decode;
use crate::util::read_helpers::{read_i32_le, read_u32_le};

const TMP_HEADER_SIZE: usize = 16;

#[derive(Debug)]
pub struct TmpFile {
    pub template_width: u32,
    pub template_height: u32,
    pub tile_width: u32,
    pub tile_height: u32,

    pub tiles: Vec<Option<TmpTile>>,
}

#[derive(Debug)]
pub struct TmpTile {
    pub height: u8,
    pub terrain_type: u8,
    pub ramp_type: u8,
    pub radar_left: [u8; 3],
    pub radar_right: [u8; 3],

    pub pixels: Vec<u8>,

    pub depth: Vec<u8>,
    pub pixel_width: u32,
    pub pixel_height: u32,

    pub relative_extra_y: i32,

    pub offset_x: i32,
    pub offset_y: i32,

    pub has_damaged_data: bool,
}

pub(crate) struct TmpSimulationMetadata {
    pub template_width: u32,
    pub template_height: u32,
    pub tile_width: u32,
    pub tile_height: u32,
    pub tiles: Vec<Option<TmpTileSimulationMetadata>>,
}

pub(crate) struct TmpTileSimulationMetadata {
    pub height: u8,
    pub terrain_type: u8,
    pub ramp_type: u8,
    pub relative_extra_y: i32,
    pub has_damaged_data: bool,
}

struct TmpLayout<'a> {
    template_width: u32,
    template_height: u32,
    tile_width: u32,
    tile_height: u32,
    offsets: &'a [[u8; 4]],
}

impl TmpLayout<'_> {
    fn read_tiles<T>(
        &self,
        mut read: impl FnMut(usize) -> Result<T, AssetError>,
    ) -> Result<Vec<Option<T>>, AssetError> {
        self.offsets
            .iter()
            .copied()
            .map(u32::from_le_bytes)
            .map(|offset| {
                if offset == 0 {
                    Ok(None)
                } else {
                    read(offset as usize).map(Some)
                }
            })
            .collect()
    }
}

impl TmpFile {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn draw_heights_from_bytes(data: &[u8]) -> Result<Vec<i32>, AssetError> {
        Self::pristine_header_fields_from_bytes(data)
            .map(|rows| rows.into_iter().map(|row| row.0).collect())
    }

    pub(crate) fn pristine_header_fields_from_bytes(
        data: &[u8],
    ) -> Result<Vec<(i32, bool)>, AssetError> {
        let invalid = || AssetError::InvalidTmpFile {
            reason: "Invalid TMP header/offset table for native draw dimensions".to_owned(),
        };
        let (Some(width), Some(height), Some(base), Some(table)) = (
            read_u32_le(data, 0),
            read_u32_le(data, 4),
            read_i32_le(data, 12),
            data.get(TMP_HEADER_SIZE..),
        ) else {
            return Err(invalid());
        };
        if width == 0 || height == 0 || width > 255 || height > 255 {
            return Err(invalid());
        }
        let count = (width * height) as usize;
        let offsets = table.as_chunks::<4>().0.get(..count).ok_or_else(invalid)?;
        offsets
            .iter()
            .map(|offset| {
                let offset = u32::from_le_bytes(*offset) as usize;
                if offset == 0 {
                    return Ok((base, false));
                }

                let (Some(stored_y), Some(extra_y), Some(flags), Some(_)) = data
                    .get(offset..)
                    .map(|cell| {
                        (
                            read_i32_le(cell, 4),
                            read_i32_le(cell, 24),
                            read_u32_le(cell, 36),
                            cell.get(..52),
                        )
                    })
                    .ok_or_else(invalid)?
                else {
                    return Err(invalid());
                };
                let height = if flags & 1 == 0 {
                    base
                } else {
                    base.wrapping_add(stored_y).wrapping_sub(extra_y)
                };
                Ok((height, flags & 4 != 0))
            })
            .collect()
    }

    fn validated_layout(data: &[u8]) -> Result<TmpLayout<'_>, AssetError> {
        let (
            Some(raw_template_width),
            Some(raw_template_height),
            Some(tile_width),
            Some(tile_height),
            Some(offset_table),
        ) = (
            read_u32_le(data, 0),
            read_u32_le(data, 4),
            read_u32_le(data, 8),
            read_u32_le(data, 12),
            data.get(TMP_HEADER_SIZE..),
        )
        else {
            return Err(AssetError::InvalidTmpFile {
                reason: format!(
                    "File too small for header: {} bytes (need {})",
                    data.len(),
                    TMP_HEADER_SIZE
                ),
            });
        };

        let template_width: u32 = raw_template_width & 0xff;
        let template_height: u32 = raw_template_height & 0xff;
        let raw_cell_count: u64 = u64::from(raw_template_width) * u64::from(raw_template_height);
        let decoded_cell_count: u64 = u64::from(template_width) * u64::from(template_height);
        if raw_cell_count != decoded_cell_count {
            return Err(AssetError::InvalidTmpFile {
                reason: format!(
                    "Raw template cell count {} disagrees with low-byte count {} (raw dimensions {}x{}, decoded {}x{})",
                    raw_cell_count,
                    decoded_cell_count,
                    raw_template_width,
                    raw_template_height,
                    template_width,
                    template_height
                ),
            });
        }
        if raw_template_width & !0xff != 0 || raw_template_height & !0xff != 0 {
            return Err(AssetError::InvalidTmpFile {
                reason: format!(
                    "Template dimensions contain nonzero high bytes: {}x{}",
                    raw_template_width, raw_template_height
                ),
            });
        }
        if template_width == 0 || template_height == 0 {
            return Err(AssetError::InvalidTmpFile {
                reason: format!(
                    "Template dimensions are zero: {}x{}",
                    template_width, template_height
                ),
            });
        }
        if tile_width < tmp_decode::DIAMOND_INITIAL_WIDTH || tile_height < 2 {
            return Err(AssetError::InvalidTmpFile {
                reason: format!(
                    "Tile dimensions too small: {}x{} (min {}x2)",
                    tile_width,
                    tile_height,
                    tmp_decode::DIAMOND_INITIAL_WIDTH
                ),
            });
        }

        let cell_count: usize = decoded_cell_count as usize;
        let Some(offsets) = offset_table.as_chunks::<4>().0.get(..cell_count) else {
            return Err(AssetError::InvalidTmpFile {
                reason: format!(
                    "File too small for offset table: {} bytes (need {} for {} cells)",
                    data.len(),
                    TMP_HEADER_SIZE + cell_count * 4,
                    cell_count
                ),
            });
        };

        Ok(TmpLayout {
            template_width,
            template_height,
            tile_width,
            tile_height,
            offsets,
        })
    }

    pub fn from_bytes(data: &[u8]) -> Result<Self, AssetError> {
        let layout = Self::validated_layout(data)?;
        Ok(Self {
            template_width: layout.template_width,
            template_height: layout.template_height,
            tile_width: layout.tile_width,
            tile_height: layout.tile_height,
            tiles: layout.read_tiles(|offset| {
                tmp_decode::parse_tile_cell(data, offset, layout.tile_width, layout.tile_height)
            })?,
        })
    }

    pub(crate) fn simulation_metadata_from_bytes(
        data: &[u8],
    ) -> Result<TmpSimulationMetadata, AssetError> {
        let layout = Self::validated_layout(data)?;
        Ok(TmpSimulationMetadata {
            template_width: layout.template_width,
            template_height: layout.template_height,
            tile_width: layout.tile_width,
            tile_height: layout.tile_height,
            tiles: layout.read_tiles(|offset| {
                tmp_decode::read_tile_cell_simulation_metadata(
                    data,
                    offset,
                    layout.tile_width,
                    layout.tile_height,
                )
            })?,
        })
    }

    pub fn tile_to_rgba(
        &self,
        tile_index: usize,
        palette: &Palette,
    ) -> Result<Vec<u8>, AssetError> {
        let cell_count: usize = (self.template_width * self.template_height) as usize;
        if tile_index >= cell_count {
            return Err(AssetError::TmpTileOutOfRange {
                index: tile_index,
                count: cell_count,
            });
        }
        let tile: &TmpTile =
            self.tiles[tile_index]
                .as_ref()
                .ok_or_else(|| AssetError::InvalidTmpFile {
                    reason: format!("Tile {} is an empty cell", tile_index),
                })?;

        let pixel_count: usize = tile.pixel_width as usize * tile.pixel_height as usize;
        let mut rgba: Vec<u8> = Vec::with_capacity(pixel_count * 4);
        for (i, &idx) in tile.pixels.iter().enumerate() {
            let color = palette.color(idx);
            rgba.push(color.r);
            rgba.push(color.g);
            rgba.push(color.b);

            if idx == 0 {
                let inside = is_inside_diamond(
                    (i as u32) % tile.pixel_width,
                    (i as u32) / tile.pixel_width,
                    self.tile_width,
                    self.tile_height,
                    tile.offset_x,
                    tile.offset_y,
                );
                rgba.push(if inside { 255 } else { 0 });
            } else {
                rgba.push(255);
            }
        }
        Ok(rgba)
    }
}

fn diamond_row_width_at(j: u32, tile_height: u32) -> u32 {
    if j >= tile_height {
        return 0;
    }

    let a: u32 = j + 1;
    let b: u32 = tile_height - 1 - j;
    tmp_decode::DIAMOND_WIDTH_STEP * a.min(b)
}

fn is_inside_diamond(
    px: u32,
    py: u32,
    tile_width: u32,
    tile_height: u32,
    offset_x: i32,
    offset_y: i32,
) -> bool {

    let dx: i32 = px as i32 + offset_x;
    let dy: i32 = py as i32 + offset_y;

    if dx < 0 || dy < 0 || dx >= tile_width as i32 || dy >= tile_height as i32 {
        return false;
    }

    let j: u32 = dy as u32;
    let row_width: u32 = diamond_row_width_at(j, tile_height);
    if row_width == 0 {
        return false;
    }

    let x_start: u32 = (tile_width - row_width) / 2;
    let x: u32 = dx as u32;
    x >= x_start && x < x_start + row_width
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::*;
    use crate::assets::tmp_decode::{DIAMOND_INITIAL_WIDTH, DIAMOND_WIDTH_STEP};

    fn diamond_pixel_count(tile_height: u32) -> usize {
        let mut total: usize = 0;
        let mut w: u32 = DIAMOND_INITIAL_WIDTH;
        let half_minus_one: u32 = tile_height / 2 - 1;
        for j in 0..tile_height {
            total += w as usize;
            if j < half_minus_one {
                w += DIAMOND_WIDTH_STEP;
            } else {
                w = w.saturating_sub(DIAMOND_WIDTH_STEP);
            }
        }
        total
    }

    fn make_test_tmp() -> Vec<u8> {
        let (tw, th): (u32, u32) = (8, 4);
        let dpixels: usize = diamond_pixel_count(th);
        let mut data: Vec<u8> = Vec::new();

        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&tw.to_le_bytes());
        data.extend_from_slice(&th.to_le_bytes());

        data.extend_from_slice(&((TMP_HEADER_SIZE + 4) as u32).to_le_bytes());

        data.extend_from_slice(&[0u8; 20]);
        data.extend_from_slice(&0i32.to_le_bytes());
        data.extend_from_slice(&0i32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        data.push(5);
        data.push(1);
        data.push(0);
        data.extend_from_slice(&[100, 120, 80]);
        data.extend_from_slice(&[90, 110, 70]);
        data.extend_from_slice(&[0u8; 3]);

        for i in 0..dpixels {
            data.push((i as u8) + 1);
        }
        data.extend_from_slice(&vec![0u8; dpixels]);
        data
    }

    fn draw_height_headers(slots: &[Option<(i32, i32)>]) -> Vec<u8> {
        let mut data = vec![0; TMP_HEADER_SIZE + slots.len() * 4];
        data[0..4].copy_from_slice(&(slots.len() as u32).to_le_bytes());
        data[4..8].copy_from_slice(&1u32.to_le_bytes());
        data[8..12].copy_from_slice(&60u32.to_le_bytes());
        data[12..16].copy_from_slice(&30u32.to_le_bytes());
        for (index, slot) in slots.iter().enumerate() {
            let Some((stored_y, extra_y)) = slot else {
                continue;
            };
            let offset = data.len();
            let entry = TMP_HEADER_SIZE + index * 4;
            data[entry..entry + 4].copy_from_slice(&(offset as u32).to_le_bytes());
            data.resize(offset + 52, 0);
            data[offset + 4..offset + 8].copy_from_slice(&stored_y.to_le_bytes());
            data[offset + 24..offset + 28].copy_from_slice(&extra_y.to_le_bytes());
            data[offset + 36..offset + 40].copy_from_slice(&1u32.to_le_bytes());
        }
        data
    }

    #[test]
    fn native_draw_heights_read_sparse_slots_and_36_37_without_image_planes() {
        let mut data = draw_height_headers(&[Some((100, 94)), None, Some((100, 93))]);
        assert_eq!(
            TmpFile::draw_heights_from_bytes(&data).unwrap(),
            [36, 30, 37]
        );
        assert!(TmpFile::from_bytes(&data).is_err(), "fixture has no pixels");

        let offset = read_u32_le(&data, TMP_HEADER_SIZE).unwrap() as usize;
        data[offset + 36..offset + 40].copy_from_slice(&6u32.to_le_bytes());
        assert_eq!(
            TmpFile::draw_heights_from_bytes(&data).unwrap(),
            [30, 30, 37]
        );
    }

    #[test]
    fn native_draw_height_uses_stored_origin_not_extra_bottom_or_decoded_union() {
        for (stored_y, extra_y, native_height) in [(100, 94, 36), (100, 93, 37), (-20, -27, 37)] {
            let mut data = draw_height_headers(&[Some((stored_y, extra_y))]);
            let offset = read_u32_le(&data, TMP_HEADER_SIZE).unwrap() as usize;
            let diamond_bytes = diamond_pixel_count(30);
            data[offset + 8..offset + 12]
                .copy_from_slice(&((52 + diamond_bytes) as u32).to_le_bytes());
            data[offset + 28..offset + 32].copy_from_slice(&1u32.to_le_bytes());
            data[offset + 32..offset + 36].copy_from_slice(&80u32.to_le_bytes());
            data.extend(std::iter::repeat_n(1, diamond_bytes));
            data.extend(std::iter::repeat_n(2, 80));

            let decoded = TmpFile::from_bytes(&data).expect("valid diamond and extra planes");
            let tile = decoded.tiles[0].as_ref().unwrap();
            assert_eq!(tile.pixel_height, 80, "the union includes the extra bottom");
            assert_eq!(tile.offset_y, extra_y - stored_y);
            assert_eq!(
                TmpFile::draw_heights_from_bytes(&data).unwrap(),
                [native_height]
            );
        }
    }

    #[test]
    fn native_draw_height_reader_rejects_corrupt_headers_and_cell_offsets() {
        let valid = draw_height_headers(&[Some((0, -7))]);
        let mut corrupt = vec![
            Vec::new(),
            vec![0; 15],
            valid[..19].to_vec(),
            valid[..valid.len() - 1].to_vec(),
        ];
        for (offset, value) in [(0, 0u32), (4, 0), (0, 256), (4, 256), (16, u32::MAX)] {
            let mut data = valid.clone();
            data[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
            corrupt.push(data);
        }
        for (index, data) in corrupt.iter().enumerate() {
            assert!(
                TmpFile::draw_heights_from_bytes(data).is_err(),
                "corrupt fixture {index}"
            );
        }
    }

    #[test]
    fn tile_corners_bake_transparent_even_when_palette_has_no_alpha() {
        let tmp = TmpFile::from_bytes(&make_test_tmp()).expect("parse");
        let pal = Palette::from_bytes(&vec![21u8; 768]).expect("palette");
        assert_eq!(
            pal.color(0).a,
            255,
            "fixture guard: palette carries no alpha"
        );

        let rgba = tmp.tile_to_rgba(0, &pal).expect("convert");

        assert_eq!(rgba[3], 0, "corner (0,0) must be transparent");
        assert_eq!(rgba[7], 0, "corner (1,0) must be transparent");

        assert_eq!(rgba[2 * 4 + 3], 255, "diamond pixel stays opaque");
    }

    #[test]
    fn a_raw_magenta_palette_entry_inside_the_diamond_draws_opaque() {
        let tmp = TmpFile::from_bytes(&make_test_tmp()).expect("parse");
        let mut pal_data: Vec<u8> = vec![0u8; 768];
        pal_data[3..6].copy_from_slice(&[63, 0, 63]);
        let palette = Palette::from_bytes(&pal_data).expect("palette");

        let rgba = tmp.tile_to_rgba(0, &palette).expect("convert");

        assert_eq!(&rgba[2 * 4..3 * 4], &[252, 0, 252, 255]);
    }

    #[test]
    fn test_parse_tmp_basic() {
        let tmp: TmpFile = TmpFile::from_bytes(&make_test_tmp()).expect("Should parse");
        assert_eq!(tmp.template_width, 1);
        assert_eq!(tmp.template_height, 1);
        assert_eq!(tmp.tile_width, 8);
        assert_eq!(tmp.tile_height, 4);
        assert_eq!(tmp.tiles.len(), 1);
        let tile: &TmpTile = tmp.tiles[0].as_ref().unwrap();
        assert_eq!(tile.height, 5);
        assert_eq!(tile.terrain_type, 1);
        assert_eq!(tile.pixel_width, 8);
        assert_eq!(tile.pixel_height, 4);
    }

    #[test]
    fn test_tmp_tile_diamond_pixels() {
        let tmp: TmpFile = TmpFile::from_bytes(&make_test_tmp()).expect("Should parse");
        let tile: &TmpTile = tmp.tiles[0].as_ref().unwrap();
        assert_eq!(tile.pixels.len(), 32);

        assert_eq!(tile.pixels[2], 1);
        assert_eq!(tile.pixels[5], 4);

        assert_eq!(tile.pixels[8], 5);
        assert_eq!(tile.pixels[15], 12);

        assert_eq!(tile.pixels[18], 13);

        assert_eq!(tile.pixels[0], 0);
        assert_eq!(tile.pixels[6], 0);
    }

    #[test]
    fn gsi_02_11_rejects_high_byte_template_count_disagreement() {
        let mut data: Vec<u8> = make_test_tmp();

        data[1] = 1;

        let error: AssetError = TmpFile::from_bytes(&data).unwrap_err();
        assert!(
            error.to_string().contains("disagrees with low-byte count"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn gsi_02_11_rejects_nonzero_dimension_high_bytes() {
        let mut data: Vec<u8> = vec![0; TMP_HEADER_SIZE];
        data[0..4].copy_from_slice(&256u32.to_le_bytes());
        data[4..8].copy_from_slice(&0u32.to_le_bytes());
        data[8..12].copy_from_slice(&8u32.to_le_bytes());
        data[12..16].copy_from_slice(&4u32.to_le_bytes());

        let error: AssetError = TmpFile::from_bytes(&data).unwrap_err();
        assert!(
            error.to_string().contains("nonzero high bytes"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn gsi_02_11_preserves_sparse_empty_tile_offset() {
        let (tw, th): (u32, u32) = (8, 4);
        let dpixels: usize = diamond_pixel_count(th);
        let mut data: Vec<u8> = Vec::new();

        data.extend_from_slice(&2u32.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&tw.to_le_bytes());
        data.extend_from_slice(&th.to_le_bytes());

        data.extend_from_slice(&((TMP_HEADER_SIZE + 8) as u32).to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());

        data.extend_from_slice(&[0u8; 20]);
        data.extend_from_slice(&0i32.to_le_bytes());
        data.extend_from_slice(&0i32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&[0u8; 3]);
        data.extend_from_slice(&[0u8; 6]);
        data.extend_from_slice(&[0u8; 3]);
        data.extend_from_slice(&vec![1u8; dpixels]);
        data.extend_from_slice(&vec![0u8; dpixels]);

        let tmp: TmpFile = TmpFile::from_bytes(&data).expect("Should parse");
        assert_eq!(tmp.tiles.len(), 2);
        assert!(tmp.tiles[0].is_some());
        assert!(tmp.tiles[1].is_none());
    }

    #[test]
    fn test_diamond_row_width_at_standard_60x30() {

        assert_eq!(diamond_row_width_at(0, 30), 4);

        assert_eq!(diamond_row_width_at(14, 30), 60);

        assert_eq!(diamond_row_width_at(15, 30), 56);

        assert_eq!(diamond_row_width_at(28, 30), 4);

        assert_eq!(diamond_row_width_at(29, 30), 0);

        assert_eq!(diamond_row_width_at(30, 30), 0);
    }

    #[test]
    fn gsi_02_11_index_zero_inside_diamond_is_opaque() {

        let (tw, th): (u32, u32) = (8, 4);
        let dpixels: usize = diamond_pixel_count(th);
        let mut data: Vec<u8> = Vec::new();
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&tw.to_le_bytes());
        data.extend_from_slice(&th.to_le_bytes());
        data.extend_from_slice(&((TMP_HEADER_SIZE + 4) as u32).to_le_bytes());
        data.extend_from_slice(&[0u8; 20]);
        data.extend_from_slice(&0i32.to_le_bytes());
        data.extend_from_slice(&0i32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        data.push(0);
        data.push(0);
        data.push(0);
        data.extend_from_slice(&[0u8; 6]);
        data.extend_from_slice(&[0u8; 3]);

        data.extend_from_slice(&vec![0u8; dpixels]);
        data.extend_from_slice(&vec![0u8; dpixels]);

        let tmp: TmpFile = TmpFile::from_bytes(&data).expect("Should parse");

        let palette: Palette = Palette::from_bytes(&vec![0u8; 768]).expect("palette");
        let rgba: Vec<u8> = tmp.tile_to_rgba(0, &palette).expect("Should convert");

        let inside_alpha: u8 = rgba[2 * 4 + 3];
        assert_eq!(inside_alpha, 255, "index 0 inside diamond should be opaque");

        let outside_alpha: u8 = rgba[3];
        assert_eq!(
            outside_alpha, 0,
            "index 0 outside diamond should be transparent"
        );
    }
}
