#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

use std::ops::Range;

use crate::assets::ima_adpcm::ImaBlockDecoder;

#[derive(Debug, Clone, Copy)]
pub struct WavFile<'a> {
    pub format_tag: u16,
    pub channels: u16,
    pub sample_rate: u32,
    pub block_align: u16,
    pub bits_per_sample: u16,
    pub(crate) declared_data_len: u32,
    pub data: &'a [u8],

    data_start: usize,
}

impl<'a> WavFile<'a> {

    pub fn parse(bytes: &'a [u8]) -> Option<Self> {
        if bytes.len() < 44 || &bytes[..4] != b"RIFF" || &bytes[8..12] != b"WAVE" {
            return None;
        }
        let mut offset = 12_usize;
        let mut format = None;
        while offset.checked_add(8)? <= bytes.len() {
            let size = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().ok()?);
            let start = offset + 8;
            let end = start.checked_add(size as usize)?;
            match &bytes[offset..offset + 4] {
                b"fmt " if end <= bytes.len() => {
                    let fmt = bytes.get(start..end)?;
                    let word = |i: usize| -> Option<u16> {
                        Some(u16::from_le_bytes(fmt.get(i..i + 2)?.try_into().ok()?))
                    };
                    format = Some((
                        word(0)?,
                        word(2)?,
                        u32::from_le_bytes(fmt.get(4..8)?.try_into().ok()?),
                        word(12)?,
                        word(14)?,
                    ));
                }
                b"data" => {
                    if let Some((format_tag, channels, sample_rate, block_align, bits_per_sample)) =
                        format
                    {
                        return Some(Self {
                            format_tag,
                            channels,
                            sample_rate,
                            block_align,
                            bits_per_sample,
                            declared_data_len: size,
                            data: &bytes[start..end.min(bytes.len())],
                            data_start: start,
                        });
                    }
                }
                _ => {}
            }
            offset = end.checked_add((size & 1) as usize)?;
        }
        None
    }

    pub fn native_duration_seconds(&self) -> Option<u32> {
        let sample_bytes = match self.format_tag {
            1 => u32::from(self.bits_per_sample >> 3),
            0x11 => 2,
            _ => return None,
        };
        let mut rate = sample_bytes
            .checked_mul(u32::from(self.channels))?
            .checked_mul(self.sample_rate)?;
        if self.format_tag == 0x11 {
            rate /= 4;
        }
        if rate == 0 {
            return Some(0);
        }
        let milliseconds = u64::from(self.declared_data_len) * 1000 / u64::from(rate);
        u32::try_from(milliseconds / 1000).ok()
    }

    pub fn data_range(&self) -> Range<usize> {
        self.data_start..self.data_start + self.data.len()
    }
}

const PCM_RUN_BYTES: usize = 4096;

pub struct WavPcmCursor {
    format: PayloadFormat,

    pos: usize,
}

enum PayloadFormat {
    Ima(ImaBlockDecoder),
    Pcm16,
    Pcm8,
}

impl WavPcmCursor {

    pub fn new(wav: &WavFile<'_>) -> Option<Self> {
        match wav.format_tag {
            0x11 => Some(Self {
                format: PayloadFormat::Ima(ImaBlockDecoder::new(
                    wav.channels,
                    u32::from(wav.block_align),
                )),
                pos: 0,
            }),
            1 => Self::pcm(wav.bits_per_sample),
            _ => None,
        }
    }

    pub fn pcm(bits_per_sample: u16) -> Option<Self> {
        let format = match bits_per_sample {
            16 => PayloadFormat::Pcm16,
            8 => PayloadFormat::Pcm8,
            _ => return None,
        };
        Some(Self { format, pos: 0 })
    }

    pub fn decode_next(&mut self, data: &[u8], out: &mut Vec<i16>) -> bool {
        let sample_bytes = match &mut self.format {
            PayloadFormat::Ima(decoder) => return decoder.decode_next(data, out),
            PayloadFormat::Pcm16 => 2,
            PayloadFormat::Pcm8 => 1,
        };
        let start = self.pos.min(data.len());
        let run = &data[start..(start + PCM_RUN_BYTES).min(data.len())];
        let run = &run[..run.len() / sample_bytes * sample_bytes];
        if run.is_empty() {
            return false;
        }
        self.pos = start + run.len();
        if sample_bytes == 2 {
            out.extend(
                run.as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&c| i16::from_le_bytes(c)),
            );
        } else {
            out.extend(run.iter().map(|&b| (i16::from(b) - 128) << 8));
        }
        true
    }
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::*;

}
