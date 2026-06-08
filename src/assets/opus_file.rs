#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

use std::io::Read;
use std::ops::Deref;

use opus_pure::{MAX_PACKET_SAMPLES, OggOpusReader, OggPacket, OpusDecoder, Trim};

pub const OPUS_SAMPLE_RATE: u32 = 48_000;

pub fn override_name(name: &str) -> String {
    let stem = name
        .len()
        .checked_sub(4)
        .filter(|&dot| {
            name.get(dot..).is_some_and(|extension| {
                extension.eq_ignore_ascii_case(".wav") || extension.eq_ignore_ascii_case(".aud")
            })
        })
        .and_then(|dot| name.get(..dot))
        .unwrap_or(name);
    format!("{stem}.opus")
}

pub struct OpusAudio {
    pub samples_i16: Vec<i16>,

    pub channels: u16,
}

pub fn decode(data: &[u8]) -> Option<OpusAudio> {
    let mut stream = OpusStream::open(data)?;
    let mut samples_i16 = Vec::new();
    while stream.decode_next(&mut samples_i16) {}
    (!samples_i16.is_empty()).then_some(OpusAudio {
        samples_i16,
        channels: stream.channels(),
    })
}

pub fn duration_seconds(data: &[u8]) -> Option<u32> {

    let head_window = data.get(..data.len().min(MAX_PAGE_BYTES))?;
    let head = head_window.windows(8).position(|w| w == b"OpusHead")?;
    let pre_skip = u16::from_le_bytes(data.get(head + 10..head + 12)?.try_into().ok()?);

    let tail = data.get(data.len().saturating_sub(MAX_PAGE_BYTES)..)?;
    let granule = (0..tail.len())
        .rev()
        .filter(|&at| tail[at..].starts_with(b"OggS\0"))
        .find_map(|at| {
            let granule = i64::from_le_bytes(tail.get(at + 6..at + 14)?.try_into().ok()?);
            (granule >= 0).then_some(granule)
        })?;
    let samples = granule.saturating_sub(i64::from(pre_skip)).max(0);
    u32::try_from(samples / i64::from(OPUS_SAMPLE_RATE)).ok()
}

const MAX_PAGE_BYTES: usize = 27 + 255 + 255 * 255;

pub struct OpusStream<B: Deref<Target = [u8]>> {
    reader: OggOpusReader<ByteReader<B>>,
    decoder: OpusDecoder,
    trim: Trim,
    channels: u16,
    packet: OggPacket,
    block: Vec<i16>,
}

impl<B: Deref<Target = [u8]>> OpusStream<B> {

    pub fn open(bytes: B) -> Option<Self> {
        let reader = OggOpusReader::new(ByteReader::new(bytes)).ok()?;
        let head = reader.head();
        let channels = u16::from(head.channel_count);
        if !(1..=2).contains(&channels) {
            return None;
        }
        let rate = OPUS_SAMPLE_RATE as i32;

        let decoder = head.decoder(rate).ok()?;
        let trim = Trim::new(head, rate, usize::from(channels)).ok()?;
        Some(Self {
            reader,
            decoder,
            trim,
            channels,
            packet: OggPacket::new(Vec::new(), -1, false),
            block: vec![0; MAX_PACKET_SAMPLES * usize::from(channels)],
        })
    }

    pub fn channels(&self) -> u16 {
        self.channels
    }

    pub fn decode_next(&mut self, out: &mut Vec<i16>) -> bool {
        loop {
            if !matches!(self.reader.read_packet_into(&mut self.packet), Ok(true)) {
                return false;
            }
            let Ok(frames) =
                self.decoder
                    .decode_s16(&self.packet.data, MAX_PACKET_SAMPLES, &mut self.block)
            else {
                return false;
            };
            let Some(decoded) = self.block.get(..frames * usize::from(self.channels)) else {
                return false;
            };
            let kept = self.trim.keep(&self.packet, decoded);
            if !kept.is_empty() {
                out.extend_from_slice(kept);
                return true;
            }
        }
    }
}

struct ByteReader<B> {
    bytes: B,
    position: usize,
}

impl<B> ByteReader<B> {
    fn new(bytes: B) -> Self {
        Self { bytes, position: 0 }
    }
}

impl<B: Deref<Target = [u8]>> Read for ByteReader<B> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let rest = self.bytes.get(self.position..).unwrap_or_default();
        let count = rest.len().min(buffer.len());
        buffer[..count].copy_from_slice(&rest[..count]);
        self.position += count;
        Ok(count)
    }
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::*;

    #[test]
    fn override_names_replace_a_wav_or_aud_extension() {
        assert_eq!(override_name("igisea"), "igisea.opus");
        assert_eq!(override_name("Dummy.WAV"), "Dummy.opus");
        assert_eq!(override_name("taunts\\tauam01.wav"), "taunts\\tauam01.opus");
        assert_eq!(override_name("intro.aud"), "intro.opus");
        assert_eq!(override_name("a.b"), "a.b.opus");
    }
}
