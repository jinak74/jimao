#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

use super::ima_adpcm::{ImaAdpcmState, decode_nibbles};

const CHUNK_MAGIC: u32 = 0x0000DEAF;

#[derive(Debug, Clone)]
pub struct AudHeader {

    pub sample_rate: u16,

    pub data_size: u32,

    pub output_size: u32,

    pub flags: u8,

    pub format: u8,
}

impl AudHeader {

    pub fn is_stereo(&self) -> bool {
        self.flags & 0x01 != 0
    }

    pub fn is_16bit(&self) -> bool {
        self.flags & 0x02 != 0
    }

    pub fn channels(&self) -> u16 {
        if self.is_stereo() { 2 } else { 1 }
    }
}

const HEADER_SIZE: usize = 12;

const CHUNK_HEADER_SIZE: usize = 8;

pub fn parse_header(data: &[u8]) -> Option<AudHeader> {
    if data.len() < HEADER_SIZE {
        return None;
    }
    let sample_rate: u16 = u16::from_le_bytes([data[0], data[1]]);
    let data_size: u32 = u32::from_le_bytes([data[2], data[3], data[4], data[5]]);
    let output_size: u32 = u32::from_le_bytes([data[6], data[7], data[8], data[9]]);
    let flags: u8 = data[10];
    let format: u8 = data[11];
    Some(AudHeader {
        sample_rate,
        data_size,
        output_size,
        flags,
        format,
    })
}

pub fn decode_aud(data: &[u8]) -> Option<(AudHeader, Vec<i16>)> {
    let header: AudHeader = parse_header(data)?;
    if header.format != 99 && header.format != 1 {
        log::warn!("Unsupported .aud format: {}", header.format);
        return None;
    }

    let estimated_samples: usize =
        (header.output_size as usize / 2).min(data.len().saturating_mul(2));
    let mut samples: Vec<i16> = Vec::with_capacity(estimated_samples);
    let mut offset: usize = HEADER_SIZE;
    let mut state = ImaAdpcmState::new();

    while offset + CHUNK_HEADER_SIZE <= data.len() {
        let compressed_size: u16 = u16::from_le_bytes([data[offset], data[offset + 1]]);
        let chunk_output_size: u16 = u16::from_le_bytes([data[offset + 2], data[offset + 3]]);
        let magic: u32 = u32::from_le_bytes([
            data[offset + 4],
            data[offset + 5],
            data[offset + 6],
            data[offset + 7],
        ]);

        if magic != CHUNK_MAGIC {
            log::warn!(
                "Invalid chunk magic at offset {}: 0x{:08X} (expected 0x{:08X})",
                offset,
                magic,
                CHUNK_MAGIC
            );
            break;
        }

        offset += CHUNK_HEADER_SIZE;
        let chunk_end: usize = (offset + compressed_size as usize).min(data.len());
        let chunk_data: &[u8] = &data[offset..chunk_end];

        let before: usize = samples.len();
        if header.format == 99 {
            decode_nibbles(chunk_data, &mut state, &mut samples);
        } else {
            decode_ws_compressed_chunk(chunk_data, &mut samples);
        }

        let produced: usize = (samples.len() - before) * 2;
        if produced != chunk_output_size as usize {
            log::debug!(
                "AUD chunk at {offset}: declared {chunk_output_size} output bytes, \
                 {produced} produced from {compressed_size} compressed bytes"
            );
        }

        offset = chunk_end;
    }

    Some((header, samples))
}

fn decode_ws_compressed_chunk(data: &[u8], out: &mut Vec<i16>) {

    let mut sample: i16 = 0;
    let mut i: usize = 0;
    while i < data.len() {
        let byte: u8 = data[i];
        i += 1;

        let count_code: u8 = byte >> 6;
        match count_code {

            0b00 => {

                let skip: usize = (byte & 0x3F) as usize;
                out.resize(out.len() + skip, sample);
            }
            0b01 => {

                let count: usize = (byte & 0x3F) as usize;
                let available = count.min(data.len() - i);
                let raws = &data[i..i + available];
                i += available;
                out.reserve(available);
                for &raw in raws {
                    sample = ((raw as i16) - 128) * 256;
                    out.push(sample);
                }
            }
            0b10 => {

                let count: usize = (byte & 0x3F) as usize;
                let available = count.min(data.len() - i);
                let raws = &data[i..i + available];
                i += available;
                out.reserve(available.saturating_mul(2));
                for &raw in raws {
                    let lo: i16 = ((raw & 0x0F) as i16) - 8;
                    let hi: i16 = (((raw >> 4) & 0x0F) as i16) - 8;
                    sample = sample.saturating_add(lo * 16);
                    out.push(sample);
                    sample = sample.saturating_add(hi * 16);
                    out.push(sample);
                }
            }
            _ => {

                sample = (((byte & 0x3F) as i16) - 32) * 512;
                out.push(sample);
            }
        }
    }
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::*;

    #[test]
    fn test_parse_header_valid() {

        let mut data: Vec<u8> = Vec::new();
        data.extend_from_slice(&22050u16.to_le_bytes());
        data.extend_from_slice(&1000u32.to_le_bytes());
        data.extend_from_slice(&4000u32.to_le_bytes());
        data.push(0x02);
        data.push(99);

        let hdr: AudHeader = parse_header(&data).expect("should parse");
        assert_eq!(hdr.sample_rate, 22050);
        assert_eq!(hdr.data_size, 1000);
        assert_eq!(hdr.output_size, 4000);
        assert!(!hdr.is_stereo());
        assert!(hdr.is_16bit());
        assert_eq!(hdr.channels(), 1);
        assert_eq!(hdr.format, 99);
    }

    #[test]
    fn test_decode_aud_invalid_format() {
        let mut data: Vec<u8> = Vec::new();
        data.extend_from_slice(&22050u16.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        data.push(0x02);
        data.push(50);
        assert!(decode_aud(&data).is_none());
    }

    #[test]
    fn decode_aud_is_input_driven_when_a_chunk_overdeclares_its_output() {
        let mut data: Vec<u8> = Vec::new();
        data.extend_from_slice(&22050u16.to_le_bytes());
        data.extend_from_slice(&4u32.to_le_bytes());
        data.extend_from_slice(&18u32.to_le_bytes());
        data.push(0x02);
        data.push(99);

        data.extend_from_slice(&4u16.to_le_bytes());
        data.extend_from_slice(&18u16.to_le_bytes());
        data.extend_from_slice(&CHUNK_MAGIC.to_le_bytes());
        data.extend_from_slice(&[0x00, 0x11, 0x22, 0x33]);

        let (hdr, samples) = decode_aud(&data).expect("should decode");
        assert_eq!(hdr.output_size, 18);

        assert_eq!(samples.len(), 8);
    }

    #[test]
    fn decode_aud_carries_adpcm_state_across_chunks() {

        let payload: [u8; 8] = [0x37, 0x59, 0x2b, 0xc4, 0x16, 0x8a, 0x71, 0x03];
        let mut header: Vec<u8> = Vec::new();
        header.extend_from_slice(&22050u16.to_le_bytes());
        header.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        header.extend_from_slice(&((payload.len() as u32) * 4).to_le_bytes());
        header.push(0x02);
        header.push(99);

        let chunk = |bytes: &[u8]| {
            let mut c: Vec<u8> = Vec::new();
            c.extend_from_slice(&(bytes.len() as u16).to_le_bytes());
            c.extend_from_slice(&((bytes.len() as u16) * 4).to_le_bytes());
            c.extend_from_slice(&CHUNK_MAGIC.to_le_bytes());
            c.extend_from_slice(bytes);
            c
        };

        let mut one = header.clone();
        one.extend_from_slice(&chunk(&payload));
        let mut two = header.clone();
        two.extend_from_slice(&chunk(&payload[..4]));
        two.extend_from_slice(&chunk(&payload[4..]));

        let (_, a) = decode_aud(&one).expect("single chunk");
        let (_, b) = decode_aud(&two).expect("split chunks");
        assert_eq!(a.len(), 16);
        assert_eq!(a, b);
    }
}
