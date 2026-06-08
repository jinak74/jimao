#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

use std::fmt;

use crate::rules::ini_parser::IniFile;
use crate::util::base64::base64_decode;
use crate::util::lzo::{LzoError, decompress_chunks};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScenarioStartHeaderInput {
    coop_human_start_spots: Option<i32>,
}

impl ScenarioStartHeaderInput {
    pub fn from_ini(ini: &IniFile) -> Self {
        Self {
            coop_human_start_spots: ini
                .section("Header")
                .and_then(|section| section.read_int_value("NumCoopHumanStartSpots")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ScenarioStartHeader {
    coop_human_start_spots: i32,
}

impl Default for ScenarioStartHeader {
    fn default() -> Self {
        Self {
            coop_human_start_spots: 4,
        }
    }
}

impl ScenarioStartHeader {
    pub fn apply(&mut self, input: ScenarioStartHeaderInput) {
        if let Some(value) = input.coop_human_start_spots {
            self.coop_human_start_spots = value;
        }
    }

    pub fn read_ini(&mut self, ini: &IniFile) {
        self.apply(ScenarioStartHeaderInput::from_ini(ini));
    }

    pub fn coop_human_start_spots(self) -> i32 {
        self.coop_human_start_spots
    }
}

pub const NATIVE_START_STAGING_SLOTS: usize = 8;

pub const START_STAGING_SLOTS: usize = crate::skirmish_launch::SKIRMISH_MAX_SLOT_COUNT;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScenarioStartStaging {

    pub start_x: i32,
    pub start_y: i32,

    pub width: i32,
    pub height: i32,

    pub count: i32,

    pub pairs: [(i32, i32); START_STAGING_SLOTS],

    pub cells: [(i16, i16); START_STAGING_SLOTS],
}

impl Default for ScenarioStartStaging {

    fn default() -> Self {
        Self {
            start_x: 0,
            start_y: 0,
            width: 0,
            height: 0,
            count: 0,
            pairs: [(0, 0); START_STAGING_SLOTS],
            cells: [(0, 0); START_STAGING_SLOTS],
        }
    }
}

impl ScenarioStartStaging {

    pub fn to_w_text(&self) -> String {
        let mut text = format!(
            "W{},{},{},{},{}",
            self.width, self.height, self.start_x, self.start_y, self.count
        );
        let used = (0..START_STAGING_SLOTS)
            .rev()
            .find(|&slot| self.pairs[slot] != (0, 0) || self.cells[slot] != (0, 0))
            .map_or(0, |slot| slot + 1);
        let slots = used.max(NATIVE_START_STAGING_SLOTS).max(
            usize::try_from(self.count)
                .unwrap_or(0)
                .min(START_STAGING_SLOTS),
        );
        for (pair, cell) in self.pairs.iter().zip(&self.cells).take(slots) {
            text.push_str(&format!(",{},{},{},{}", pair.0, pair.1, cell.0, cell.1));
        }
        text
    }

    pub fn parse_w_text(text: &str) -> Option<Self> {
        let body = text.strip_prefix('W')?;
        let mut values: Vec<i32> = crate::rules::ini_value::strtok(body, &[','])
            .take(5 + 4 * START_STAGING_SLOTS)
            .map(crate::rules::ini_value::crt_atoi)
            .collect();
        if values.len() < 5 + 4 * NATIVE_START_STAGING_SLOTS {
            return None;
        }
        values.truncate(5 + (values.len() - 5) / 4 * 4);
        let mut staging = Self {
            width: values[0],
            height: values[1],
            start_x: values[2],
            start_y: values[3],
            count: values[4],
            ..Self::default()
        };
        for (slot, fields) in values[5..].chunks_exact(4).enumerate() {
            staging.pairs[slot] = (fields[0], fields[1]);
            staging.cells[slot] = (fields[2] as i16, fields[3] as i16);
        }
        Some(staging)
    }

    pub fn preview_source_bounds(&self) -> Option<PreviewSourceBounds> {
        let count = usize::try_from(self.count).ok()?;
        if !(1..=START_STAGING_SLOTS).contains(&count) || self.width <= 0 || self.height <= 0 {
            return None;
        }
        Some(PreviewSourceBounds {
            origin_x: self.start_x,
            origin_y: self.start_y,
            width: self.width as u32,
            height: self.height as u32,
            start_points: self.pairs[..count]
                .iter()
                .map(|&(x, y)| PreviewStartPoint { x, y })
                .collect(),
        })
    }

    pub fn defined_cells(&self) -> impl Iterator<Item = (usize, (i16, i16))> + '_ {
        self.cells
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, cell)| *cell != (0, 0))
    }
}

const MAX_PREVIEW_SIDE: u32 = 2048;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedPreview {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PreviewSection {
    pub start_header: ScenarioStartHeaderInput,

    pub size: Option<(u32, u32)>,

    pub has_packed_preview: bool,

    pub decoded: Option<DecodedPreview>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreviewStartPoint {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewSourceBounds {
    pub origin_x: i32,
    pub origin_y: i32,
    pub width: u32,
    pub height: u32,
    pub start_points: Vec<PreviewStartPoint>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreviewDecodeError {
    MissingPreviewPack,
    InvalidBase64(String),
    Lzo(String),
    PixelByteCount { expected: usize, actual: usize },
    PixelBufferTooLarge,
}

impl fmt::Display for PreviewDecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingPreviewPack => write!(f, "missing or empty [PreviewPack]"),
            Self::InvalidBase64(err) => write!(f, "invalid PreviewPack base64: {err}"),
            Self::Lzo(err) => write!(f, "invalid PreviewPack LZO stream: {err}"),
            Self::PixelByteCount { expected, actual } => {
                write!(
                    f,
                    "PreviewPack byte count {actual} did not match expected {expected}"
                )
            }
            Self::PixelBufferTooLarge => {
                write!(f, "PreviewPack dimensions exceed supported bounds")
            }
        }
    }
}

impl std::error::Error for PreviewDecodeError {}

impl From<LzoError> for PreviewDecodeError {
    fn from(value: LzoError) -> Self {
        Self::Lzo(value.to_string())
    }
}

pub fn parse_preview_section(ini: &IniFile) -> PreviewSection {
    let size = preview_size(ini);

    let has_packed_preview = preview_pack_text(ini).is_some();

    PreviewSection {
        start_header: ScenarioStartHeaderInput::from_ini(ini),
        size,
        has_packed_preview,
        decoded: None,
    }
}

fn preview_size(ini: &IniFile) -> Option<(u32, u32)> {
    let [_, _, width, height] = ini.section("Preview")?.read_rect("Size", [0; 4]);
    let size = (u32::try_from(width).ok()?, u32::try_from(height).ok()?);
    expected_preview_pixels(size.0, size.1).ok()?;
    Some(size)
}

fn preview_pack_text(ini: &IniFile) -> Option<String> {
    let text = ini.section("PreviewPack")?.read_packed_text();
    (!text.is_empty()).then_some(text)
}

pub(crate) fn expected_preview_pixels(
    width: u32,
    height: u32,
) -> Result<usize, PreviewDecodeError> {
    if !(1..=MAX_PREVIEW_SIDE).contains(&width) || !(1..=MAX_PREVIEW_SIDE).contains(&height) {
        return Err(PreviewDecodeError::PixelBufferTooLarge);
    }
    usize::try_from(width * height).map_err(|_| PreviewDecodeError::PixelBufferTooLarge)
}

fn expected_preview_rgb_len(width: u32, height: u32) -> Result<usize, PreviewDecodeError> {
    expected_preview_pixels(width, height)?
        .checked_mul(3)
        .ok_or(PreviewDecodeError::PixelBufferTooLarge)
}

fn expected_preview_rgba_len(width: u32, height: u32) -> Result<usize, PreviewDecodeError> {
    expected_preview_pixels(width, height)?
        .checked_mul(4)
        .ok_or(PreviewDecodeError::PixelBufferTooLarge)
}

fn push_rgba_from_preview_pixel(out: &mut Vec<u8>, pixel: &[u8]) {
    out.extend_from_slice(&[pixel[0], pixel[1], pixel[2], 255]);
}

pub fn decode_preview_pack(
    pack_text: &str,
    width: u32,
    height: u32,
) -> Result<DecodedPreview, PreviewDecodeError> {
    let encoded = pack_text.trim();
    if encoded.is_empty() {
        return Err(PreviewDecodeError::MissingPreviewPack);
    }

    let expected = expected_preview_rgb_len(width, height)?;
    let compressed = base64_decode(encoded).map_err(PreviewDecodeError::InvalidBase64)?;
    let rgb = decompress_chunks(&compressed, expected)?;
    if rgb.len() != expected {
        return Err(PreviewDecodeError::PixelByteCount {
            expected,
            actual: rgb.len(),
        });
    }

    let mut rgba = Vec::with_capacity(expected_preview_rgba_len(width, height)?);
    for pixel in rgb.as_chunks::<3>().0 {
        push_rgba_from_preview_pixel(&mut rgba, pixel);
    }

    Ok(DecodedPreview {
        width,
        height,
        rgba,
    })
}

pub fn decode_preview_image_from_ini(
    ini: &IniFile,
) -> Result<Option<DecodedPreview>, PreviewDecodeError> {
    let Some((width, height)) = preview_size(ini) else {
        return Ok(None);
    };
    let Some(pack_text) = preview_pack_text(ini) else {
        return Ok(None);
    };
    decode_preview_pack(&pack_text, width, height).map(Some)
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    #[test]
    fn empty_preview_pack_is_not_counted() {
        let ini = IniFile::from_str("[PreviewPack]\n1=\n");
        let preview = parse_preview_section(&ini);
        assert_eq!(preview.size, None);
        assert!(!preview.has_packed_preview);
        assert_eq!(preview.decoded, None);
    }

    #[test]
    fn parse_preview_size_two_fields_fill_the_origin() {
        let ini = IniFile::from_str("[Preview]\nSize=80,50\n");
        let preview = parse_preview_section(&ini);
        assert_eq!(preview.size, None);
    }

    #[test]
    fn preview_pack_text_preserves_source_order() {
        let ini = IniFile::from_str("[PreviewPack]\n2=BBB\n10=CCC\n1=AAA\n");
        assert_eq!(preview_pack_text(&ini).as_deref(), Some("BBBCCCAAA"));
    }

    #[test]
    fn decode_preview_pack_rejects_wrong_byte_count() {
        let err = decode_preview_pack("CgAGABcBAgMEBQYRAAA=", 3, 1).unwrap_err();
        assert_eq!(
            err,
            PreviewDecodeError::PixelByteCount {
                expected: 9,
                actual: 6,
            }
        );
    }

    #[test]
    fn preview_limits_dimensions_and_cumulative_decoded_bytes() {

        assert!(matches!(
            decode_preview_pack("BwADABQBAgMRAAAHAAMAFAECAxEAAA==", 1, 1),
            Err(PreviewDecodeError::Lzo(_))
        ));

        assert_eq!(
            decode_preview_pack("invalid base64", 2049, 1),
            Err(PreviewDecodeError::PixelBufferTooLarge)
        );
    }

    #[test]
    fn parse_preview_section_leaves_valid_pack_lazy() {
        let ini =
            IniFile::from_str("[Preview]\nSize=0,0,2,1\n[PreviewPack]\n1=CgAGABcBAgMEBQYRAAA=\n");
        let preview = parse_preview_section(&ini);
        assert_eq!(preview.size, Some((2, 1)));
        assert!(preview.has_packed_preview);
        assert_eq!(preview.decoded, None);
    }
}

#[cfg(all(test, tests_map))]
mod scenario_start_header_tests {
    use super::*;

    #[test]
    fn preview_visits_retain_header_until_scene_defaults_reset_it() {
        let mut header = ScenarioStartHeader::default();
        assert_eq!(header.coop_human_start_spots(), 4);
        for (source, expected) in [
            ("[Header]\nNumCoopHumanStartSpots=2", 2),
            ("[Header]\nStartX=1", 2),
            ("[Header]\nNumCoopHumanStartSpots=$no", 2),
            ("[Header]\nnumcoophumanstartspots=7", 2),
            ("[Header]\nNumCoopHumanStartSpots=garbage", 0),
            ("[Header]\nNumCoopHumanStartSpots=-3", -3),
        ] {
            let preview = parse_preview_section(&IniFile::from_str(source));
            header.apply(preview.start_header);
            assert_eq!(header.coop_human_start_spots(), expected, "{source}");
        }
        let mut fresh = ScenarioStartHeader::default();
        fresh.read_ini(&IniFile::from_str("[Header]\nStartX=1"));
        assert_eq!(fresh.coop_human_start_spots(), 4);
    }
}

#[cfg(all(test, tests_map))]
mod start_staging_tests {
    use super::*;

    #[test]
    fn the_w_text_round_trips_and_needs_all_37_tokens() {
        let mut staging = ScenarioStartStaging {
            start_x: 3,
            start_y: -4,
            width: 120,
            height: 64,
            count: 2,
            ..ScenarioStartStaging::default()
        };
        staging.pairs[0] = (10, 20);
        staging.pairs[1] = (30, 40);
        staging.cells[0] = (55, 70);
        staging.cells[1] = (-1, 300);
        let text = staging.to_w_text();
        assert!(text.starts_with("W120,64,3,-4,2,10,20,55,70,30,40,-1,300,0,0,0,0"));
        assert_eq!(text.matches(',').count(), 36);
        assert_eq!(ScenarioStartStaging::parse_w_text(&text), Some(staging));
        let short = &text[..text.rfind(',').unwrap()];
        assert_eq!(ScenarioStartStaging::parse_w_text(short), None);
        assert_eq!(ScenarioStartStaging::parse_w_text(&text[1..]), None);
        assert_eq!(
            staging.defined_cells().collect::<Vec<_>>(),
            [(0, (55, 70)), (1, (-1, 300))]
        );
    }

    #[test]
    fn a_thirty_start_w_text_carries_every_slot() {
        let mut staging = ScenarioStartStaging {
            width: 400,
            height: 200,
            count: 30,
            ..ScenarioStartStaging::default()
        };
        for slot in 0..30 {
            staging.pairs[slot] = (slot as i32 + 1, 2);
            staging.cells[slot] = (slot as i16 + 10, 20);
        }
        let text = staging.to_w_text();
        assert_eq!(text.matches(',').count(), 4 + 4 * 30);
        assert_eq!(ScenarioStartStaging::parse_w_text(&text), Some(staging));
        assert_eq!(staging.defined_cells().last(), Some((29, (39, 20))));
        assert_eq!(
            staging.preview_source_bounds().unwrap().start_points.len(),
            30
        );
    }
}
