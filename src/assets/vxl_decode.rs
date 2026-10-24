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
use crate::assets::vxl_file::VxlVoxel;

pub(crate) fn read_null_string(bytes: &[u8]) -> String {
    let end: usize = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).to_string()
}

pub(crate) fn decode_limb_voxels(
    data: &[u8],
    body_start: usize,
    span_start_off: u32,
    span_end_off: u32,
    data_span_off: u32,
    size_x: u8,
    size_y: u8,
    size_z: u8,
) -> Result<Vec<VxlVoxel>, AssetError> {
    let col_count: usize = size_x as usize * size_y as usize;

    let column_table = |offset: u32| -> Option<&[[u8; 4]]> {
        let start = body_start.checked_add(offset as usize)?;
        data.get(start..)?.as_chunks::<4>().0.get(..col_count)
    };

    let (Some(start_table), Some(_end_table), Some(data_base)) = (
        column_table(span_start_off),
        column_table(span_end_off),
        body_start.checked_add(data_span_off as usize),
    ) else {
        return Err(AssetError::InvalidVxlFile {
            reason: format!(
                "Column offset tables extend past file end (start={}, end={}, cols={}, file={})",
                span_start_off,
                span_end_off,
                col_count,
                data.len()
            ),
        });
    };

    let mut voxels: Vec<VxlVoxel> = Vec::new();

    for (col_idx, col_start) in start_table.iter().enumerate() {
        let x: u8 = (col_idx % size_x as usize) as u8;
        let y: u8 = (col_idx / size_x as usize) as u8;

        let col_start: i32 = i32::from_le_bytes(*col_start);

        if col_start < 0 {
            continue;
        }

        decode_column(
            data,
            data_base,
            col_start as usize,
            x,
            y,
            size_z,
            &mut voxels,
        )?;
    }

    Ok(voxels)
}

fn decode_column(
    data: &[u8],
    data_base: usize,
    col_offset: usize,
    x: u8,
    y: u8,
    size_z: u8,
    voxels: &mut Vec<VxlVoxel>,
) -> Result<(), AssetError> {

    let mut rest: &[u8] = data_base
        .checked_add(col_offset)
        .and_then(|pos| data.get(pos..))
        .unwrap_or_default();
    let mut z: u8 = 0;

    while z < size_z {

        let Some((&[z_skip, count], after_header)) =
            rest.split_first_chunk::<2>().filter(|_| rest.len() >= 3)
        else {
            break;
        };
        rest = after_header;

        z = z.saturating_add(z_skip);

        if count == 0 {

            rest = rest.get(1..).unwrap_or_default();
            continue;
        }

        let voxel_bytes: usize = count as usize * 2;
        let Some((span, after_span)) = rest.split_at_checked(voxel_bytes) else {
            return Err(AssetError::InvalidVxlFile {
                reason: format!(
                    "Voxel span needs {} bytes at offset {}, but file is {} bytes",
                    voxel_bytes,
                    data.len() - rest.len(),
                    data.len()
                ),
            });
        };
        voxels.reserve(usize::from(count));

        for (v, &[color_index, normal_index]) in (0..count).zip(span.as_chunks::<2>().0) {
            let vz: u8 = z.saturating_add(v);
            if vz < size_z {
                voxels.push(VxlVoxel {
                    x,
                    y,
                    z: vz,
                    color_index,
                    normal_index,
                });
            }
        }

        rest = after_span.get(1..).unwrap_or_default();

        z = z.saturating_add(count);
    }

    Ok(())
}
