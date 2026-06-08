#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

use crate::assets::bink_audio_data::{RLE_LENGTH_TAB, WMA_CRITICAL_FREQS};
use crate::assets::bink_bits::BitReader;
use crate::assets::bink_file::AudioTrack;
use crate::assets::error::AssetError;

const MAX_CHANNELS: usize = 2;
const MAX_BANDS: usize = 26;

#[cfg(all(test, tests_assets))]
#[path = "bink_audio_tests.rs"]
mod oracle_tests;

pub struct BinkAudioDecoder {

    sample_rate: u32,
    channels: u16,

    transform_channels: usize,
    use_dct: bool,

    frame_len: usize,

    overlap_len: usize,
    num_bands: usize,

    bands: [u32; MAX_BANDS],

    quant_table: [f32; 96],

    root: f32,

    first: bool,

    prev: Vec<Vec<f32>>,

    coeffs: Vec<f32>,

    out_per_ch: Vec<Vec<f32>>,

    fft: Fft,
}

impl BinkAudioDecoder {
    pub fn new(track: AudioTrack) -> Result<Self, AssetError> {
        let sample_rate_in = track.sample_rate as u32;
        let channels_in = if track.is_stereo() { 2u16 } else { 1u16 };
        let use_dct = track.uses_dct();

        if !(1..=MAX_CHANNELS as u16).contains(&channels_in) {
            return Err(AssetError::BinkAudioError {
                reason: format!("invalid channel count: {}", channels_in),
            });
        }
        if sample_rate_in == 0 {
            return Err(AssetError::BinkAudioError {
                reason: "zero sample rate".to_string(),
            });
        }

        let mut frame_len_bits: u32 = if sample_rate_in < 22050 {
            9
        } else if sample_rate_in < 44100 {
            10
        } else {
            11
        };

        let (transform_sample_rate, transform_channels) = if use_dct {
            (sample_rate_in, channels_in as usize)
        } else {

            if channels_in > 1 {
                frame_len_bits += (channels_in as u32).trailing_zeros();
            }
            let folded_sr = sample_rate_in
                .checked_mul(channels_in as u32)
                .ok_or_else(|| AssetError::BinkAudioError {
                    reason: "sample-rate overflow".to_string(),
                })?;
            (folded_sr, 1)
        };

        let frame_len = 1usize << frame_len_bits;
        let overlap_len = frame_len / 16;
        let sample_rate_half = (transform_sample_rate as u64).div_ceil(2);

        let root = if use_dct {
            (frame_len as f32) / ((frame_len as f32).sqrt() * 32768.0)
        } else {
            2.0 / ((frame_len as f32).sqrt() * 32768.0)
        };

        let mut quant_table = [0f32; 96];
        for (i, q) in quant_table.iter_mut().enumerate() {
            *q = (i as f32 * 0.152_891_65_f32).exp() * root;
        }

        let mut num_bands: usize = 1;
        while num_bands < 25 {
            if sample_rate_half <= WMA_CRITICAL_FREQS[num_bands - 1] as u64 {
                break;
            }
            num_bands += 1;
        }

        let mut bands = [0u32; MAX_BANDS];
        bands[0] = 2;
        for i in 1..num_bands {
            let v = (WMA_CRITICAL_FREQS[i - 1] as u64 * frame_len as u64) / sample_rate_half;
            bands[i] = (v as u32) & !1;
        }
        bands[num_bands] = frame_len as u32;

        let fft = Fft::new(if use_dct { frame_len } else { frame_len / 2 });

        let prev = (0..transform_channels)
            .map(|_| vec![0.0f32; overlap_len])
            .collect();
        let out_per_ch = (0..transform_channels)
            .map(|_| vec![0.0f32; frame_len])
            .collect();
        let coeffs = vec![0.0f32; frame_len + 2];

        Ok(Self {
            sample_rate: sample_rate_in,
            channels: channels_in,
            transform_channels,
            use_dct,
            frame_len,
            overlap_len,
            num_bands,
            bands,
            quant_table,
            root,
            first: true,
            prev,
            coeffs,
            out_per_ch,
            fft,
        })
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }
    pub fn channels(&self) -> u16 {
        self.channels
    }
    pub fn reset(&mut self) {
        self.first = true;
        for ch in &mut self.prev {
            for s in ch.iter_mut() {
                *s = 0.0;
            }
        }
    }

    pub fn decode_packet(&mut self, bytes: &[u8]) -> Result<Vec<f32>, AssetError> {
        if bytes.len() < 4 {
            return Err(AssetError::BinkAudioError {
                reason: format!("audio packet too small: {} bytes", bytes.len()),
            });
        }

        let mut gb = BitReader::from_bytes(bytes);

        let pcm_bytes = gb.read_bits(32)? as usize;
        if !pcm_bytes.is_multiple_of(2 * usize::from(self.channels)) {
            return Err(AssetError::BinkAudioError {
                reason: "audio packet declares an incomplete PCM frame".to_string(),
            });
        }
        let sample_count = pcm_bytes / 2;
        let usable = self.frame_len - self.overlap_len;
        let mut out: Vec<f32> = Vec::new();

        while out.len() < sample_count {

            if self.use_dct {
                gb.read_bits(2)?;
            }

            for ch in 0..self.transform_channels {
                self.decode_channel_block(&mut gb, ch)?;
            }

            self.apply_overlap_add();

            let to_emit = usable.min((sample_count - out.len()) / self.transform_channels);
            out.reserve(to_emit * self.transform_channels);
            for i in 0..to_emit {
                for ch in 0..self.transform_channels {
                    out.push(self.out_per_ch[ch][i]);
                }
            }

            for ch in 0..self.transform_channels {
                let start = self.frame_len - self.overlap_len;
                self.prev[ch].copy_from_slice(&self.out_per_ch[ch][start..self.frame_len]);
            }

            self.first = false;

            gb.align_to_dword();
        }

        Ok(out)
    }

    fn get_float(gb: &mut BitReader) -> Result<f32, AssetError> {
        let power = gb.read_bits(5)? as i32;
        let mantissa = gb.read_bits(23)? as f32;
        let mut f = mantissa * 2.0f32.powi(power - 23);
        if gb.read_bits(1)? != 0 {
            f = -f;
        }
        Ok(f)
    }

    fn decode_channel_block(&mut self, gb: &mut BitReader, ch: usize) -> Result<(), AssetError> {

        let mut quant = [0f32; 25];

        self.coeffs[0] = Self::get_float(gb)? * self.root;
        self.coeffs[1] = Self::get_float(gb)? * self.root;

        for q in &mut quant[..self.num_bands] {
            let value = gb.read_bits(8)? as usize;
            let clamped = value.min(95);
            *q = self.quant_table[clamped];
        }

        let mut k: usize = 0;
        let mut q = quant[0];
        let mut i: usize = 2;
        while i < self.frame_len {

            let v_bit = gb.read_bits(1)?;
            let j: usize = if v_bit != 0 {
                let v = gb.read_bits(4)? as usize;
                i + (RLE_LENGTH_TAB[v] as usize) * 8
            } else {
                i + 8
            };
            let j = j.min(self.frame_len);

            let width = gb.read_bits(4)?;
            if width == 0 {

                for slot in &mut self.coeffs[i..j] {
                    *slot = 0.0;
                }
                i = j;
                while k < self.num_bands && (self.bands[k] as usize) < i {

                    q = quant[k];
                    k += 1;
                }
            } else {

                while i < j {
                    if k < self.num_bands && self.bands[k] as usize == i {
                        q = quant[k];
                        k += 1;
                    }
                    let coeff = gb.read_bits(width)? as i32;
                    if coeff != 0 {
                        let sign = gb.read_bits(1)? != 0;
                        self.coeffs[i] = if sign {
                            -q * (coeff as f32)
                        } else {
                            q * (coeff as f32)
                        };
                    } else {
                        self.coeffs[i] = 0.0;
                    }
                    i += 1;
                }
            }
        }

        self.inverse_transform_channel(ch);
        Ok(())
    }

    fn inverse_transform_channel(&mut self, ch: usize) {
        let scale = if self.use_dct {

            self.coeffs[0] *= 2.0;

            let coeffs_in: Vec<f32> = self.coeffs[..self.frame_len].to_vec();
            inverse_dct_ii(&coeffs_in, &mut self.out_per_ch[ch], &self.fft);

            2.0 / self.frame_len as f32
        } else {

            let mut i = 2;
            while i < self.frame_len {
                self.coeffs[i + 1] = -self.coeffs[i + 1];
                i += 2;
            }

            self.coeffs[self.frame_len] = self.coeffs[1];
            self.coeffs[self.frame_len + 1] = 0.0;
            self.coeffs[1] = 0.0;

            let coeffs_in: Vec<f32> = self.coeffs.clone();
            inverse_rdft(&coeffs_in, &mut self.out_per_ch[ch], &self.fft);

            0.5
        };

        for sample in &mut self.out_per_ch[ch] {
            *sample = (*sample * scale).clamp(-1.0, 32767.0 / 32768.0);
        }
    }

    fn apply_overlap_add(&mut self) {
        if self.first {
            return;
        }
        let count = (self.overlap_len as i32) * (self.transform_channels as i32);
        for ch in 0..self.transform_channels {
            let mut j = ch as i32;
            for i in 0..self.overlap_len {
                let prev = self.prev[ch][i];
                let cur = self.out_per_ch[ch][i];
                self.out_per_ch[ch][i] =
                    (prev * (count - j) as f32 + cur * j as f32) / count as f32;
                j += self.transform_channels as i32;
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Complex32 {
    re: f32,
    im: f32,
}

impl Complex32 {
    const fn new(re: f32, im: f32) -> Self {
        Self { re, im }
    }
}

struct Fft {
    n: usize,

    twiddles: Vec<Complex32>,

    bit_reverse: Vec<u32>,
}

impl Fft {
    fn new(n: usize) -> Self {
        assert!(
            n.is_power_of_two() && n >= 2,
            "FFT size must be power of two ≥ 2"
        );
        let mut twiddles = Vec::with_capacity(n / 2);
        for k in 0..n / 2 {
            let theta = -2.0 * std::f32::consts::PI * (k as f32) / (n as f32);
            twiddles.push(Complex32::new(theta.cos(), theta.sin()));
        }
        let bits = n.trailing_zeros();
        let mut bit_reverse = Vec::with_capacity(n);
        for i in 0..n as u32 {
            bit_reverse.push(i.reverse_bits() >> (32 - bits));
        }
        Self {
            n,
            twiddles,
            bit_reverse,
        }
    }

    fn forward_inplace(&self, buf: &mut [Complex32]) {
        assert_eq!(buf.len(), self.n);

        for i in 0..self.n {
            let j = self.bit_reverse[i] as usize;
            if j > i {
                buf.swap(i, j);
            }
        }

        let mut size = 2;
        while size <= self.n {
            let half = size / 2;
            let twiddle_step = self.n / size;
            let mut start = 0;
            while start < self.n {
                for k in 0..half {
                    let w = self.twiddles[k * twiddle_step];
                    let a = buf[start + k];
                    let b = buf[start + k + half];
                    let t = Complex32::new(b.re * w.re - b.im * w.im, b.re * w.im + b.im * w.re);
                    buf[start + k] = Complex32::new(a.re + t.re, a.im + t.im);
                    buf[start + k + half] = Complex32::new(a.re - t.re, a.im - t.im);
                }
                start += size;
            }
            size *= 2;
        }
    }
}

fn inverse_rdft(input: &[f32], output: &mut [f32], fft: &Fft) {
    let half = fft.n;
    let n = half * 2;
    assert_eq!(input.len(), n + 2);
    assert_eq!(output.len(), n);

    let mut buf = vec![Complex32::default(); half];

    let dc = input[0];
    let nyq = input[n];

    buf[0] = Complex32::new(dc + nyq, dc - nyq);

    for m in 1..half {
        let xr = input[2 * m];
        let xi = input[2 * m + 1];
        let yr = input[2 * (half - m)];
        let yi = input[2 * (half - m) + 1];

        let theta = std::f32::consts::PI * (m as f32) / (half as f32);
        let wr = theta.cos();
        let wi = theta.sin();

        let gr = xr + yr;
        let gi = xi - yi;

        let hr = xr - yr;
        let hi = xi + yi;

        let jwhr = -(wr * hi + wi * hr);
        let jwhi = wr * hr - wi * hi;

        buf[m] = Complex32::new(gr + jwhr, gi + jwhi);
    }

    for c in buf.iter_mut() {
        c.im = -c.im;
    }
    fft.forward_inplace(&mut buf);
    for c in buf.iter_mut() {
        c.im = -c.im;
    }

    for m in 0..half {
        output[2 * m] = buf[m].re;
        output[2 * m + 1] = buf[m].im;
    }
}

fn inverse_dct_ii(input: &[f32], output: &mut [f32], fft: &Fft) {
    let n = fft.n;
    assert_eq!(input.len(), n);
    assert_eq!(output.len(), n);

    let mut buf = vec![Complex32::default(); n];
    for k in 0..n {
        let theta = std::f32::consts::PI * (k as f32) / (2.0 * n as f32);
        let cr = theta.cos();
        let ci = theta.sin();
        buf[k] = Complex32::new(input[k] * cr, input[k] * ci);
    }

    buf[0].re *= 0.5;

    for c in buf.iter_mut() {
        c.im = -c.im;
    }
    fft.forward_inplace(&mut buf);
    for c in buf.iter_mut() {
        c.im = -c.im;
    }

    for k in 0..n / 2 {
        output[2 * k] = buf[k].re;
        output[2 * k + 1] = buf[n - 1 - k].re;
    }
}

#[cfg(all(test, tests_assets))]
mod tests {
    use super::*;

    fn assert_round_trip(n: usize) {
        let fft = Fft::new(n);

        let mut buf = vec![Complex32::default(); n];
        buf[1] = Complex32::new(1.0, 0.0);
        let original = buf.clone();

        fft.forward_inplace(&mut buf);

        for c in buf.iter_mut() {
            c.im = -c.im;
        }
        fft.forward_inplace(&mut buf);
        let inv_n = 1.0 / n as f32;
        for c in buf.iter_mut() {
            c.re *= inv_n;
            c.im = -c.im * inv_n;
        }

        for (i, (got, want)) in buf.iter().zip(original.iter()).enumerate() {
            assert!(
                (got.re - want.re).abs() < 1e-5 && (got.im - want.im).abs() < 1e-5,
                "round-trip mismatch at i={} for n={}: got {:?}, want {:?}",
                i,
                n,
                got,
                want,
            );
        }
    }

    #[test]
    fn fft_round_trip_1024() {
        assert_round_trip(1024);
    }

    fn make_track(sample_rate: u16, stereo: bool, dct: bool) -> AudioTrack {
        let mut flags = 0u16;
        if stereo {
            flags |= 0x2000;
        }
        if dct {
            flags |= 0x1000;
        }
        AudioTrack {
            sample_rate,
            flags,
            track_id: 0,
        }
    }

    #[test]
    fn rdft_stereo_keeps_header_output_format() {
        let dec = BinkAudioDecoder::new(make_track(44100, true, false)).unwrap();
        assert_eq!((dec.sample_rate(), dec.channels()), (44100, 2));

        assert_eq!(dec.frame_len, 4096);
        assert_eq!(dec.prev.len(), 1);
    }

    #[test]
    fn mono_and_dct_keep_header_output_format() {
        for (rate, stereo, dct) in [
            (22050, false, false),
            (22050, false, true),
            (44100, true, true),
        ] {
            let dec = BinkAudioDecoder::new(make_track(rate, stereo, dct)).unwrap();
            assert_eq!(dec.sample_rate(), u32::from(rate));
            assert_eq!(dec.channels(), if stereo { 2 } else { 1 });
        }
    }

    fn make_silent_packet(d: &BinkAudioDecoder) -> Vec<u8> {
        let mut bits: Vec<u8> = Vec::new();
        let mut acc: u32 = 0;
        let mut nbits: u32 = 0;
        fn push(val: u32, n: u32, acc: &mut u32, nbits: &mut u32, bits: &mut Vec<u8>) {
            *acc |= val << *nbits;
            *nbits += n;
            while *nbits >= 8 {
                bits.push((*acc & 0xFF) as u8);
                *acc >>= 8;
                *nbits -= 8;
            }
        }

        let pcm_bytes = 2 * (d.frame_len - d.overlap_len) * d.transform_channels;
        bits.extend_from_slice(&(pcm_bytes as u32).to_le_bytes());

        if d.use_dct {
            push(0, 2, &mut acc, &mut nbits, &mut bits);
        }
        for _ in 0..d.transform_channels {

            push(0, 29, &mut acc, &mut nbits, &mut bits);
            push(0, 29, &mut acc, &mut nbits, &mut bits);

            for _ in 0..d.num_bands {
                push(0, 8, &mut acc, &mut nbits, &mut bits);
            }

            let runs = (d.frame_len - 2).div_ceil(8);
            for _ in 0..runs {
                push(0, 1, &mut acc, &mut nbits, &mut bits);
                push(0, 4, &mut acc, &mut nbits, &mut bits);
            }
        }

        if nbits > 0 {
            bits.push((acc & 0xFF) as u8);
        }
        bits
    }

    #[test]
    fn rejects_incomplete_or_missing_declared_stereo_frames() {
        let mut decoder = BinkAudioDecoder::new(make_track(22050, true, false)).unwrap();
        let mut packet = make_silent_packet(&decoder);
        let size = u32::from_le_bytes(packet[..4].try_into().unwrap());
        packet[..4].copy_from_slice(&(size - 2).to_le_bytes());
        assert!(decoder.decode_packet(&packet).is_err());
        packet[..4].copy_from_slice(&(size + 4).to_le_bytes());
        assert!(decoder.decode_packet(&packet).is_err());
    }

    #[test]
    fn reset_restores_first_flag() {
        let track = make_track(22050, true, false);
        let mut dec = BinkAudioDecoder::new(track).unwrap();
        let pkt = make_silent_packet(&dec);
        dec.decode_packet(&pkt).unwrap();
        assert!(!dec.first);
        dec.reset();
        assert!(dec.first);
        for ch in &dec.prev {
            for &s in ch {
                assert_eq!(s, 0.0);
            }
        }
    }
}
