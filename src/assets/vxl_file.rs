#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable,
        clippy::indexing_slicing
    )
)]

use crate::assets::error::AssetError;
use crate::assets::vxl_decode;
use crate::util::read_helpers::{read_f32_le, read_u32_le};

const VXL_MAGIC: &[u8; 16] = b"Voxel Animation\0";

const VXL_FILE_HEADER_SIZE: usize = 32;

const VXL_PALETTE_PAGE_SIZE: usize = 770;

const SECTION_HEADER_SIZE: usize = 28;

const SECTION_TAILER_SIZE: usize = 92;

#[derive(Debug, Clone, Copy)]
pub struct VxlVoxel {

    pub x: u8,

    pub y: u8,

    pub z: u8,

    pub color_index: u8,

    pub normal_index: u8,
}

#[derive(Debug)]
pub struct VxlLimb {

    pub name: String,

    pub scale: f32,

    pub bounds: [f32; 6],

    pub transform: [f32; 12],

    pub size_x: u8,

    pub size_y: u8,

    pub size_z: u8,

    pub normals_mode: u8,

    pub voxels: Vec<VxlVoxel>,

    pub native_spans: Option<VxlNativeSpans>,
}

#[derive(Debug, Clone)]
pub struct VxlNativeSpans {
    pub body: std::sync::Arc<[u8]>,
    pub start_offset: usize,
    pub end_offset: usize,
    pub data_offset: usize,
}

#[derive(Debug)]
pub struct VxlFile {

    pub limb_count: u32,

    pub body_size: u32,

    #[cfg(any(test, feature = "test-support"))]
    pub palette: Vec<[u8; 3]>,

    pub limbs: Vec<VxlLimb>,
}

impl VxlFile {

    pub fn from_bytes(data: &[u8]) -> Result<Self, AssetError> {
        let (
            Some(magic),
            Some(palette_count),
            Some(limb_count),
            Some(tailer_count),
            Some(body_size),
        ) = (
            data.first_chunk::<16>(),
            read_u32_le(data, 16),
            read_u32_le(data, 20),
            read_u32_le(data, 24),
            read_u32_le(data, 28),
        )
        else {
            return Err(AssetError::InvalidVxlFile {
                reason: format!(
                    "File too small for header: {} bytes (need {})",
                    data.len(),
                    VXL_FILE_HEADER_SIZE
                ),
            });
        };

        if magic != VXL_MAGIC {
            return Err(AssetError::InvalidVxlFile {
                reason: "Missing 'Voxel Animation' magic string".to_string(),
            });
        }

        if limb_count == 0 {
            return Err(AssetError::InvalidVxlFile {
                reason: "Limb count is zero".to_string(),
            });
        }

        let layout = || {
            let palette_size = (palette_count as usize).checked_mul(VXL_PALETTE_PAGE_SIZE)?;
            let sections_start = VXL_FILE_HEADER_SIZE.checked_add(palette_size)?;
            let headers_size = SECTION_HEADER_SIZE.checked_mul(limb_count as usize)?;
            let body_start = sections_start.checked_add(headers_size)?;
            let tailers_start = body_start.checked_add(body_size as usize)?;
            let tailers_size = SECTION_TAILER_SIZE.checked_mul(tailer_count as usize)?;
            let tailers_end = tailers_start.checked_add(tailers_size)?;
            let body = data.get(body_start..tailers_start)?;
            (tailers_end <= data.len()).then_some((sections_start, body_start, tailers_start, body))
        };
        let Some((sections_start, body_start, tailers_start, body)) = layout() else {
            return Err(AssetError::InvalidVxlFile {
                reason: format!(
                    "File too small: {} bytes for {} limbs, {} tailers, a body of {} bytes, \
                     palette_count={}",
                    data.len(),
                    limb_count,
                    tailer_count,
                    body_size,
                    palette_count
                ),
            });
        };

        #[cfg(any(test, feature = "test-support"))]
        let palette: Vec<[u8; 3]> = data
            .get(VXL_FILE_HEADER_SIZE + 1..)
            .filter(|_| palette_count >= 1)
            .map(|page| page.as_chunks::<3>().0.iter().take(256).copied().collect())
            .unwrap_or_default();

        let native_body: std::sync::Arc<[u8]> = std::sync::Arc::from(body);

        let mut limbs: Vec<VxlLimb> = Vec::with_capacity(limb_count as usize);
        for i in 0..limb_count as usize {
            let limb: VxlLimb = parse_limb(
                data,
                i,
                tailer_count,
                sections_start,
                body_start,
                tailers_start,
                &native_body,
            )?;
            limbs.push(limb);
        }

        Ok(VxlFile {
            limb_count,
            body_size,
            #[cfg(any(test, feature = "test-support"))]
            palette,
            limbs,
        })
    }
}

struct SectionTailer {
    span_start_off: u32,
    span_end_off: u32,
    data_span_off: u32,
    scale: f32,
    transform: [f32; 12],
    bounds: [f32; 6],
    size_x: u8,
    size_y: u8,
    size_z: u8,
    normals_mode: u8,
}

impl SectionTailer {

    fn parse(bytes: &[u8]) -> Option<Self> {
        let mut transform: [f32; 12] = [0.0; 12];
        for (k, slot) in transform.iter_mut().enumerate() {
            *slot = read_f32_le(bytes, 16 + k * 4)?;
        }
        let mut bounds: [f32; 6] = [0.0; 6];
        for (k, slot) in bounds.iter_mut().enumerate() {
            *slot = read_f32_le(bytes, 64 + k * 4)?;
        }
        let &[size_x, size_y, size_z, normals_mode] = bytes.get(88..)?.first_chunk::<4>()?;
        Some(Self {
            span_start_off: read_u32_le(bytes, 0)?,
            span_end_off: read_u32_le(bytes, 4)?,
            data_span_off: read_u32_le(bytes, 8)?,
            scale: read_f32_le(bytes, 12)?,
            transform,
            bounds,
            size_x,
            size_y,
            size_z,
            normals_mode,
        })
    }
}

fn parse_limb(
    data: &[u8],
    index: usize,
    tailer_count: u32,
    sections_start: usize,
    body_start: usize,
    tailers_start: usize,
    native_body: &std::sync::Arc<[u8]>,
) -> Result<VxlLimb, AssetError> {
    let past_the_file = || AssetError::InvalidVxlFile {
        reason: format!("Limb {index} lies past the end of the file"),
    };

    let header: &[u8] = sections_start
        .checked_add(index * SECTION_HEADER_SIZE)
        .and_then(|hdr_off| data.get(hdr_off..))
        .ok_or_else(past_the_file)?;
    let name: String =
        vxl_decode::read_null_string(header.first_chunk::<16>().ok_or_else(past_the_file)?);
    let limb_number: u32 = read_u32_le(header, 16).ok_or_else(past_the_file)?;
    if limb_number >= tailer_count {
        return Err(AssetError::InvalidVxlFile {
            reason: format!(
                "Limb header {} selects tailer {}, but tailer_count is {}",
                index, limb_number, tailer_count
            ),
        });
    }

    let SectionTailer {
        span_start_off,
        span_end_off,
        data_span_off,
        scale,
        transform,
        bounds,
        size_x,
        size_y,
        size_z,
        normals_mode,
    } = tailers_start
        .checked_add(limb_number as usize * SECTION_TAILER_SIZE)
        .and_then(|tail_off| data.get(tail_off..))
        .and_then(SectionTailer::parse)
        .ok_or_else(past_the_file)?;

    let voxels: Vec<VxlVoxel> = vxl_decode::decode_limb_voxels(
        data,
        body_start,
        span_start_off,
        span_end_off,
        data_span_off,
        size_x,
        size_y,
        size_z,
    )?;

    Ok(VxlLimb {
        name,
        scale,
        bounds,
        transform,
        size_x,
        size_y,
        size_z,
        normals_mode,
        voxels,
        native_spans: Some(VxlNativeSpans {
            body: std::sync::Arc::clone(native_body),
            start_offset: span_start_off as usize,
            end_offset: span_end_off as usize,
            data_offset: data_span_off as usize,
        }),
    })
}

#[cfg_attr(
    not(test),
    expect(
        clippy::indexing_slicing,
        reason = "a test fixture writing into the buffer it just built"
    )
)]
#[cfg(any(test, feature = "test-support"))]
pub fn minimal_test_vxl() -> Vec<u8> {
    let mut data: Vec<u8> = Vec::new();

    data.extend_from_slice(b"Voxel Animation\0");
    data.extend_from_slice(&1u32.to_le_bytes());
    data.extend_from_slice(&1u32.to_le_bytes());
    data.extend_from_slice(&1u32.to_le_bytes());
    let body_size_offset: usize = data.len();
    data.extend_from_slice(&0u32.to_le_bytes());

    data.push(0);
    data.extend_from_slice(&[128u8; 768]);
    data.push(0);
    assert_eq!(data.len(), VXL_FILE_HEADER_SIZE + VXL_PALETTE_PAGE_SIZE);

    data.extend_from_slice(b"body\0\0\0\0\0\0\0\0\0\0\0\0");
    data.extend_from_slice(&[0u8; 12]);

    let body_start: usize = data.len();

    let span_start_pos: usize = data.len() - body_start;
    data.extend_from_slice(&0i32.to_le_bytes());
    data.extend_from_slice(&(-1i32).to_le_bytes());
    data.extend_from_slice(&(-1i32).to_le_bytes());
    data.extend_from_slice(&7i32.to_le_bytes());

    let span_end_pos: usize = data.len() - body_start;
    data.extend_from_slice(&[0u8; 16]);

    let data_span_pos: usize = data.len() - body_start;

    data.push(0);
    data.push(2);
    data.push(10);
    data.push(20);
    data.push(11);
    data.push(21);
    data.push(2);

    data.push(1);
    data.push(1);
    data.push(50);
    data.push(60);
    data.push(1);

    let body_size: u32 = (data.len() - body_start) as u32;
    let bs: [u8; 4] = body_size.to_le_bytes();
    data[body_size_offset..body_size_offset + 4].copy_from_slice(&bs);

    data.extend_from_slice(&(span_start_pos as u32).to_le_bytes());
    data.extend_from_slice(&(span_end_pos as u32).to_le_bytes());
    data.extend_from_slice(&(data_span_pos as u32).to_le_bytes());
    data.extend_from_slice(&1.0f32.to_le_bytes());

    for k in 0..12 {
        let v: f32 = if k == 0 || k == 4 || k == 8 { 1.0 } else { 0.0 };
        data.extend_from_slice(&v.to_le_bytes());
    }

    for &v in &[0.0f32, 0.0, 0.0, 2.0, 2.0, 2.0] {
        data.extend_from_slice(&v.to_le_bytes());
    }
    data.push(2);
    data.push(2);
    data.push(2);
    data.push(4);
    data
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::*;

    fn make_test_vxl_with_nonidentity_tailer() -> Vec<u8> {
        let mut data = minimal_test_vxl();
        data[24..28].copy_from_slice(&2u32.to_le_bytes());

        let section_header_start = VXL_FILE_HEADER_SIZE + VXL_PALETTE_PAGE_SIZE;
        data[section_header_start + 16..section_header_start + 20]
            .copy_from_slice(&1u32.to_le_bytes());

        let first_tailer_start = data.len() - SECTION_TAILER_SIZE;
        let second_tailer = data[first_tailer_start..].to_vec();
        data.extend_from_slice(&second_tailer);

        let second_tailer_start = first_tailer_start + SECTION_TAILER_SIZE;
        data[second_tailer_start + 12..second_tailer_start + 16]
            .copy_from_slice(&2.5f32.to_le_bytes());
        data[second_tailer_start + 91] = 2;
        data
    }

    #[test]
    fn test_parse_vxl_basic() {
        let vxl: VxlFile = VxlFile::from_bytes(&minimal_test_vxl()).expect("Should parse");
        assert_eq!(vxl.limb_count, 1);
        assert_eq!(vxl.limbs.len(), 1);
        let limb: &VxlLimb = &vxl.limbs[0];
        assert_eq!(limb.name, "body");
        assert_eq!(limb.size_x, 2);
        assert_eq!(limb.size_y, 2);
        assert_eq!(limb.size_z, 2);
        assert_eq!(limb.normals_mode, 4);
        assert!((limb.scale - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn header_limb_number_selects_independent_tailer_array() {
        let vxl = VxlFile::from_bytes(&make_test_vxl_with_nonidentity_tailer())
            .expect("header 0 should select tailer 1 even when the counts differ");
        assert_eq!(vxl.limbs.len(), 1);
        assert!((vxl.limbs[0].scale - 2.5).abs() < f32::EPSILON);
        assert_eq!(vxl.limbs[0].normals_mode, 2);
        assert_eq!(vxl.limbs[0].voxels.len(), 3);
    }

    #[test]
    fn rejects_header_limb_number_outside_tailer_array() {
        let mut data = make_test_vxl_with_nonidentity_tailer();
        let section_header_start = VXL_FILE_HEADER_SIZE + VXL_PALETTE_PAGE_SIZE;
        data[section_header_start + 16..section_header_start + 20]
            .copy_from_slice(&2u32.to_le_bytes());

        let err = VxlFile::from_bytes(&data).expect_err("tailer index 2 is out of range");
        assert!(
            err.to_string()
                .contains("Limb header 0 selects tailer 2, but tailer_count is 2"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn test_voxel_span_decode() {
        let vxl: VxlFile = VxlFile::from_bytes(&minimal_test_vxl()).expect("Should parse");
        let limb: &VxlLimb = &vxl.limbs[0];
        assert_eq!(limb.voxels.len(), 3);

        assert_eq!(limb.voxels[0].x, 0);
        assert_eq!(limb.voxels[0].y, 0);
        assert_eq!(limb.voxels[0].z, 0);
        assert_eq!(limb.voxels[0].color_index, 10);
        assert_eq!(limb.voxels[0].normal_index, 20);
        assert_eq!(limb.voxels[1].z, 1);
        assert_eq!(limb.voxels[1].color_index, 11);
        assert_eq!(limb.voxels[2].x, 1);
        assert_eq!(limb.voxels[2].y, 1);
        assert_eq!(limb.voxels[2].z, 1);
        assert_eq!(limb.voxels[2].color_index, 50);
    }

    #[test]
    fn test_reject_bad_magic() {
        let mut data: Vec<u8> = minimal_test_vxl();
        data[0] = b'X';
        assert!(VxlFile::from_bytes(&data).is_err());
    }

    #[test]
    fn test_variable_palette_count() {
        let data: Vec<u8> = make_test_vxl_with_palette_count(2);
        let vxl: VxlFile = VxlFile::from_bytes(&data).expect("Should parse 2-page palette VXL");
        assert_eq!(vxl.limb_count, 1);

        assert_eq!(vxl.palette.len(), 256);

        let limb: &VxlLimb = &vxl.limbs[0];
        assert_eq!(limb.size_x, 2);
        assert_eq!(limb.size_y, 2);
        assert_eq!(limb.size_z, 2);
    }

    fn make_test_vxl_with_palette_count(palette_count: u32) -> Vec<u8> {
        let mut data: Vec<u8> = Vec::new();

        data.extend_from_slice(b"Voxel Animation\0");
        data.extend_from_slice(&palette_count.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes());
        let body_size_offset: usize = data.len();
        data.extend_from_slice(&0u32.to_le_bytes());

        for page in 0..palette_count {
            data.push(0);

            let fill: u8 = (page + 1) as u8 * 32;
            data.extend_from_slice(&[fill; 768]);
            data.push(0);
        }

        data.extend_from_slice(b"body\0\0\0\0\0\0\0\0\0\0\0\0");
        data.extend_from_slice(&[0u8; 12]);

        let body_start: usize = data.len();

        let span_start_pos: usize = data.len() - body_start;
        data.extend_from_slice(&0i32.to_le_bytes());
        data.extend_from_slice(&(-1i32).to_le_bytes());
        data.extend_from_slice(&(-1i32).to_le_bytes());
        data.extend_from_slice(&7i32.to_le_bytes());
        let span_end_pos: usize = data.len() - body_start;
        data.extend_from_slice(&[0u8; 16]);
        let data_span_pos: usize = data.len() - body_start;
        data.push(0);
        data.push(2);
        data.push(10);
        data.push(20);
        data.push(11);
        data.push(21);
        data.push(2);
        data.push(1);
        data.push(1);
        data.push(50);
        data.push(60);
        data.push(1);

        let body_size: u32 = (data.len() - body_start) as u32;
        let bs: [u8; 4] = body_size.to_le_bytes();
        data[body_size_offset..body_size_offset + 4].copy_from_slice(&bs);

        data.extend_from_slice(&(span_start_pos as u32).to_le_bytes());
        data.extend_from_slice(&(span_end_pos as u32).to_le_bytes());
        data.extend_from_slice(&(data_span_pos as u32).to_le_bytes());
        data.extend_from_slice(&1.0f32.to_le_bytes());
        for k in 0..12 {
            let v: f32 = if k == 0 || k == 4 || k == 8 { 1.0 } else { 0.0 };
            data.extend_from_slice(&v.to_le_bytes());
        }
        for &v in &[0.0f32, 0.0, 0.0, 2.0, 2.0, 2.0] {
            data.extend_from_slice(&v.to_le_bytes());
        }
        data.push(2);
        data.push(2);
        data.push(2);
        data.push(4);
        data
    }
}
