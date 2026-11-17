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
use crate::assets::shp_decode::decode_rle_frame;

const FORMAT_RLE_ZERO_BIT: u8 = 0x02;

#[derive(Debug)]
pub struct ShpFile {

    pub width: u16,

    pub height: u16,

    pub frames: Vec<ShpFrame>,
}

#[derive(Debug)]
pub struct ShpFrame {

    pub frame_x: u16,

    pub frame_y: u16,

    pub frame_width: u16,

    pub frame_height: u16,

    pub format: u8,

    pub radar_color: [u8; 3],

    pub pixels: Vec<u8>,
}

type FrameHeader = [u8; 24];

struct ShpHeaders<'a> {
    canvas: [u16; 2],
    frame_count: u16,
    frames: &'a [FrameHeader],
}

impl<'a> ShpHeaders<'a> {
    fn parse(data: &'a [u8]) -> Result<Self, AssetError> {
        let Some((
            &[
                zero_low,
                zero_high,
                width_low,
                width_high,
                height_low,
                height_high,
                count_low,
                count_high,
            ],
            table,
        )) = data.split_first_chunk::<8>()
        else {
            return Err(AssetError::InvalidShpHeader {
                reason: format!(
                    "File too small for header: {} bytes (need at least 8)",
                    data.len()
                ),
            });
        };

        let zero = u16::from_le_bytes([zero_low, zero_high]);
        if zero != 0 {
            return Err(AssetError::InvalidShpHeader {
                reason: format!(
                    "First two bytes should be 0 for SHP(TS) format, got {}",
                    zero
                ),
            });
        }

        let frame_count = u16::from_le_bytes([count_low, count_high]);
        let Some(frames) = table.as_chunks().0.get(..usize::from(frame_count)) else {
            return Err(AssetError::InvalidShpHeader {
                reason: format!(
                    "File too small for {} frame headers: {} bytes (need {})",
                    frame_count,
                    data.len(),
                    8 + usize::from(frame_count) * 24
                ),
            });
        };

        Ok(Self {
            canvas: [
                u16::from_le_bytes([width_low, width_high]),
                u16::from_le_bytes([height_low, height_high]),
            ],
            frame_count,
            frames,
        })
    }

    fn frame(&self, index: usize) -> Result<&'a FrameHeader, AssetError> {
        self.frames
            .get(index)
            .ok_or(AssetError::ShpFrameOutOfRange {
                index: index as u16,
                count: self.frame_count,
            })
    }
}

fn frame_rectangle(header: &FrameHeader) -> [u16; 4] {
    [
        u16::from_le_bytes([header[0], header[1]]),
        u16::from_le_bytes([header[2], header[3]]),
        u16::from_le_bytes([header[4], header[5]]),
        u16::from_le_bytes([header[6], header[7]]),
    ]
}

fn frame_radar_color(header: &FrameHeader) -> [u8; 3] {
    [header[12], header[13], header[14]]
}

impl ShpFile {

    pub fn frame_count_from_bytes(data: &[u8]) -> Result<u16, AssetError> {
        Ok(ShpHeaders::parse(data)?.frame_count)
    }

    pub fn canvas_size_from_bytes(data: &[u8]) -> Result<[u16; 2], AssetError> {
        Ok(ShpHeaders::parse(data)?.canvas)
    }

    pub fn frame_bounds_from_bytes(data: &[u8], index: usize) -> Result<[i32; 4], AssetError> {
        let headers = ShpHeaders::parse(data)?;
        Ok(headers.frames.get(index).map_or([0; 4], |header| {
            frame_rectangle(header).map(|word| i32::from(word as i16))
        }))
    }

    pub fn frame_radar_color_from_bytes(data: &[u8], index: usize) -> Result<[u8; 3], AssetError> {
        let headers = ShpHeaders::parse(data)?;
        Ok(headers.frames.get(index).map_or([0; 3], frame_radar_color))
    }

    pub fn from_bytes(data: &[u8]) -> Result<Self, AssetError> {
        Self::from_bytes_with_budget(data, None)
    }

    pub fn from_bytes_bounded(data: &[u8], max_pixels: usize) -> Result<Self, AssetError> {
        Self::from_bytes_with_budget(data, Some(max_pixels))
    }

    fn from_bytes_with_budget(data: &[u8], mut budget: Option<usize>) -> Result<Self, AssetError> {
        let headers = ShpHeaders::parse(data)?;
        let [width, height] = headers.canvas;
        let mut frames: Vec<ShpFrame> = Vec::with_capacity(headers.frames.len());
        for (i, header) in headers.frames.iter().enumerate() {
            if let Some(remaining) = &mut budget {
                let [_, _, wide, high] = frame_rectangle(header);
                *remaining = remaining
                    .checked_sub(usize::from(wide) * usize::from(high))
                    .ok_or_else(|| AssetError::ParseError {
                        format: "SHP".into(),
                        detail: "Decoded frames exceed the presentation pixel budget".into(),
                    })?;
            }
            frames.push(Self::frame_at(data, i, header)?);
        }
        Ok(ShpFile {
            width,
            height,
            frames,
        })
    }

    pub fn decode_frame(data: &[u8], index: usize) -> Result<Vec<u8>, AssetError> {
        let headers = ShpHeaders::parse(data)?;
        Ok(Self::frame_at(data, index, headers.frame(index)?)?.pixels)
    }

    pub fn encoded_frame_data(data: &[u8], index: usize) -> Result<&[u8], AssetError> {
        let headers = ShpHeaders::parse(data)?;
        Self::frame_data_at(data, index, headers.frame(index)?)
    }

    fn frame_data_at<'a>(
        data: &'a [u8],
        i: usize,
        header: &FrameHeader,
    ) -> Result<&'a [u8], AssetError> {

        let start = u32::from_le_bytes([header[20], header[21], header[22], header[23]]) as usize;
        if start == 0 {
            return Err(AssetError::ParseError {
                format: "SHP".to_string(),
                detail: format!("Frame {} is nonempty but has a zero data offset", i),
            });
        }
        data.get(start..)
            .filter(|bytes| !bytes.is_empty())
            .ok_or_else(|| AssetError::ParseError {
                format: "SHP".to_string(),
                detail: format!(
                    "Frame {} data offset {} is past end of file ({})",
                    i,
                    start,
                    data.len()
                ),
            })
    }

    fn frame_at(data: &[u8], i: usize, header: &FrameHeader) -> Result<ShpFrame, AssetError> {
        let [frame_x, frame_y, frame_width, frame_height] = frame_rectangle(header);

        let format: u8 = header[8];
        let radar_color: [u8; 3] = frame_radar_color(header);

        if frame_width == 0 || frame_height == 0 {
            return Ok(ShpFrame {
                frame_x,
                frame_y,
                frame_width,
                frame_height,
                format,
                radar_color,
                pixels: Vec::new(),
            });
        }

        let pixel_count: usize = frame_width as usize * frame_height as usize;
        let frame_slice = Self::frame_data_at(data, i, header)?;
        let pixels: Vec<u8> = if format & FORMAT_RLE_ZERO_BIT != 0 {
            decode_rle_frame(frame_slice, frame_width as usize, frame_height as usize)?
        } else {
            frame_slice
                .get(..pixel_count)
                .ok_or_else(|| AssetError::ParseError {
                    format: "SHP".to_string(),
                    detail: format!(
                        "Frame {} raw data extends past end of file ({} of {} bytes)",
                        i,
                        frame_slice.len(),
                        pixel_count
                    ),
                })?
                .to_vec()
        };

        Ok(ShpFrame {
            frame_x,
            frame_y,
            frame_width,
            frame_height,
            format,
            radar_color,
            pixels,
        })
    }

    pub fn frame_to_rgba(
        &self,
        frame_index: usize,
        palette: &Palette,
    ) -> Result<Vec<u8>, AssetError> {
        if frame_index >= self.frames.len() {
            return Err(AssetError::ShpFrameOutOfRange {
                index: frame_index as u16,
                count: self.frames.len() as u16,
            });
        }

        let frame: &ShpFrame = &self.frames[frame_index];
        let mut table = [[0u8; 4]; 256];
        for index in 0..256 {
            let color = palette.color(index as u8);
            table[index] = [
                color.r,
                color.g,
                color.b,
                if index == 0 { 0 } else { 255 },
            ];
        }
        let mut rgba = vec![0u8; frame.pixels.len() * 4];
        for (pixel, &palette_index) in rgba.as_chunks_mut::<4>().0.iter_mut().zip(&frame.pixels) {
            *pixel = table[usize::from(palette_index)];
        }

        Ok(rgba)
    }
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::*;

    #[test]
    fn frame_to_rgba_bakes_index_zero_transparent_even_when_palette_has_no_alpha() {
        let shp = ShpFile::from_bytes(&make_test_shp_raw()).expect("parse");

        let pal = Palette::from_bytes(&vec![21u8; 768]).expect("palette");
        assert_eq!(
            pal.color(0).a,
            255,
            "fixture guard: palette carries no alpha"
        );

        let rgba = shp.frame_to_rgba(0, &pal).expect("convert");
        assert_eq!(rgba[3], 255, "index 1 stays opaque");
        assert_eq!(rgba[7], 255, "index 2 stays opaque");
        assert_eq!(rgba[11], 255, "index 3 stays opaque");
        assert_eq!(
            rgba[15], 0,
            "index 0 must bake transparent regardless of palette alpha"
        );
    }

    fn make_test_shp_raw() -> Vec<u8> {
        let mut data: Vec<u8> = Vec::new();

        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&2u16.to_le_bytes());
        data.extend_from_slice(&2u16.to_le_bytes());
        data.extend_from_slice(&1u16.to_le_bytes());

        let data_offset: u32 = 8 + 24;
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&0u16.to_le_bytes());
        data.extend_from_slice(&2u16.to_le_bytes());
        data.extend_from_slice(&2u16.to_le_bytes());
        data.push(0x00);
        data.extend_from_slice(&[0u8; 3]);
        data.extend_from_slice(&[0x40, 0x80, 0xC0]);
        data.extend_from_slice(&[0u8; 5]);
        data.extend_from_slice(&data_offset.to_le_bytes());

        data.extend_from_slice(&[1, 2, 3, 0]);

        data
    }

    fn make_test_shp_with_format(format: u8, payload: &[u8]) -> Vec<u8> {
        let mut data = make_test_shp_raw();
        data[8 + 8] = format;
        data.truncate(8 + 24);
        data.extend_from_slice(payload);
        data
    }

    #[test]
    fn encoded_frame_view_preserves_rle_and_following_file_bytes() {
        let payload = [4, 0, 0, 2, 4, 0, 7, 8, 0xF1, 0x82];
        let data = make_test_shp_with_format(3, &payload);
        assert_eq!(ShpFile::decode_frame(&data, 0).unwrap(), [0, 0, 7, 8]);
        assert_eq!(ShpFile::encoded_frame_data(&data, 0).unwrap(), payload);
        assert!(ShpFile::encoded_frame_data(&data, 1).is_err());
        let mut invalid = data;
        invalid[28..32].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(ShpFile::encoded_frame_data(&invalid, 0).is_err());
    }

    #[test]
    fn frame_count_reader_validates_headers_without_decoding_pixels() {
        let mut data = make_test_shp_raw();
        data.truncate(8 + 24);

        assert_eq!(ShpFile::frame_count_from_bytes(&data).unwrap(), 1);
        assert!(
            ShpFile::from_bytes(&data).is_err(),
            "the full parser must still validate the missing pixel payload"
        );
    }

    #[test]
    fn frame_count_reader_rejects_a_truncated_declared_header_table() {
        let mut data = make_test_shp_raw();
        data[6..8].copy_from_slice(&2u16.to_le_bytes());

        let error = ShpFile::frame_count_from_bytes(&data).unwrap_err();
        assert!(matches!(&error, AssetError::InvalidShpHeader { .. }));
        assert_eq!(
            error.to_string(),
            ShpFile::from_bytes(&data).unwrap_err().to_string(),
            "the cheap reader and full parser must preserve header error semantics"
        );
    }

    #[test]
    fn format_two_and_three_share_the_rle_zero_grammar() {
        let payload = [
            4, 0, 0, 2,
            4, 0, 7, 8,
        ];
        let format_two =
            ShpFile::from_bytes(&make_test_shp_with_format(2, &payload)).expect("format 2 row/RLE");
        let format_three =
            ShpFile::from_bytes(&make_test_shp_with_format(3, &payload)).expect("format 3 row/RLE");

        assert_eq!(format_two.frames[0].format, 2);
        assert_eq!(format_three.frames[0].format, 3);
        assert_eq!(format_two.frames[0].pixels, vec![0, 0, 7, 8]);
        assert_eq!(format_two.frames[0].pixels, format_three.frames[0].pixels);
    }

    #[test]
    fn format_dispatch_uses_bit_one_for_extended_rows() {
        let extended_payload = [
            4, 0, 0, 2,
            4, 0, 5, 6,
        ];
        let extended = ShpFile::from_bytes(&make_test_shp_with_format(6, &extended_payload))
            .expect("format 6 has bit 1 set");
        assert_eq!(extended.frames[0].pixels, vec![0, 0, 5, 6]);

        let raw = ShpFile::from_bytes(&make_test_shp_with_format(4, &[0, 2, 5, 9]))
            .expect("format 4 has bit 1 clear");
        assert_eq!(raw.frames[0].format, 4);
        assert_eq!(raw.frames[0].pixels, vec![0, 2, 5, 9]);
    }

    #[test]
    fn empty_bitfield_formats_keep_metadata_with_zero_data_offset() {
        for format in [4, 204] {
            let mut data = make_test_shp_raw();
            data[8 + 4..8 + 8].fill(0);
            data[8 + 8] = format;
            data[8 + 20..8 + 24].fill(0);
            data.truncate(8 + 24);

            let shp = ShpFile::from_bytes(&data).expect("empty metadata frame");
            let frame = &shp.frames[0];
            assert_eq!(frame.format, format);
            assert_eq!(frame.radar_color, [0x40, 0x80, 0xC0]);
            assert_eq!((frame.frame_width, frame.frame_height), (0, 0));
            assert!(frame.pixels.is_empty());
        }
    }

    #[test]
    fn a_frame_decodes_alone_and_an_index_past_the_last_is_out_of_range() {

        let one = make_test_shp_raw();
        let mut data = one[..8].to_vec();
        data[6..8].copy_from_slice(&2u16.to_le_bytes());
        let mut first = one[8..32].to_vec();
        first[20..24].copy_from_slice(&56u32.to_le_bytes());
        let mut second = first.clone();
        second[20..24].copy_from_slice(&1000u32.to_le_bytes());
        data.extend(first);
        data.extend(second);
        data.extend_from_slice(&one[32..]);

        assert!(
            ShpFile::from_bytes(&data).is_err(),
            "frame 1 fails the file"
        );
        assert_eq!(ShpFile::decode_frame(&data, 0).unwrap(), vec![1, 2, 3, 0]);
        assert!(matches!(
            ShpFile::decode_frame(&data, 2),
            Err(AssetError::ShpFrameOutOfRange { index: 2, count: 2 })
        ));
    }

    #[test]
    fn nonempty_frame_with_zero_data_offset_errors() {
        let mut data = make_test_shp_raw();
        data[8 + 20..8 + 24].fill(0);
        assert!(ShpFile::from_bytes(&data).is_err());
    }

    #[test]
    fn raw_frame_requires_its_exact_visible_extent_inside_the_file() {
        let mut data = make_test_shp_raw();
        data.pop();
        assert!(ShpFile::from_bytes(&data).is_err());
    }

    #[test]
    fn gsi_02_13_frame_to_rgba_uses_native_shifted_palette_channels() {
        let data: Vec<u8> = make_test_shp_raw();
        let shp: ShpFile = ShpFile::from_bytes(&data).expect("Should parse");

        let mut pal_data: Vec<u8> = vec![0u8; 768];
        pal_data[3] = 63;
        pal_data[7] = 63;
        pal_data[11] = 63;

        let palette: Palette = Palette::from_bytes(&pal_data).expect("Should parse palette");
        let rgba: Vec<u8> = shp.frame_to_rgba(0, &palette).expect("Should convert");

        assert_eq!(rgba.len(), 16);

        assert_eq!(rgba[0], 252);
        assert_eq!(rgba[1], 0);
        assert_eq!(rgba[3], 255);

        assert_eq!(rgba[15], 0);
    }

    #[test]
    fn a_raw_magenta_palette_entry_draws_opaque() {
        let shp = ShpFile::from_bytes(&make_test_shp_raw()).expect("parse");
        let mut pal_data: Vec<u8> = vec![0u8; 768];
        pal_data[6..9].copy_from_slice(&[63, 0, 63]);
        let palette = Palette::from_bytes(&pal_data).expect("palette");

        let rgba = shp.frame_to_rgba(0, &palette).expect("convert");

        assert_eq!(&rgba[4..8], &[252, 0, 252, 255]);
        assert_eq!(rgba[15], 0, "index 0 stays transparent");
    }
}
