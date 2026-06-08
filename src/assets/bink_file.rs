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

use std::sync::Arc;

use crate::assets::error::AssetError;
use crate::util::read_helpers::read_u32_le;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinkVersion {

    BikI,

    BikK,
}

impl BinkVersion {
    fn from_tag(tag: u32) -> Result<Self, AssetError> {

        match tag {
            0x694B4942 => Ok(Self::BikI),
            0x6B4B4942 => Ok(Self::BikK),
            other => Err(AssetError::BinkError {
                reason: format!(
                    "unsupported Bink signature 0x{:08X} (not BIKi or BIKk)",
                    other
                ),
            }),
        }
    }
}

pub const BINK_FLAG_ALPHA: u32 = 0x00100000;
pub const BINK_FLAG_GRAY: u32 = 0x00020000;

#[derive(Debug, Clone)]
pub struct BinkHeader {
    pub version: BinkVersion,

    pub file_size: u64,
    pub num_frames: u32,
    pub width: u32,
    pub height: u32,
    pub fps_num: u32,
    pub fps_den: u32,
    pub video_flags: u32,
    pub num_audio_tracks: u32,
    pub audio_tracks: Vec<AudioTrack>,

    pub frame_index_offset: usize,
}

impl BinkHeader {

    pub fn probe(data: &[u8]) -> Result<Self, AssetError> {
        parse_fixed_header(data).map(|(header, _)| header)
    }

    #[inline]
    pub fn has_alpha(&self) -> bool {
        self.video_flags & BINK_FLAG_ALPHA != 0
    }
    #[inline]
    pub fn is_gray(&self) -> bool {
        self.video_flags & BINK_FLAG_GRAY != 0
    }
    #[inline]
    pub fn fps(&self) -> f64 {
        if self.fps_den == 0 {
            0.0
        } else {
            self.fps_num as f64 / self.fps_den as f64
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct AudioTrack {
    pub sample_rate: u16,
    pub flags: u16,
    #[cfg(test)]
    pub track_id: u32,
}

impl AudioTrack {

    #[cfg(test)]
    #[inline]
    pub fn is_16bit(self) -> bool {
        self.flags & 0x4000 != 0
    }

    #[inline]
    pub fn is_stereo(self) -> bool {
        self.flags & 0x2000 != 0
    }

    #[inline]
    pub fn uses_dct(self) -> bool {
        self.flags & 0x1000 != 0
    }
}

const MAX_WIDTH: u32 = 7680;
const MAX_HEIGHT: u32 = 4800;
const MAX_FRAMES: u32 = 1_000_000;
const MAX_AUDIO_TRACKS: u32 = 256;

pub(crate) fn parse_fixed_header(data: &[u8]) -> Result<(BinkHeader, usize), AssetError> {

    let field = |offset: usize| {
        read_u32_le(data, offset).ok_or_else(|| AssetError::BinkError {
            reason: format!(
                "Bink header truncated: {} bytes, need at least 0x2C",
                data.len()
            ),
        })
    };
    let tag = field(0x00)?;
    let file_size = field(0x04)? as u64 + 8;
    let num_frames = field(0x08)?;
    let largest_frame = field(0x0C)?;

    let width = field(0x14)?;
    let height = field(0x18)?;
    let fps_num = field(0x1C)?;
    let fps_den = field(0x20)?;
    let video_flags = field(0x24)?;
    let num_audio_tracks = field(0x28)?;

    let version = BinkVersion::from_tag(tag)?;

    if num_frames == 0 || num_frames > MAX_FRAMES {
        return Err(AssetError::BinkError {
            reason: format!("invalid num_frames {}", num_frames),
        });
    }
    if width == 0 || width > MAX_WIDTH {
        return Err(AssetError::BinkError {
            reason: format!("invalid width {}", width),
        });
    }
    if height == 0 || height > MAX_HEIGHT {
        return Err(AssetError::BinkError {
            reason: format!("invalid height {}", height),
        });
    }
    if fps_num == 0 || fps_den == 0 {
        return Err(AssetError::BinkError {
            reason: format!("invalid fps {}/{}", fps_num, fps_den),
        });
    }
    if num_audio_tracks > MAX_AUDIO_TRACKS {
        return Err(AssetError::BinkError {
            reason: format!("too many audio tracks: {}", num_audio_tracks),
        });
    }
    if largest_frame as u64 > file_size {
        return Err(AssetError::BinkError {
            reason: "largest_frame greater than file_size".to_string(),
        });
    }

    let mut next_offset = 0x2C;

    if version == BinkVersion::BikK {
        if data.len() < next_offset + 4 {
            return Err(AssetError::BinkError {
                reason: "BIKk header truncated: missing extra 4-byte field".to_string(),
            });
        }
        next_offset += 4;
    }

    let header = BinkHeader {
        version,
        file_size,
        num_frames,
        width,
        height,
        fps_num,
        fps_den,
        video_flags,
        num_audio_tracks,
        audio_tracks: Vec::new(),
        frame_index_offset: 0,
    };

    Ok((header, next_offset))
}

pub(crate) fn parse_audio_tracks(
    data: &[u8],
    header: &mut BinkHeader,
    start: usize,
) -> Result<usize, AssetError> {
    if header.num_audio_tracks == 0 {
        return Ok(start);
    }

    let n = header.num_audio_tracks as usize;

    let words: &[[u8; 4]] = data
        .get(start..)
        .map_or(&[], |descriptors| descriptors.as_chunks().0);
    let (Some(rates), Some(track_ids)) = (words.get(n..2 * n), words.get(2 * n..3 * n)) else {
        return Err(AssetError::BinkError {
            reason: "audio track descriptors truncated".to_string(),
        });
    };

    header.audio_tracks = rates
        .iter()
        .zip(track_ids)
        .map(
            |(&[rate_low, rate_high, flags_low, flags_high], _track_id)| AudioTrack {
                sample_rate: u16::from_le_bytes([rate_low, rate_high]),
                flags: u16::from_le_bytes([flags_low, flags_high]),
                #[cfg(test)]
                track_id: u32::from_le_bytes(*_track_id),
            },
        )
        .collect();
    Ok(start + 12 * n)
}

#[derive(Debug, Clone, Copy)]
pub struct FrameIndexEntry {

    pub offset: u32,

    pub size: u32,

    pub is_keyframe: bool,
}

pub(crate) fn parse_frame_index(
    data: &[u8],
    header: &BinkHeader,
    start: usize,
) -> Result<Vec<FrameIndexEntry>, AssetError> {
    let n = header.num_frames as usize;

    let Some(table) = data
        .get(start..)
        .and_then(|index| index.as_chunks::<4>().0.get(..n))
    else {
        return Err(AssetError::BinkError {
            reason: "frame index table truncated".to_string(),
        });
    };

    let raw: Vec<u32> = table
        .iter()
        .copied()
        .map(u32::from_le_bytes)
        .chain([header.file_size as u32])
        .collect();

    let mut entries = Vec::with_capacity(n);
    for (i, pair) in raw.windows(2).enumerate() {
        let &[cur, next] = pair else { continue };
        let next = next & !1;
        let offset = cur & !1;

        let is_keyframe = if i == 0 { true } else { (cur & 1) != 0 };
        if next <= offset {
            return Err(AssetError::BinkError {
                reason: format!("invalid frame index at {}: next <= current", i),
            });
        }
        entries.push(FrameIndexEntry {
            offset,
            size: next - offset,
            is_keyframe,
        });
    }

    Ok(entries)
}

#[derive(Debug, Clone, Copy)]
pub struct AudioPacket<'a> {
    pub track_index: usize,

    #[cfg(test)]
    pub decoded_bytes: u32,

    pub bytes: &'a [u8],
}

pub struct BinkFile {
    pub header: BinkHeader,
    pub frame_index: Vec<FrameIndexEntry>,
    data: Arc<[u8]>,
}

impl BinkFile {

    pub fn parse(data: Arc<[u8]>) -> Result<Self, AssetError> {
        let (mut header, next) = parse_fixed_header(&data)?;
        let next = parse_audio_tracks(&data, &mut header, next)?;
        header.frame_index_offset = next;
        let frame_index = parse_frame_index(&data, &header, next)?;
        Ok(Self {
            header,
            frame_index,
            data,
        })
    }

    pub fn video_packet(&self, i: usize) -> Result<&[u8], AssetError> {
        self.demux_frame(i, |_, _| {})
    }

    pub fn audio_packets(&self, i: usize) -> Result<Vec<AudioPacket<'_>>, AssetError> {
        let mut out = Vec::with_capacity(self.header.num_audio_tracks as usize);
        self.demux_frame(i, |track_index, bytes| {

            if bytes.len() >= 4 {
                #[cfg(test)]
                let decoded_bytes = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
                out.push(AudioPacket {
                    track_index,
                    #[cfg(test)]
                    decoded_bytes,
                    bytes,
                });
            }
        })?;
        Ok(out)
    }

    fn demux_frame<'a>(
        &'a self,
        i: usize,
        mut slot: impl FnMut(usize, &'a [u8]),
    ) -> Result<&'a [u8], AssetError> {
        let entry = self
            .frame_index
            .get(i)
            .ok_or(AssetError::BinkFrameOutOfRange {
                index: i,
                count: self.frame_index.len(),
            })?;

        let start = entry.offset as usize;
        let end = start + entry.size as usize;
        let mut rest = self
            .data
            .get(start..end)
            .ok_or_else(|| AssetError::BinkError {
                reason: format!("frame {} packet extends past EOF", i),
            })?;

        for track_index in 0..self.header.num_audio_tracks as usize {
            let Some((size, tail)) = rest.split_first_chunk::<4>() else {
                return Err(AssetError::BinkError {
                    reason: format!("frame {} audio header truncated", i),
                });
            };
            let audio_size = u32::from_le_bytes(*size) as usize;
            if audio_size > tail.len() {
                return Err(AssetError::BinkError {
                    reason: format!("frame {} audio size {} overflows packet", i, audio_size),
                });
            }
            let (bytes, after) = tail.split_at(audio_size);
            slot(track_index, bytes);
            rest = after;
        }

        Ok(rest)
    }
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::*;

    pub(super) fn make_biki_header() -> Vec<u8> {
        let mut h = Vec::with_capacity(0x2C);
        h.extend_from_slice(b"BIKi");
        h.extend_from_slice(&1234u32.to_le_bytes());
        h.extend_from_slice(&1u32.to_le_bytes());
        h.extend_from_slice(&500u32.to_le_bytes());
        h.extend_from_slice(&0u32.to_le_bytes());
        h.extend_from_slice(&320u32.to_le_bytes());
        h.extend_from_slice(&240u32.to_le_bytes());
        h.extend_from_slice(&30u32.to_le_bytes());
        h.extend_from_slice(&1u32.to_le_bytes());
        h.extend_from_slice(&0u32.to_le_bytes());
        h.extend_from_slice(&0u32.to_le_bytes());
        h
    }

    #[test]
    fn parses_minimum_biki_header() {
        let h = make_biki_header();
        let (hdr, next) = parse_fixed_header(&h).unwrap();
        assert_eq!(hdr.version, BinkVersion::BikI);
        assert_eq!(hdr.num_frames, 1);
        assert_eq!(hdr.width, 320);
        assert_eq!(hdr.height, 240);
        assert_eq!(hdr.fps_num, 30);
        assert_eq!(hdr.fps_den, 1);
        assert_eq!(hdr.num_audio_tracks, 0);
        assert_eq!(next, 0x2C);
        assert_eq!(hdr.file_size, 1234 + 8);
    }

    #[test]
    fn parses_bikk_skips_extra_4_bytes() {
        let mut h = make_biki_header();
        h[3] = b'k';
        h.extend_from_slice(&0u32.to_le_bytes());
        let (hdr, next) = parse_fixed_header(&h).unwrap();
        assert_eq!(hdr.version, BinkVersion::BikK);
        assert_eq!(next, 0x30);
    }

    #[test]
    fn rejects_bad_signature() {
        let mut h = make_biki_header();
        h[3] = b'b';
        assert!(parse_fixed_header(&h).is_err());
    }

    #[test]
    fn rejects_gigantic_width() {
        let mut h = make_biki_header();
        h[0x14..0x18].copy_from_slice(&99999u32.to_le_bytes());
        assert!(parse_fixed_header(&h).is_err());
    }

    #[test]
    fn rejects_truncated_header() {
        let h = make_biki_header();
        for cutoff in 0..0x2C {
            assert!(
                parse_fixed_header(&h[..cutoff]).is_err(),
                "should fail at cutoff {}",
                cutoff,
            );
        }
    }

    pub(super) fn make_header_with_1_track() -> Vec<u8> {
        let mut h = make_biki_header();
        h[0x28..0x2C].copy_from_slice(&1u32.to_le_bytes());

        h.extend_from_slice(&16384u32.to_le_bytes());

        h.extend_from_slice(&22050u16.to_le_bytes());
        h.extend_from_slice(&0x3000u16.to_le_bytes());

        h.extend_from_slice(&42u32.to_le_bytes());
        h
    }

    #[test]
    fn parses_single_audio_track() {
        let h = make_header_with_1_track();
        let (mut hdr, next) = parse_fixed_header(&h).unwrap();
        let end = parse_audio_tracks(&h, &mut hdr, next).unwrap();
        assert_eq!(hdr.audio_tracks.len(), 1);
        let t = hdr.audio_tracks[0];
        assert_eq!(t.sample_rate, 22050);
        assert_eq!(t.track_id, 42);
        assert!(t.is_stereo());
        assert!(t.uses_dct());
        assert!(!t.is_16bit());
        assert_eq!(end, h.len());
    }

    #[test]
    fn parses_three_frame_index() {

        let mut h = make_biki_header();
        h[0x04..0x08].copy_from_slice(&1016u32.to_le_bytes());
        h[0x08..0x0C].copy_from_slice(&3u32.to_le_bytes());

        h.extend_from_slice(&0x40u32.to_le_bytes());
        h.extend_from_slice(&0x101u32.to_le_bytes());
        h.extend_from_slice(&0x200u32.to_le_bytes());

        let (mut hdr, next) = parse_fixed_header(&h).unwrap();
        let end = parse_audio_tracks(&h, &mut hdr, next).unwrap();
        let index = parse_frame_index(&h, &hdr, end).unwrap();

        assert_eq!(index.len(), 3);
        assert_eq!(index[0].offset, 0x40);
        assert_eq!(index[0].size, 0xC0);
        assert!(index[0].is_keyframe);
        assert_eq!(index[1].offset, 0x100);
        assert_eq!(index[1].size, 0x100);
        assert!(index[1].is_keyframe);
        assert_eq!(index[2].offset, 0x200);
        assert_eq!(index[2].size, 0x200);
        assert!(!index[2].is_keyframe);
    }

    #[test]
    fn rejects_descending_frame_offsets() {
        let mut h = make_biki_header();
        h[0x04..0x08].copy_from_slice(&1016u32.to_le_bytes());
        h[0x08..0x0C].copy_from_slice(&2u32.to_le_bytes());
        h.extend_from_slice(&0x200u32.to_le_bytes());
        h.extend_from_slice(&0x100u32.to_le_bytes());
        let (mut hdr, next) = parse_fixed_header(&h).unwrap();
        let end = parse_audio_tracks(&h, &mut hdr, next).unwrap();
        assert!(parse_frame_index(&h, &hdr, end).is_err());
    }

    #[test]
    fn video_packet_skips_audio_blocks() {

        let mut h = make_header_with_1_track();
        let header_end = h.len();
        let frame_offset = header_end + 4;
        let file_size = frame_offset + 16;
        h[0x04..0x08].copy_from_slice(&((file_size - 8) as u32).to_le_bytes());
        h[0x08..0x0C].copy_from_slice(&1u32.to_le_bytes());
        h[0x0C..0x10].copy_from_slice(&16u32.to_le_bytes());

        h.extend_from_slice(&(frame_offset as u32).to_le_bytes());

        h.extend_from_slice(&8u32.to_le_bytes());
        h.extend_from_slice(&[1u8, 2, 3, 4, 5, 6, 7, 8]);
        h.extend_from_slice(&[0xAA, 0xBB, 0xCC, 0xDD]);

        let f = BinkFile::parse(Arc::from(h)).unwrap();
        let video = f.video_packet(0).unwrap();
        assert_eq!(video, &[0xAA, 0xBB, 0xCC, 0xDD]);

        let audios = f.audio_packets(0).unwrap();
        assert_eq!(audios.len(), 1);
        assert_eq!(audios[0].bytes, &[1u8, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(audios[0].decoded_bytes, 0x04030201);
    }

    #[test]
    fn a_frame_with_an_empty_audio_slot_yields_no_packet() {

        let mut h = make_header_with_1_track();
        let header_end = h.len();
        let frame_offset = header_end + 4;
        let file_size = frame_offset + 8;
        h[0x04..0x08].copy_from_slice(&((file_size - 8) as u32).to_le_bytes());
        h[0x08..0x0C].copy_from_slice(&1u32.to_le_bytes());
        h[0x0C..0x10].copy_from_slice(&8u32.to_le_bytes());
        h.extend_from_slice(&(frame_offset as u32).to_le_bytes());

        h.extend_from_slice(&0u32.to_le_bytes());
        h.extend_from_slice(&[0xAA, 0xBB, 0xCC, 0xDD]);

        let f = BinkFile::parse(Arc::from(h)).unwrap();
        assert_eq!(f.video_packet(0).unwrap(), &[0xAA, 0xBB, 0xCC, 0xDD]);
        assert!(
            f.audio_packets(0).unwrap().is_empty(),
            "an empty audio slot is silence, not a packet"
        );
    }
}
