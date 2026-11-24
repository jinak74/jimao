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
use crate::assets::tmp_file::TmpTile;
use crate::util::read_helpers::{read_i32_le, read_u32_le};

const TILE_HEADER_SIZE: usize = 52;

const MAX_DECODED_TILE_BYTES: usize = 64 * 1024 * 1024;

const MAX_DECODED_TILE_SIDE: u32 = 2048;

const FLAG_HAS_EXTRA_DATA: u32 = 0x01;

const FLAG_HAS_Z_DATA: u32 = 0x02;

const FLAG_HAS_DAMAGED_DATA: u32 = 0x04;

pub(crate) const DIAMOND_INITIAL_WIDTH: u32 = 4;

pub(crate) const DIAMOND_WIDTH_STEP: u32 = 4;

struct TileHeader {
    stored_x: i32,
    stored_y: i32,
    extra_data_offset: u32,
    z_data_offset: u32,
    extra_z_data_offset: u32,
    raw_extra_x: i32,
    raw_extra_y: i32,
    extra_width: u32,
    extra_height: u32,
    flags: u32,
    height: u8,
    terrain_type: u8,
    ramp_type: u8,
    radar_left: [u8; 3],
    radar_right: [u8; 3],
}

impl TileHeader {

    fn read(cell: &[u8]) -> Option<Self> {
        let header: &[u8] = cell.first_chunk::<TILE_HEADER_SIZE>()?;
        let &[
            height,
            terrain_type,
            ramp_type,
            left_r,
            left_g,
            left_b,
            right_r,
            right_g,
            right_b,
        ] = header.get(40..)?.first_chunk::<9>()?;
        Some(Self {
            stored_x: read_i32_le(header, 0)?,
            stored_y: read_i32_le(header, 4)?,
            extra_data_offset: read_u32_le(header, 8)?,
            z_data_offset: read_u32_le(header, 12)?,
            extra_z_data_offset: read_u32_le(header, 16)?,
            raw_extra_x: read_i32_le(header, 20)?,
            raw_extra_y: read_i32_le(header, 24)?,
            extra_width: read_u32_le(header, 28)?,
            extra_height: read_u32_le(header, 32)?,
            flags: read_u32_le(header, 36)?,
            height,
            terrain_type,
            ramp_type,
            radar_left: [left_r, left_g, left_b],
            radar_right: [right_r, right_g, right_b],
        })
    }
}

pub(crate) fn parse_tile_cell(
    data: &[u8],
    offset: usize,
    tile_width: u32,
    tile_height: u32,
) -> Result<TmpTile, AssetError> {
    parse_tile_cell_with_raster(data, offset, tile_width, tile_height, true)
}

pub(crate) fn read_tile_cell_simulation_metadata(
    data: &[u8],
    offset: usize,
    tile_width: u32,
    tile_height: u32,
) -> Result<super::tmp_file::TmpTileSimulationMetadata, AssetError> {
    let tile = parse_tile_cell_with_raster(data, offset, tile_width, tile_height, false)?;
    Ok(super::tmp_file::TmpTileSimulationMetadata {
        height: tile.height,
        terrain_type: tile.terrain_type,
        ramp_type: tile.ramp_type,
        relative_extra_y: tile.relative_extra_y,
        has_damaged_data: tile.has_damaged_data,
    })
}

fn parse_tile_cell_with_raster(
    data: &[u8],
    offset: usize,
    tile_width: u32,
    tile_height: u32,
    decode_raster: bool,
) -> Result<TmpTile, AssetError> {
    let Some(TileHeader {
        stored_x,
        stored_y,
        extra_data_offset,
        z_data_offset,
        extra_z_data_offset,
        raw_extra_x,
        raw_extra_y,
        extra_width,
        extra_height,
        flags,
        height,
        terrain_type,
        ramp_type,
        radar_left,
        radar_right,
    }) = data.get(offset..).and_then(TileHeader::read)
    else {
        return Err(AssetError::InvalidTmpFile {
            reason: format!(
                "Tile cell at offset {} extends past file end ({})",
                offset,
                data.len()
            ),
        });
    };

    let has_extra: bool = (flags & FLAG_HAS_EXTRA_DATA) != 0;
    let has_z_data: bool = (flags & FLAG_HAS_Z_DATA) != 0;
    let has_damaged_data: bool = (flags & FLAG_HAS_DAMAGED_DATA) != 0;
    let (extra_x, extra_y): (i32, i32) = if has_extra {
        (
            raw_extra_x.checked_sub(stored_x).ok_or_else(|| {
                invalid_tmp(format!(
                    "Extra X origin {} cannot be represented relative to stored tile X {}",
                    raw_extra_x, stored_x
                ))
            })?,
            raw_extra_y.checked_sub(stored_y).ok_or_else(|| {
                invalid_tmp(format!(
                    "Extra Y origin {} cannot be represented relative to stored tile Y {}",
                    raw_extra_y, stored_y
                ))
            })?,
        )
    } else {
        (0, 0)
    };

    let (pixel_width, pixel_height, offset_x, offset_y) = if has_extra {
        let min_x: i64 = 0i64.min(i64::from(extra_x));
        let min_y: i64 = 0i64.min(i64::from(extra_y));
        let max_x: i64 = i64::from(tile_width).max(i64::from(extra_x) + i64::from(extra_width));
        let max_y: i64 = i64::from(tile_height).max(i64::from(extra_y) + i64::from(extra_height));
        let pixel_width: u32 = u32::try_from(max_x - min_x).map_err(|_| {
            invalid_tmp(format!(
                "Tile plus extra X bounds [{}, {}) do not fit a decoded image",
                min_x, max_x
            ))
        })?;
        let pixel_height: u32 = u32::try_from(max_y - min_y).map_err(|_| {
            invalid_tmp(format!(
                "Tile plus extra Y bounds [{}, {}) do not fit a decoded image",
                min_y, max_y
            ))
        })?;
        (
            pixel_width,
            pixel_height,
            i32::try_from(min_x)
                .map_err(|_| invalid_tmp(format!("Decoded X origin {} does not fit i32", min_x)))?,
            i32::try_from(min_y)
                .map_err(|_| invalid_tmp(format!("Decoded Y origin {} does not fit i32", min_y)))?,
        )
    } else {
        (tile_width, tile_height, 0, 0)
    };

    if has_extra && (pixel_width > MAX_DECODED_TILE_SIDE || pixel_height > MAX_DECODED_TILE_SIDE) {
        return Err(invalid_tmp(format!(
            "Decoded tile dimensions {}x{} exceed {} px a side: the extra image's origin is nowhere near its tile",
            pixel_width, pixel_height, MAX_DECODED_TILE_SIDE
        )));
    }

    let diamond_bytes: usize = diamond_byte_count(tile_width, tile_height)?;
    let diamond_data: &[u8] = checked_cell_slice(
        data,
        offset,
        TILE_HEADER_SIZE as u32,
        diamond_bytes,
        "diamond color",
    )?;
    let z_data: Option<&[u8]> = if has_z_data {
        Some(checked_cell_slice(
            data,
            offset,
            z_data_offset,
            diamond_bytes,
            "diamond depth",
        )?)
    } else {
        None
    };
    let extra_pixel_count: usize = if has_extra {
        usize::try_from(extra_width)
            .ok()
            .and_then(|width| {
                usize::try_from(extra_height)
                    .ok()
                    .and_then(|height| width.checked_mul(height))
            })
            .ok_or_else(|| {
                invalid_tmp(format!(
                    "Extra dimensions {}x{} overflow their plane size",
                    extra_width, extra_height
                ))
            })?
    } else {
        0
    };
    let extra_data: &[u8] = if has_extra {
        checked_cell_slice(
            data,
            offset,
            extra_data_offset,
            extra_pixel_count,
            "extra color",
        )?
    } else {
        &[]
    };
    let extra_z_data: Option<&[u8]> = if has_extra && has_z_data {
        Some(checked_cell_slice(
            data,
            offset,
            extra_z_data_offset,
            extra_pixel_count,
            "extra depth",
        )?)
    } else {
        None
    };

    let buf_size: usize = usize::try_from(pixel_width)
        .ok()
        .and_then(|width| {
            usize::try_from(pixel_height)
                .ok()
                .and_then(|height| width.checked_mul(height))
        })
        .ok_or_else(|| {
            invalid_tmp(format!(
                "Decoded tile dimensions {}x{} overflow the pixel buffer",
                pixel_width, pixel_height
            ))
        })?;
    if buf_size > MAX_DECODED_TILE_BYTES {
        return Err(invalid_tmp(format!(
            "Decoded tile dimensions {}x{} exceed the {}-byte tile budget",
            pixel_width, pixel_height, MAX_DECODED_TILE_BYTES
        )));
    }
    let mut pixels = Vec::new();
    let mut depth = Vec::new();
    // 위에서 두 픽셀 평면의 경계와 길이를 검사했다. 복사본은 화면 표시에서만 사용한다.
    if decode_raster {
        pixels = zeroed_plane(buf_size, "color")?;
        depth = zeroed_plane(buf_size, "depth")?;

        unpack_diamond(
            diamond_data,
            tile_width,
            tile_height,
            &mut pixels,
            pixel_width,
            offset_x,
            offset_y,
        )?;

        if let Some(z_data) = z_data {
            unpack_diamond(
                z_data,
                tile_width,
                tile_height,
                &mut depth,
                pixel_width,
                offset_x,
                offset_y,
            )?;
        }

        if has_extra {
            overlay_extra(
                extra_data,
                extra_z_data,
                extra_x,
                extra_y,
                extra_width,
                extra_height,
                &mut pixels,
                &mut depth,
                pixel_width,
                offset_x,
                offset_y,
            )?;
        }
    }

    Ok(TmpTile {
        height,
        terrain_type,
        ramp_type,
        radar_left,
        radar_right,
        pixels,
        depth,
        pixel_width,
        pixel_height,
        relative_extra_y: extra_y,
        offset_x,
        offset_y,
        has_damaged_data,
    })
}

fn invalid_tmp(reason: String) -> AssetError {
    AssetError::InvalidTmpFile { reason }
}

fn zeroed_plane(len: usize, plane: &str) -> Result<Vec<u8>, AssetError> {
    let mut values: Vec<u8> = Vec::new();
    values.try_reserve_exact(len).map_err(|_| {
        invalid_tmp(format!(
            "Decoded {} plane of {} bytes cannot be allocated",
            plane, len
        ))
    })?;
    values.resize(len, 0);
    Ok(values)
}

fn checked_cell_slice<'a>(
    data: &'a [u8],
    cell_offset: usize,
    relative_offset: u32,
    len: usize,
    plane: &str,
) -> Result<&'a [u8], AssetError> {
    let relative_offset: usize = usize::try_from(relative_offset).map_err(|_| {
        invalid_tmp(format!(
            "Stored {} offset {} does not fit usize",
            plane, relative_offset
        ))
    })?;
    let start: usize = cell_offset.checked_add(relative_offset).ok_or_else(|| {
        invalid_tmp(format!(
            "Stored {} offset {} overflows cell base {}",
            plane, relative_offset, cell_offset
        ))
    })?;
    let end: usize = start.checked_add(len).ok_or_else(|| {
        invalid_tmp(format!(
            "Stored {} range at {} with length {} overflows",
            plane, start, len
        ))
    })?;
    data.get(start..end).ok_or_else(|| {
        invalid_tmp(format!(
            "Stored {} range {}..{} extends past file end {}",
            plane,
            start,
            end,
            data.len()
        ))
    })
}

fn diamond_byte_count(tile_width: u32, tile_height: u32) -> Result<usize, AssetError> {
    if tile_height < 2 {
        return Err(invalid_tmp(format!(
            "Tile height {} cannot contain a TMP diamond",
            tile_height
        )));
    }
    if let Some(counted) = diamond_byte_count_closed(tile_width, tile_height) {
        return counted;
    }
    diamond_byte_count_walk(tile_width, tile_height)
}

fn diamond_byte_count_closed(
    tile_width: u32,
    tile_height: u32,
) -> Option<Result<usize, AssetError>> {
    let step = u64::from(DIAMOND_WIDTH_STEP);
    let initial = u64::from(DIAMOND_INITIAL_WIDTH);
    let height = u64::from(tile_height);
    let half_minus_one = height / 2 - 1;
    let fail_row = u64::from(tile_width) / step;
    let budget = || {
        invalid_tmp(format!(
            "Tile {}x{} exceeds the {}-byte tile budget",
            tile_width, tile_height, MAX_DECODED_TILE_BYTES
        ))
    };
    if fail_row <= half_minus_one {
        let prefix = fail_row
            .checked_mul(fail_row.checked_add(1)?)?
            .checked_mul(2)?;
        if prefix > u64::try_from(MAX_DECODED_TILE_BYTES).ok()? {
            return Some(Err(budget()));
        }
        let width = u32::try_from(fail_row.checked_mul(step)?.checked_add(initial)?).ok()?;
        let row = u32::try_from(fail_row).ok()?;
        return Some(Err(invalid_tmp(format!(
            "Diamond row {} width {} exceeds tile width {}",
            row, width, tile_width
        ))));
    }
    let side = if height % 2 == 0 { height } else { height - 1 };
    let Some(total_bytes) = side.checked_mul(side) else {
        return Some(Err(budget()));
    };
    match usize::try_from(total_bytes) {
        Ok(total) if total > MAX_DECODED_TILE_BYTES => Some(Err(budget())),
        Ok(total) => Some(Ok(total)),
        Err(_) => Some(Err(budget())),
    }
}

fn diamond_byte_count_walk(tile_width: u32, tile_height: u32) -> Result<usize, AssetError> {
    let mut total: usize = 0;
    let mut row_width: u32 = DIAMOND_INITIAL_WIDTH;
    let half_minus_one: u32 = tile_height / 2 - 1;
    for j in 0..tile_height {
        if row_width > tile_width {
            return Err(invalid_tmp(format!(
                "Diamond row {} width {} exceeds tile width {}",
                j, row_width, tile_width
            )));
        }
        total = total
            .checked_add(row_width as usize)
            .ok_or_else(|| invalid_tmp("Diamond byte count overflow".to_string()))?;
        if total > MAX_DECODED_TILE_BYTES {
            return Err(invalid_tmp(format!(
                "Tile {}x{} exceeds the {}-byte tile budget",
                tile_width, tile_height, MAX_DECODED_TILE_BYTES
            )));
        }
        if j < half_minus_one {
            row_width = row_width
                .checked_add(DIAMOND_WIDTH_STEP)
                .ok_or_else(|| invalid_tmp("Diamond row width overflow".to_string()))?;
        } else {
            row_width = row_width.saturating_sub(DIAMOND_WIDTH_STEP);
        }
    }
    Ok(total)
}

fn unpack_diamond(
    data: &[u8],
    tile_width: u32,
    tile_height: u32,
    buf: &mut [u8],
    buf_width: u32,
    buf_origin_x: i32,
    buf_origin_y: i32,
) -> Result<(), AssetError> {
    let buf_width: usize = usize::try_from(buf_width)
        .map_err(|_| invalid_tmp("Decoded tile width does not fit usize".to_string()))?;
    if buf_width == 0 || !buf.len().is_multiple_of(buf_width) {
        return Err(invalid_tmp(format!(
            "Decoded pixel buffer length {} does not match width {}",
            buf.len(),
            buf_width
        )));
    }
    let buf_height: usize = buf.len() / buf_width;
    let mut read_pos: usize = 0;
    let mut row_width: u32 = DIAMOND_INITIAL_WIDTH;
    let half_minus_one: u32 = tile_height / 2 - 1;

    for j in 0..tile_height {
        if row_width > 0 {
            let source_end: usize = read_pos
                .checked_add(row_width as usize)
                .ok_or_else(|| invalid_tmp("Diamond source range overflow".to_string()))?;
            let source: &[u8] = data.get(read_pos..source_end).ok_or_else(|| {
                invalid_tmp(format!(
                    "Diamond row {} needs {} bytes at offset {}, but plane is {} bytes",
                    j,
                    row_width,
                    read_pos,
                    data.len()
                ))
            })?;
            let x_start: i64 = i64::from((tile_width - row_width) / 2) - i64::from(buf_origin_x);
            let y: i64 = i64::from(j) - i64::from(buf_origin_y);
            let x_end: i64 = x_start + i64::from(row_width);
            if x_start < 0 || y < 0 || x_end > buf_width as i64 || y >= buf_height as i64 {
                return Err(invalid_tmp(format!(
                    "Diamond row {} falls outside decoded {}x{} buffer",
                    j, buf_width, buf_height
                )));
            }
            let dest: usize = y as usize * buf_width + x_start as usize;
            let end: usize = dest + row_width as usize;
            buf[dest..end].copy_from_slice(source);
            read_pos = source_end;
        }

        if j < half_minus_one {
            row_width += DIAMOND_WIDTH_STEP;
        } else {
            row_width = row_width.saturating_sub(DIAMOND_WIDTH_STEP);
        }
    }

    Ok(())
}

fn overlay_extra(
    extra_data: &[u8],
    extra_z_data: Option<&[u8]>,
    extra_x: i32,
    extra_y: i32,
    extra_width: u32,
    extra_height: u32,
    pixels: &mut [u8],
    depth: &mut [u8],
    buf_width: u32,
    buf_origin_x: i32,
    buf_origin_y: i32,
) -> Result<(), AssetError> {
    let buf_width: usize = usize::try_from(buf_width)
        .map_err(|_| invalid_tmp("Decoded tile width does not fit usize".to_string()))?;
    if buf_width == 0 || pixels.len() != depth.len() || !pixels.len().is_multiple_of(buf_width) {
        return Err(invalid_tmp(
            "Decoded color/depth buffers have inconsistent dimensions".to_string(),
        ));
    }
    let buf_height: usize = pixels.len() / buf_width;
    let origin_x = i64::from(extra_x) - i64::from(buf_origin_x);
    let origin_y = i64::from(extra_y) - i64::from(buf_origin_y);
    let covered_x = origin_x + i64::from(extra_width);
    let covered_y = origin_y + i64::from(extra_height);
    let rect_inside = extra_width == 0
        || extra_height == 0
        || (origin_x >= 0
            && origin_y >= 0
            && covered_x <= buf_width as i64
            && covered_y <= buf_height as i64);
    if rect_inside && extra_width != 0 && extra_height != 0 {
        let origin_x = origin_x as usize;
        let mut dest_row = origin_y as usize * buf_width + origin_x;
        let mut src_row = 0usize;
        let row_bytes = extra_width as usize;
        for _ in 0..extra_height {
            let color = &extra_data[src_row..src_row + row_bytes];
            for (ex, &val) in color.iter().enumerate() {
                if val == 0 {
                    continue;
                }
                let dest = dest_row + ex;
                pixels[dest] = val;
                if let Some(extra_z_data) = extra_z_data {
                    depth[dest] = extra_z_data[src_row + ex];
                }
            }
            dest_row += buf_width;
            src_row += row_bytes;
        }
        return Ok(());
    }
    for ey in 0..extra_height {
        for ex in 0..extra_width {
            let src_idx: usize = ey as usize * extra_width as usize + ex as usize;
            let val: u8 = extra_data[src_idx];
            if val == 0 {
                continue;
            }
            let bx: i64 = i64::from(extra_x) + i64::from(ex) - i64::from(buf_origin_x);
            let by: i64 = i64::from(extra_y) + i64::from(ey) - i64::from(buf_origin_y);
            if bx < 0 || by < 0 || bx >= buf_width as i64 || by >= buf_height as i64 {
                return Err(invalid_tmp(format!(
                    "Extra pixel ({},{}) falls outside decoded {}x{} buffer",
                    ex, ey, buf_width, buf_height
                )));
            }
            let dest: usize = by as usize * buf_width + bx as usize;
            pixels[dest] = val;
            if let Some(extra_z_data) = extra_z_data {
                depth[dest] = extra_z_data[src_idx];
            }
        }
    }
    Ok(())
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::*;

    fn header_only_cell(extra: u32) -> Vec<u8> {
        let mut data = vec![0u8; TILE_HEADER_SIZE];
        data[36..40].copy_from_slice(&extra.to_le_bytes());
        data
    }

    #[test]
    fn a_far_extra_origin_is_refused_before_its_planes_are_reserved() {
        let mut data = header_only_cell(FLAG_HAS_EXTRA_DATA);
        data[20..24].copy_from_slice(&(-8000i32).to_le_bytes());
        data[24..28].copy_from_slice(&(-8000i32).to_le_bytes());
        data[28..32].copy_from_slice(&1u32.to_le_bytes());
        data[32..36].copy_from_slice(&1u32.to_le_bytes());
        let err = parse_tile_cell(&data, 0, 60, 30)
            .expect_err("an extra image thousands of pixels away must not decode");
        let AssetError::InvalidTmpFile { reason } = err else {
            panic!("expected a TMP parse error: {err:?}");
        };
        assert!(reason.contains("a side"), "unexpected reason: {reason}");
    }

    #[test]
    fn oversized_header_dimensions_reject_on_the_budget_not_an_allocation() {

        let data = header_only_cell(0);
        let err = parse_tile_cell(&data, 0, 0x1_0000, 0x1_0000)
            .expect_err("dimensions without payload must not decode");
        let AssetError::InvalidTmpFile { reason } = err else {
            panic!("expected a TMP parse error: {err:?}");
        };
        assert!(reason.contains("budget"), "unexpected reason: {reason}");
    }
}
